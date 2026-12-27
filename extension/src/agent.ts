/** Starts, watches and stops the sharing program, vorqify-agent. It keeps running when VS Code closes. */
import { execFile, spawn } from 'node:child_process';
import { chmod, copyFile, mkdir, open, readdir, readFile, rename, rm, stat, utimes, writeFile } from 'node:fs/promises';
import { connect, type Socket } from 'node:net';
import { homedir } from 'node:os';
import { basename, join } from 'node:path';
import { createInterface } from 'node:readline';
import { promisify } from 'node:util';
import type { AgentState, SharingMode } from './protocol.ts';

const run = promisify(execFile);

const START_SECONDS = 10;
/** The program itself gives up after about 13 seconds. */
const STOP_SECONDS = 16;
/** It gives running answers 60 seconds. */
const LEAVE_SECONDS = 60 + STOP_SECONDS;

/** The name of the NVIDIA card, or null if there is none that we can use. */
export async function findCard(): Promise<string | null> {
  try {
    const { stdout } = await run('nvidia-smi', ['--query-gpu=name', '--format=csv,noheader'], { timeout: 10_000 });
    return stdout.split('\n')[0]!.trim() || null;
  } catch {
    return null;
  }
}

export interface StartOptions {
  /** Whose computer this is. Each account has its own key for this computer. */
  member: string;
  server: string;
  serverKey: string;
  makerKey: string;
}

export class Agent {
  readonly folder: string;
  private readonly packed: string;

  /** `packed` is the program inside the extension. */
  constructor(packed: string, folder = join(homedir(), '.local', 'share', 'vorqify')) {
    this.packed = packed;
    this.folder = folder;
  }

  exists = () => stat(this.packed).then((file) => file.isFile(), () => false);

  /** The public key of this computer for this account. The secret one stays in the file. */
  async key(member: string): Promise<string> {
    const { stdout } = await run(await this.install(), ['key', this.keyFile(member)]);
    return stdout.trim();
  }

  /** For tests on one computer: tests/local/start.sh describes the model, and leaves its public key here. */
  makerKey = () => readFile(join(this.folder, 'test-maker-key'), 'utf8').then((text) => text.trim(), () => null);

  /** Starts the program on its own, so that it stays when VS Code closes. */
  async start({ member, server, serverKey, makerKey }: StartOptions) {
    const program = await this.install();
    // The program accepts only an address that can't point to another computer.
    const url = server.replace(/^http:\/\/localhost(?=[:/]|$)/, 'http://127.0.0.1');
    await writeFile(join(this.folder, 'started'), basename(program));
    const log = await open(join(this.folder, 'agent.log'), 'w', 0o600);
    try {
      const child = spawn(program, [
        'share', '--server', `${url}/v1/sharing/`, '--server-key', serverKey, '--maker-key', makerKey,
        '--data', this.folder, '--key', this.keyFile(member),
      ], { cwd: this.folder, detached: true, stdio: ['ignore', log.fd, log.fd] });
      let ended = false;
      child.once('error', () => (ended = true));
      child.once('exit', () => (ended = true));
      child.unref();
      for (const until = Date.now() + START_SECONDS * 1000; Date.now() < until; await new Promise((done) => setTimeout(done, 100))) {
        if (await this.isRunning()) return;
        if (ended) break;
      }
    } finally {
      await log.close();
    }
    const text = await readFile(join(this.folder, 'agent.log'), 'utf8').catch(() => '');
    const reason = text.trim().split('\n').at(-1)?.replace(/^Error: /, '');
    throw new Error(`Sharing did not start${reason ? `: ${reason}` : '.'}`);
  }

  isRunning = () =>
    new Promise<boolean>((answer) => {
      const socket = this.connect();
      socket.once('connect', () => (socket.destroy(), answer(true)));
      socket.once('error', () => answer(false));
    });

  /** Whether the program that was started last is the one in this version of the extension. */
  async isNewest(): Promise<boolean> {
    const started = await readFile(join(this.folder, 'started'), 'utf8').catch(() => null);
    return started === (await this.name());
  }

  /** The state now, or null if the program does not run. */
  state = () =>
    new Promise<AgentState | null>((answer) => {
      const end = this.watch((state) => (end(), answer(state)), () => answer(null));
    });

  /** Calls `seen` for every new state, and `left` once, when the program has ended or does not run. */
  watch(seen: (state: AgentState) => void, left: () => void): () => void {
    const socket = this.connect();
    let watching = true;
    socket.on('error', () => {}); // 'close' follows
    socket.once('close', () => watching && left());
    createInterface({ input: socket }).on('line', (line) => {
      if (!watching) return;
      try {
        seen(JSON.parse(line) as AgentState);
      } catch {
        // half a line, because the program has just ended
      }
    }).on('error', () => {});
    return () => {
      watching = false;
      socket.destroy();
    };
  }

  /** Ends when the memory of the card is free. A program that hangs is killed, and its engine ends with it. */
  stop = (patience = STOP_SECONDS, how: 'stop' | 'leave' = 'stop') =>
    new Promise<void>((done) => {
      const socket = this.connect();
      const late = setTimeout(() => void this.kill(), patience * 1000);
      socket.on('error', () => {});
      socket.once('close', () => (clearTimeout(late), done()));
      socket.resume();
      socket.write(`${JSON.stringify({ do: how })}\n`);
    });

  /** Lets it finish the answers that it works on. */
  leave = () => this.stop(LEAVE_SECONDS, 'leave');

  /** Only the program that this extension started, in any version, and no other one of vorqify. */
  private async kill() {
    const ours = join(this.folder, 'bin', 'vorqify-agent-');
    for (const id of await readdir('/proc').catch(() => [])) {
      if (!/^\d+$/.test(id)) continue;
      const words = await readFile(`/proc/${id}/cmdline`, 'utf8').then((text) => text.split('\0'), () => []);
      const at = words.findIndex((word) => word.startsWith(ours));
      // Scripts, as in our test, have their interpreter in front.
      if (at < 0 || at > 1 || words[at + 1] !== 'share') continue;
      try {
        process.kill(Number(id), 'SIGKILL');
      } catch {
        // it has just ended
      }
    }
  }

  /** The new state comes to everybody who watches. */
  wish(wish: { do: 'pause' | 'resume' } | { do: 'mode'; mode: SharingMode }) {
    const socket = this.connect();
    socket.on('error', () => {}); // it does not run any more, and `watch` says so
    socket.resume();
    socket.end(`${JSON.stringify(wish)}\n`);
  }

  /** Whose computer shares, also after a restart of the computer. All VS Code windows see it. */
  wantedBy = () => readFile(join(this.folder, 'sharing'), 'utf8').catch(() => null);

  async want(member: string | null) {
    if (member === null) return rm(join(this.folder, 'sharing'), { force: true });
    await this.makeFolder(this.folder);
    await writeFile(join(this.folder, 'sharing'), member);
  }

  /** The program stops when nobody has called this for 7 days, because the extension may be gone. */
  async stillHere() {
    const now = new Date();
    await utimes(join(this.folder, 'sharing'), now, now).catch(() => {}); // it does not share
  }

  /** After the extension is removed: nothing stays. */
  async remove() {
    await rm(join(this.folder, 'sharing'), { force: true });
    await this.stop();
    await rm(this.folder, { recursive: true, force: true });
  }

  private connect = (): Socket => connect(join(this.folder, 'agent.sock'));

  private keyFile = (member: string) => join(this.folder, 'keys', member.replace(/[^\w-]/g, ''));

  private makeFolder = (folder: string) => mkdir(folder, { recursive: true, mode: 0o700 });

  /** Each version has its own name. */
  private async name(): Promise<string> {
    const { size, mtimeMs } = await stat(this.packed);
    return `vorqify-agent-${size}-${Math.round(mtimeMs)}`;
  }

  /** Copies the program out of the extension, because VS Code replaces that folder with every update. */
  private async install(): Promise<string> {
    const folder = join(this.folder, 'bin');
    const name = await this.name();
    const program = join(folder, name);
    if (await stat(program).then(() => true, () => false)) return program;
    await this.makeFolder(folder);
    const fresh = `${program}.${process.pid}`; // another window may do the same now
    await copyFile(this.packed, fresh);
    await chmod(fresh, 0o700);
    await rename(fresh, program);
    // On Linux a program that still runs can be deleted.
    for (const old of await readdir(folder)) if (old.startsWith('vorqify-agent-') && !old.startsWith(name)) await rm(join(folder, old), { force: true });
    return program;
  }
}
