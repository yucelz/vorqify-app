/** Share my GPU: what the member sees and does about it. */
import * as vscode from 'vscode';
import { Agent, findCard } from './agent.ts';
import type { Login } from './login.ts';
import type { AgentState, SharingMode, ShownSharing } from './protocol.ts';
import { addComputer, checkAddress, getServerKey } from './server.ts';

/** How soon this window notices that another one has started sharing. */
const LOOK_EVERY = 3000;
/** How often we tell the sharing program that the extension is still there. */
const HERE_EVERY = 60 * 60 * 1000;

export class Sharing implements vscode.Disposable {
  private readonly agent: Agent;
  private readonly login: Login;
  private readonly changed = new vscode.EventEmitter<void>();
  readonly onDidChange = this.changed.event;
  private readonly listener: vscode.Disposable;
  private card: string | null | undefined;
  private running: AgentState | null = null;
  private working: 'starting' | 'stopping' | null = null;
  private problem = '';
  private end = () => {};
  private timer: NodeJS.Timeout | undefined;
  private readonly here: NodeJS.Timeout;
  private disposed = false;
  private resumed = false;

  constructor(context: vscode.ExtensionContext, login: Login) {
    this.login = login;
    this.agent = new Agent(vscode.Uri.joinPath(context.extensionUri, 'bin', 'vorqify-agent').fsPath);
    this.listener = login.onDidChange(() => void this.resume());
    void this.look();
    void this.agent.stillHere();
    this.here = setInterval(() => void this.agent.stillHere(), HERE_EVERY);
  }

  dispose() {
    // Only this window stops watching. Sharing continues.
    this.disposed = true;
    clearTimeout(this.timer);
    clearInterval(this.here);
    this.end();
    this.listener.dispose();
    this.changed.dispose();
  }

  get shown(): ShownSharing {
    const { card, running, working, problem } = this;
    return {
      card: card ?? null, soon: !this.login.test, possible: !!card && this.login.test, state: working ?? running?.state ?? 'off', message: problem || (running?.message ?? ''),
      mode: running?.mode ?? 'idle', pause: running?.pause ?? null,
      model: running?.model ?? null, download: running?.download ?? null, questions: running?.questions ?? 0, connected: running?.connected ?? 0, locked: running?.locked ?? false,
    };
  }

  async start() {
    const { member } = this.login;
    if (!member || this.working || this.running) return;
    this.set({ working: 'starting', problem: '' });
    try {
      const connection = await this.login.connection();
      if (!connection) throw new Error('Log in first.');
      const server = checkAddress(connection.server);
      if (!this.login.test) throw new Error('Sharing your GPU is coming soon.');
      const makerKey = await this.agent.makerKey();
      if (!makerKey) throw new Error('There is no model to share yet. In your vorqify-app folder, run bash tests/local/start.sh and wait for “Ready”.');
      await addComputer(server, connection.key, await this.agent.key(member.id), `Linux, ${this.card}`);
      const serverKey = await getServerKey(server);
      await this.agent.start({ member: member.id, server, serverKey, makerKey });
      await this.agent.want(member.id);
      this.watch();
    } catch (error) {
      this.problem = (error as Error).message;
    }
    this.set({ working: null });
  }

  async stop() {
    if (this.working) return;
    this.set({ working: 'stopping', problem: '' });
    await this.agent.want(null);
    await this.agent.stop();
    this.set({ working: null, running: null });
  }

  pause(pause: boolean) {
    this.agent.wish({ do: pause ? 'pause' : 'resume' });
  }

  setMode(mode: SharingMode) {
    this.agent.wish({ do: 'mode', mode });
  }

  private async look() {
    if (await this.agent.exists()) this.card = await findCard();
    else this.card = null;
    if (this.disposed) return;
    this.changed.fire();
    this.watch();
    await this.finishStop();
    await this.resume();
  }

  /** The member stopped sharing, but VS Code closed before the program had ended. */
  private async finishStop() {
    for (let look = 0; look < 2; look++) {
      if ((await this.agent.wantedBy()) !== null || !(await this.agent.isRunning())) return;
      // Another window may start it at this moment.
      if (!look) await new Promise((done) => setTimeout(done, LOOK_EVERY));
    }
    await this.stop();
  }

  /** After a restart of the computer, sharing goes on when VS Code opens. After an update, the new program takes over. */
  private async resume() {
    const { member } = this.login;
    if (!member || !this.card || this.resumed || !this.login.test) return;
    this.resumed = true;
    if ((await this.agent.wantedBy()) !== member.id) return;
    const old = await this.agent.state();
    if (!old) return this.start();
    if (await this.agent.isNewest()) return;
    try {
      const connection = await this.login.connection();
      if (!connection) return;
      await getServerKey(checkAddress(connection.server));
    } catch {
      return; // without the server, the new program could not start, so the old one goes on
    }
    if (this.working) return;
    this.set({ working: 'stopping' });
    await (old.slowed === undefined ? this.agent.stop() : this.agent.leave());
    this.set({ working: null, running: null });
    await this.start();
    if (old.pause === 'asked') this.pause(true);
  }

  private watch() {
    clearTimeout(this.timer);
    this.end();
    this.end = this.agent.watch(
      (running) => this.set({ running, problem: '' }),
      () => {
        if (this.disposed) return;
        const crashed = this.running && !this.working;
        this.timer = setTimeout(() => this.watch(), LOOK_EVERY);
        if (!crashed) return;
        this.set({ running: null });
        void this.agent.wantedBy().then((wanted) => wanted && this.set({ problem: 'Sharing stopped by itself. You can start it again.' }));
      },
    );
  }

  private set(values: { working?: Sharing['working']; running?: Sharing['running']; problem?: string }) {
    Object.assign(this, values);
    if (!this.disposed) this.changed.fire();
  }
}
