import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { test } from 'node:test';
import { events } from '../src/model.ts';
import { checkAddress, loginFragment, newAttempt } from '../src/server.ts';

test('the website gets the hash of our secret, never the secret', () => {
  const attempt = newAttempt();
  const [kind, challenge, state, app] = loginFragment(attempt, 'vscode').split('.');
  assert.deepEqual([kind, state, app], ['vscode', attempt.state, 'vscode']);
  assert.equal(challenge, createHash('sha256').update(attempt.verifier).digest('base64url'));
  assert.match(challenge!, /^[\w-]{43}$/);
  assert.match(state!, /^[\w-]{20,64}$/);
  assert.ok(!loginFragment(attempt, 'vscode').includes(attempt.verifier));
  assert.notEqual(newAttempt().state, attempt.state);
});

test('a key travels only encrypted, or inside this computer', () => {
  for (const good of ['https://api.example.com/', 'http://localhost:8080', 'http://127.0.0.1:8080']) checkAddress(good);
  assert.equal(checkAddress('https://api.example.com/'), 'https://api.example.com');
  for (const bad of ['http://api.example.com', 'http://localhost.example.com', 'ftp://localhost', '']) assert.throws(() => checkAddress(bad), /https/);
});

test('an answer can arrive in pieces of any size', async () => {
  const bytes = new TextEncoder().encode('data: {"a":"é"}\n\ndata: [DONE]\n\n');
  for (const size of [1, 3, 100]) {
    async function* pieces() {
      for (let i = 0; i < bytes.length; i += size) yield bytes.slice(i, i + size);
    }
    const found: string[] = [];
    for await (const event of events(pieces())) found.push(event);
    assert.deepEqual(found, ['{"a":"é"}', '[DONE]']);
  }
});
