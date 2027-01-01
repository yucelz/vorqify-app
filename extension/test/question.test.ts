import assert from 'node:assert/strict';
import { test } from 'node:test';
import { hasSecret, isSecretFile, questionHasSecret } from '../src/private.ts';
import { prepare } from '../src/question.ts';

const file = { name: 'a.py', language: 'python', text: 'one\ntwo\nthree' };

test('the file and the selected lines go with the question', () => {
  const plain = prepare('Explain', file, false, [], 8192)!;
  assert.match(plain.messages[0]!.content, /complete file/);
  assert.equal(plain.messages.at(-1)!.content, 'File a.py:\n```python\none\ntwo\nthree\n```\n\nExplain');
  const selected = prepare('Explain', { ...file, selection: { start: 1, end: 1 } }, false, [], 8192)!;
  assert.match(selected.messages[0]!.content, /only the selected code/);
  assert.match(selected.messages.at(-1)!.content, /one[\s\S]*Selected code:\n```python\ntwo\n```/);
  const only = prepare('Explain', { ...file, selection: { start: 1, end: 1 } }, true, [], 8192)!;
  assert.doesNotMatch(only.messages.at(-1)!.content, /one|three/);
});

test('leaves out what does not fit', () => {
  const turns = [{ question: 'first', answer: 'x'.repeat(1500) }, { question: 'second', answer: 'y'.repeat(1500) }];
  assert.equal(prepare('q', file, false, turns, 8192)!.messages.length, 6);
  assert.equal(prepare('q', file, false, turns, 1200)!.messages.length, 2);
  const long = { ...file, text: 'line\n'.repeat(10_000) };
  assert.equal(prepare('q', long, false, [], 8192), null);
  const part = prepare('q', { ...long, selection: { start: 0, end: 9 } }, false, [], 8192)!;
  assert.ok(part.messages.at(-1)!.content.length < 300);
});

test('passwords and keys are noticed, normal code is not', () => {
  for (const secret of ['password = "hunter2222"', "API_KEY: 'abcd1234efgh'", '-----BEGIN RSA PRIVATE KEY-----', 'key = ghp_abcdefghijklmnopqrstuvwxyz']) {
    assert.ok(hasSecret(secret), secret);
  }
  for (const fine of ['token = tokens[i]', 'password = input("Password: ")', 'secret = ""', 'token: string;', 'password = "${PASSWORD}"', 'if password == "":', 'risk-assessment-of-things']) {
    assert.ok(!hasSecret(fine), fine);
  }
  assert.ok(questionHasSecret('my password is hunter2222'));
  assert.ok(!questionHasSecret('Check that the password is not empty'));
  assert.ok(!questionHasSecret('Why is this token: unexpected?'));
});

test('files made for secrets are never sent', () => {
  for (const name of ['/a/.env', '/a/.env.local', 'C:\\a\\.env', '/home/x/.ssh/id_ed25519', '/a/server.pem']) assert.ok(isSecretFile(name), name);
  for (const name of ['/a/.env.example', '/a/env.py', '/a/monkey.py', '/a/environment.ts', '/a/keys.ts']) assert.ok(!isSecretFile(name), name);
});
