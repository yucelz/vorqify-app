import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { chmod, mkdtemp, readdir, readFile, rm, stat, utimes, writeFile } from 'node:fs/promises';
import { createServer, type Server } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { Agent } from '../src/agent.ts';
import type { AgentState } from '../src/protocol.ts';

/** A program that behaves like vorqify-agent: `key FILE`, and `share`, which only notes what it was asked to do. */
const PROGRAM = `#!/bin/sh
if [ "$1" = key ]; then echo "key-of-$(basename "$2")"; exit; fi
echo "$@" > "$(pwd)/asked"
echo "Error: vorqify is already sharing this computer" >&2
exit 1
`;

async function setUp(program = PROGRAM) {
  const base = await mkdtemp(join(tmpdir(), 'vorqify-'));
  const packed = join(base, 'packed');
  await writeFile(packed, program);
  await chmod(packed, 0o755);
  return { base, agent: new Agent(packed, join(base, 'data')) };
}

const listen = (server: Server, path: string) => new Promise<void>((done) => server.listen(path, done));

test('each account has its own key, and the program runs outside the extension', async () => {
  const { base, agent } = await setUp();
  assert.equal(await agent.key('ada'), 'key-of-ada');
  assert.equal(await agent.key('../bob'), 'key-of-bob');
  assert.equal((await stat(agent.folder)).mode & 0o777, 0o700);
  assert.equal((await readdir(join(agent.folder, 'bin'))).length, 1);
  // An update replaces it.
  await writeFile(join(base, 'packed'), `${PROGRAM}# new\n`);
  await agent.key('ada');
  assert.equal((await readdir(join(agent.folder, 'bin'))).length, 1);
  await rm(base, { recursive: true });
});

test('a start that fails says why', async () => {
  const { base, agent } = await setUp();
  const options = { member: 'ada', server: 'http://localhost:8080', serverKey: 's', makerKey: 'm' };
  assert.equal(await agent.isNewest(), false);
  await assert.rejects(agent.start(options), { message: 'Sharing did not start: vorqify is already sharing this computer' });
  assert.match(await readFile(join(agent.folder, 'asked'), 'utf8'), /^share --server http:\/\/127\.0\.0\.1:8080\/v1\/sharing\/ --server-key s --maker-key m /);
  assert.equal(await agent.isNewest(), true);
  await writeFile(join(base, 'packed'), `${PROGRAM}# new\n`);
  assert.equal(await agent.isNewest(), false);
  await rm(base, { recursive: true });
});

test('every state arrives, and stopping waits for the end', async () => {
  const { base, agent } = await setUp();
  await agent.want('ada');
  assert.equal(await agent.wantedBy(), 'ada');
  assert.equal(await agent.isRunning(), false);
  await agent.stop(); // nothing runs, and that is fine

  let ended = false;
  const heard: string[] = [];
  const program = createServer((socket) => {
    socket.on('error', () => {});
    socket.write('{"state":"loading"}\n{"state":');
    setTimeout(() => socket.write('"ready"}\n'), 20);
    socket.on('data', (data) => {
      heard.push(String(data));
      if (String(data).includes('stop')) setTimeout(() => ((ended = true), socket.end(), program.close()), 50);
    });
  });
  await listen(program, join(agent.folder, 'agent.sock'));
  const states: AgentState['state'][] = [];
  let forget = () => {};
  await new Promise<void>((done) => (forget = agent.watch(({ state }) => states.push(state) === 2 && done(), () => {})));
  forget();
  assert.deepEqual(states, ['loading', 'ready']);
  agent.wish({ do: 'mode', mode: 'always' });
  await agent.stop();
  assert.ok(ended);
  assert.deepEqual(heard, ['{"do":"mode","mode":"always"}\n', '{"do":"stop"}\n']);
  await agent.want(null);
  assert.equal(await agent.wantedBy(), null);
  await rm(base, { recursive: true });
});

test('a program that hangs is killed, and no other one', async () => {
  // It opens the socket, and hears nothing.
  const { base, agent } = await setUp(`#!${process.execPath}
if (process.argv[2] === 'share') require('node:net').createServer((socket) => socket.on('error', () => {})).listen('agent.sock');
`);
  const other = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 60000)', join(base, 'vorqify-agent-1'), 'share']);
  await agent.start({ member: 'ada', server: 'http://localhost:8080', serverKey: 's', makerKey: 'm' });
  assert.equal(await agent.isRunning(), true);
  await agent.stop(0.2);
  assert.equal(await agent.isRunning(), false);
  assert.equal(other.exitCode ?? other.signalCode, null);
  other.kill();
  await rm(base, { recursive: true });
});

test('removing the extension stops the program and deletes its files', async () => {
  const { base, agent } = await setUp();
  await agent.key('ada');
  await agent.want('ada');
  const old = new Date(0);
  await utimes(join(agent.folder, 'sharing'), old, old);
  await agent.stillHere();
  assert.ok(Date.now() - (await stat(join(agent.folder, 'sharing'))).mtimeMs < 60_000);

  let ended = false;
  const program = createServer((socket) => {
    socket.on('error', () => {});
    socket.once('data', () => ((ended = true), socket.end(), program.close()));
  });
  await listen(program, join(agent.folder, 'agent.sock'));
  await agent.remove();
  assert.ok(ended);
  await assert.rejects(stat(agent.folder));
  await agent.remove(); // nothing is there, and that is fine
  await agent.stillHere();
  await assert.rejects(stat(agent.folder));
  await rm(base, { recursive: true });
});
