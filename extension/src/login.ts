/** Register and Log in, through the vorqify website. The extension never sees the password. */
import * as vscode from 'vscode';
import * as server from './server.ts';
import { happened, kindOf } from './steps.ts';

const KEY = 'vorqify.key';
const ATTEMPT = 'vorqify.attempt';
const MEMBER = 'vorqify.member';

const setting = (name: 'serverUrl' | 'websiteUrl') => vscode.workspace.getConfiguration('vorqify').get<string>(name)!;

const SYSTEMS: Partial<Record<NodeJS.Platform, string>> = { linux: 'Linux', darwin: 'Mac', win32: 'Windows' };

export class Login implements vscode.Disposable {
  member: server.Member | null = null;
  /** The browser is open, and we wait for the member to come back. */
  waiting = false;
  working = false;
  notice = '';
  private readonly changed = new vscode.EventEmitter<void>();
  readonly onDidChange = this.changed.event;
  private readonly secrets: vscode.SecretStorage;
  private readonly memory: vscode.Memento;
  private readonly listener: vscode.Disposable;

  constructor({ secrets, globalState }: vscode.ExtensionContext) {
    this.secrets = secrets;
    this.memory = globalState;
    // Other VS Code windows share the login.
    this.listener = secrets.onDidChange(({ key }) => {
      if (key === KEY && !this.working) void this.refresh();
    });
  }

  /** vorqify-server runs on this computer, for a test. */
  get test(): boolean {
    return server.isTest(setting('serverUrl'));
  }

  dispose() {
    this.listener.dispose();
    this.changed.dispose();
  }

  /** Checks a login that we already have. Without a connection, the last known member stays logged in.
   * `quietly`: nobody asked for it, so a missing connection is not worth a word. */
  async refresh(quietly = false) {
    const key = await this.secrets.get(KEY);
    if (!key) return this.set({ member: null });
    try {
      const member = await server.getMember(setting('serverUrl'), key);
      await this.memory.update(MEMBER, member);
      this.set({ member, waiting: false });
    } catch (error) {
      if (error instanceof server.ServerError && error.code === 'not_logged_in') {
        await this.forget();
        this.set({ member: null, notice: 'You were logged out. Log in again to continue.' });
      } else if (!quietly) {
        this.set({ member: this.memory.get<server.Member>(MEMBER) ?? null, notice: String((error as Error).message) });
      }
    }
  }

  /** What the chat needs to ask as this member. */
  async connection(): Promise<{ server: string; key: string } | null> {
    const key = await this.secrets.get(KEY);
    return key ? { server: setting('serverUrl'), key } : null;
  }

  /** Whether we may improve the model with this member's questions and code. Returns what went wrong. */
  async improveModel(allow: boolean): Promise<string> {
    const connection = await this.connection();
    if (!connection || !this.member) return '';
    try {
      await server.improveModel(connection.server, connection.key, allow);
    } catch (error) {
      return `Your choice was not saved. ${(error as Error).message}`;
    }
    const member = { ...this.member, improve_model: allow };
    await this.memory.update(MEMBER, member);
    this.set({ member });
    return '';
  }

  async open(page: 'register' | 'login') {
    try {
      const website = server.checkAddress(setting('websiteUrl'));
      const attempt = (await this.attempt()) ?? server.newAttempt();
      // In the secret storage, because the browser may come back to another window.
      await this.secrets.store(ATTEMPT, JSON.stringify(attempt));
      const address = vscode.Uri.parse(`${website}/${page}`).with({ fragment: server.loginFragment(attempt, vscode.env.uriScheme) });
      const opened = await vscode.env.openExternal(address);
      if (opened) this.set({ waiting: true, notice: '' });
    } catch (error) {
      this.set({ notice: (error as Error).message });
    }
  }

  cancel() {
    void this.secrets.delete(ATTEMPT);
    this.set({ waiting: false, notice: '' });
  }

  /** The website sent the browser back to us. */
  async comeBack(query: URLSearchParams) {
    const attempt = await this.attempt();
    if (this.member && !attempt) return; // The link was opened twice.
    if (!attempt || query.get('state') !== attempt.state) {
      return this.set({ notice: 'This login did not start in this VS Code, or it is too old. Try again from here.', waiting: false });
    }
    await this.finish(query.get('code') ?? '');
  }

  /** Swaps the code for our own key. The code comes from the browser, or the member copied it. */
  async finish(code: string) {
    const attempt = await this.attempt();
    if (this.working) return;
    if (!attempt) return this.set({ waiting: false, notice: 'This login is too old. Start again.' });
    this.set({ working: true, notice: '' });
    try {
      const name = `${vscode.env.appName.replace('Visual Studio Code', 'VS Code')} on ${SYSTEMS[process.platform] ?? process.platform}`;
      const key = await server.getKey(setting('serverUrl'), code.trim(), attempt.verifier, name);
      await this.secrets.store(KEY, key);
      await this.secrets.delete(ATTEMPT);
      happened('Logged in');
      await this.refresh();
    } catch (error) {
      happened(`Login failed: ${kindOf(error)}`);
      this.set({ notice: (error as Error).message });
    }
    this.set({ working: false });
  }

  async logOut() {
    const key = await this.secrets.get(KEY);
    await this.forget();
    this.set({ member: null, notice: '' });
    // Without a connection the key stays valid until the member removes it, or for 90 days.
    if (key) {
      await server.endKey(setting('serverUrl'), key).catch(() =>
        this.set({ notice: 'You are logged out here. We could not reach vorqify, so you can also remove this key in My account on the website.' }),
      );
    }
  }

  /** The account page also leads to Log in, or to new terms. */
  async website(page: 'account') {
    await vscode.env.openExternal(vscode.Uri.parse(`${server.checkAddress(setting('websiteUrl'))}/${page}`));
  }

  private async attempt(): Promise<server.LoginAttempt | null> {
    const saved = await this.secrets.get(ATTEMPT);
    const attempt = saved ? (JSON.parse(saved) as server.LoginAttempt) : null;
    return attempt && server.isFresh(attempt) ? attempt : null;
  }

  private async forget() {
    await this.secrets.delete(KEY);
    await this.memory.update(MEMBER, undefined);
  }

  private set(values: Partial<Pick<Login, 'member' | 'waiting' | 'working' | 'notice'>>) {
    Object.assign(this, values);
    this.changed.fire();
  }
}
