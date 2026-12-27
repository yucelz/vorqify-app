import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import { createServer, type IncomingMessage, type ServerResponse } from 'node:http';
import type { AddressInfo } from 'node:net';
import { test } from 'node:test';
import { answer, events } from '../src/model.ts';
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

/** A small vorqify-server that gives one answer. */
async function withServer(answerWith: (response: ServerResponse) => void, use: (server: string, requests: IncomingMessage[]) => Promise<void>) {
  const requests: IncomingMessage[] = [];
  const server = createServer((request, response) => {
    requests.push(request);
    answerWith(response);
  }).listen(0, '127.0.0.1');
  await once(server, 'listening');
  try {
    await use(`http://127.0.0.1:${(server.address() as AddressInfo).port}`, requests);
  } finally {
    server.closeAllConnections();
    server.close();
  }
}

const question = { messages: [{ role: 'user' as const, content: 'Hello' }], maxTokens: 10 };
const never = new AbortController().signal;
const text = (content: string, finish: string | null) => `data: ${JSON.stringify({ choices: [{ delta: { content }, finish_reason: finish }] })}\n\n`;

test('a question goes to vorqify-server with our key', async () => {
  await withServer((response) => response.end(text('Hel', null) + ': still here\n\n' + text('lo', 'stop') + 'data: [DONE]\n\n'), async (server, requests) => {
    let said = '';
    assert.equal(await answer({ server, key: 'vq_1' }, question, never, (piece) => (said += piece)), true);
    assert.equal(said, 'Hello');
    assert.equal(requests[0]!.url, '/v1/chat/completions');
    assert.equal(requests[0]!.headers.authorization, 'Bearer vq_1');
  });
});

test('every problem has a message for people', async () => {
  const ask = (server: string) => answer({ server, key: 'vq_1' }, question, never, () => {});
  const limit = JSON.stringify({ error: 'daily_limit', message: 'Come back tomorrow.' });
  await withServer((response) => response.writeHead(429).end(limit), (server) => assert.rejects(ask(server), { code: 'daily_limit', message: 'Come back tomorrow.' }));
  const failed = `data: ${JSON.stringify({ error: { code: 'answer_failed', message: 'It stopped.' } })}\n\n`;
  await withServer((response) => response.end(text('Hel', null) + failed), (server) => assert.rejects(ask(server), { code: 'answer_failed', message: 'It stopped.' }));
  await withServer((response) => response.end(text('Hel', null)), (server) => assert.rejects(ask(server), /ended in the middle/));
  await withServer((response) => response.write(text('Hel', null), () => response.destroy()), (server) => assert.rejects(ask(server), /ended in the middle/));
  await assert.rejects(ask('http://127.0.0.1:9'), { code: 'unreachable' });
});

test('stopping is not a problem to show', async () => {
  await withServer((response) => response.write(text('Hel', null)), async (server) => {
    const stop = new AbortController();
    await assert.rejects(answer({ server, key: 'vq_1' }, question, stop.signal, () => stop.abort()), { name: 'AbortError' });
  });
});
