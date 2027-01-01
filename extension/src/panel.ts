/** The vorqify panel on the side. */
import { randomBytes } from 'node:crypto';
import * as vscode from 'vscode';
import type { Chat } from './chat.ts';
import type { Login } from './login.ts';
import type { Sharing } from './sharing.ts';
import type { FromPanel, PanelState, ShownReport, ToPanel, View } from './protocol.ts';
import { questionHasSecret } from './private.ts';
import { reportProblem } from './server.ts';
import { lastSteps } from './steps.ts';

export const PANEL = 'vorqify.panel';

export class Panel implements vscode.WebviewViewProvider {
  private view: vscode.WebviewView | undefined;
  private tab: PanelState['tab'] = 'ask';
  private problem = '';
  private report: ShownReport | null = null;
  /** Steps done in this window. VS Code's own memory can lag behind for a moment. */
  private readonly done = new Set<string>();
  private planned: NodeJS.Timeout | undefined;
  private readonly context: vscode.ExtensionContext;
  private readonly login: Login;
  private readonly chat: Chat;
  private readonly sharing: Sharing;

  constructor(context: vscode.ExtensionContext, login: Login, chat: Chat, sharing: Sharing) {
    this.context = context;
    this.login = login;
    this.chat = chat;
    this.sharing = sharing;
    login.onDidChange(() => this.draw());
    chat.onDidChange(() => this.draw());
    let questions = 0;
    sharing.onDidChange(() => {
      this.draw();
      // The server writes the work down when the answer is over.
      if (questions && !sharing.shown.questions) setTimeout(() => void chat.count(), 1000);
      questions = sharing.shown.questions;
    });
  }

  resolveWebviewView(view: vscode.WebviewView) {
    this.view = view;
    const { webview } = view;
    webview.options = { enableScripts: true, localResourceRoots: [vscode.Uri.joinPath(this.context.extensionUri, 'dist'), vscode.Uri.joinPath(this.context.extensionUri, 'media')] };
    const file = (...path: string[]) => webview.asWebviewUri(vscode.Uri.joinPath(this.context.extensionUri, ...path));
    const nonce = randomBytes(16).toString('base64url');
    webview.html = `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src ${webview.cspSource}; script-src 'nonce-${nonce}'">
<link rel="stylesheet" href="${file('media', 'panel.css')}">
<title>vorqify</title>
</head>
<body><script nonce="${nonce}" src="${file('dist', 'panel.js')}"></script></body>
</html>`;
    webview.onDidReceiveMessage((message: FromPanel) => this.receive(message));
    view.onDidDispose(() => (this.view = undefined));
  }

  private get state(): PanelState {
    const { member, waiting, notice, working } = this.login;
    const done = (what: string) => this.done.has(`${what}.${member!.id}`) || this.context.globalState.get<boolean>(`vorqify.${what}.${member!.id}`);
    let view: View;
    if (!member) view = waiting ? 'browser' : 'start';
    else if (member.must_accept_terms) view = 'terms';
    else if (this.report) view = 'report';
    else if (!done('offered') && this.sharing.shown.possible) view = 'offer';
    // Someone who shares can look at it before the first question.
    else if (!done('agreed') && this.tab === 'ask') view = 'warning';
    else view = 'main';
    return {
      view, test: this.login.test, report: this.report, tab: this.tab, email: member?.email ?? '', notice: this.problem || notice, loggingIn: working,
      messages: member ? this.chat.messages : [], busy: this.chat.busy, file: this.chat.file, left: this.chat.left, earned: this.chat.earned,
      sharing: this.sharing.shown, improveModel: member?.improve_model ?? null,
    };
  }

  /** At most about 20 times a second, because an answer comes in many small pieces. */
  private draw() {
    this.planned ??= setTimeout(() => {
      this.planned = undefined;
      this.post({ type: 'state', state: this.state });
    }, 50);
  }

  private post(message: ToPanel) {
    void this.view?.webview.postMessage(message);
  }

  private async remember(what: 'offered' | 'agreed') {
    if (!this.login.member) return;
    const step = `${what}.${this.login.member.id}`;
    this.done.add(step);
    await this.context.globalState.update(`vorqify.${step}`, true);
  }

  /** The small agent. Nothing runs before the member allows it. */
  async fix() {
    this.tab = 'ask';
    this.problem = this.state.view === 'main' ? await this.chat.startFix() : '';
    this.draw();
  }

  /** Shows everything that would be sent. */
  startReport() {
    const { version } = this.context.extension.packageJSON as { version: string };
    this.report = {
      stage: 'writing',
      details: [`vorqify ${version}, VS Code ${vscode.version}, ${process.platform} ${process.arch}`, ...lastSteps()].join('\n'),
    };
    this.problem = '';
    this.draw();
  }

  private async sendReport(text: string, details: boolean): Promise<string> {
    const { report } = this;
    if (report?.stage !== 'writing') return '';
    if (text.trim().length < 3) return 'Write in a few words what happened.';
    if (questionHasSecret(text)) return 'This looks like it contains a password or key, so it was not sent. Remove it and try again.';
    const connection = await this.login.connection();
    if (!connection) return 'Log in first.';
    report.stage = 'sending';
    this.draw();
    try {
      await reportProblem(connection.server, connection.key, details ? `${text.trim()}\n\n${report.details}` : text.trim());
      report.stage = 'sent';
      return '';
    } catch (error) {
      report.stage = 'writing';
      return `Your report was not sent. ${(error as Error).message}`;
    }
  }

  private async receive(message: FromPanel) {
    this.problem = '';
    switch (message.type) {
      case 'website': await this.login.open(message.page); break;
      case 'cancelLogin': this.login.cancel(); break;
      case 'code': await this.login.finish(message.code); break;
      case 'terms': await this.login.website('account'); break;
      case 'termsDone': await this.login.refresh(); break;
      case 'offered': await this.remember('offered'); break;
      case 'share':
        await this.remember('offered');
        this.tab = 'share';
        void this.sharing.start();
        break;
      case 'stopSharing': void this.sharing.stop(); break;
      case 'pauseSharing': this.sharing.pause(message.pause); break;
      case 'sharingMode': this.sharing.setMode(message.mode); break;
      case 'improveModel': this.problem = await this.login.improveModel(message.allow); break;
      case 'agreed': await this.remember('agreed'); break;
      case 'tab':
        this.tab = message.tab;
        if (message.tab === 'share') void this.chat.count();
        // Another VS Code of this member may have changed the choice.
        if (message.tab === 'share') void this.login.refresh(true);
        break;
      case 'ask': {
        if (this.state.view !== 'main') break;
        this.problem = await this.chat.ask(message.text);
        if (this.problem || this.chat.messages.at(-1)?.state === 'failed') this.post({ type: 'draft', text: message.text });
        break;
      }
      case 'files':
        this.post({ type: 'files', typed: message.typed, names: await this.chat.suggest(message.typed) });
        return;
      case 'stop': this.chat.stop(); break;
      case 'sendFile': this.chat.setSendFile(message.send); break;
      case 'review': await this.chat.show(message.id); break;
      case 'accept': await this.chat.accept(message.id); break;
      case 'reject': await this.chat.reject(message.id); break;
      case 'newFile': await this.chat.openNewFile(message.id); break;
      case 'fix': await this.fix(); break;
      case 'runTests': await this.chat.runTests(message.id, message.command); break;
      case 'cancelFix': await this.chat.cancelFix(message.id); break;
      case 'undoFix': await this.chat.undoFix(message.id); break;
      case 'openFolder': await vscode.commands.executeCommand('workbench.action.files.openFolder'); break;
      case 'report': this.startReport(); break;
      case 'sendReport': this.problem = await this.sendReport(message.text, message.details); break;
      case 'closeReport': this.report = null; break;
      case 'output': this.chat.showOutput(); break;
    }
    this.draw();
  }
}
