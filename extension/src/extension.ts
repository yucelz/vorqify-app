import * as vscode from 'vscode';
import { Chat } from './chat.ts';
import { Login } from './login.ts';
import { Panel, PANEL } from './panel.ts';
import { changeId } from './review.ts';

const openPanel = () => vscode.commands.executeCommand(`${PANEL}.focus`);

export function activate(context: vscode.ExtensionContext) {
  const login = new Login(context);
  const chat = new Chat(login);
  const panel = new Panel(context, login, chat);

  const status = vscode.window.createStatusBarItem('vorqify.status', vscode.StatusBarAlignment.Left, 0);
  status.name = 'vorqify';
  status.command = `${PANEL}.focus`;
  const drawStatus = () => {
    const loggedIn = login.member !== null;
    status.text = loggedIn ? 'vorqify: Not sharing' : 'vorqify: Log in';
    status.tooltip = loggedIn ? `Logged in as ${login.member!.email}. Sharing a GPU isn’t possible yet.` : 'Open the vorqify panel';
    void vscode.commands.executeCommand('setContext', 'vorqify.loggedIn', loggedIn);
  };
  drawStatus();
  status.show();

  const start = async (page: 'register' | 'login') => {
    await openPanel();
    await login.open(page);
  };
  /** The change in the button's own editor, or in the one in front. */
  const change = (uri?: vscode.Uri) => changeId(uri) ?? changeId(vscode.window.activeTextEditor?.document.uri);
  const commands: Record<string, (...values: never[]) => unknown> = {
    register: () => start('register'),
    logIn: () => start('login'),
    logOut: async () => {
      await chat.clear();
      await login.logOut();
    },
    account: () => login.website('account'),
    clear: () => chat.clear(),
    accept: (uri?: vscode.Uri) => chat.accept(change(uri) ?? 0),
    reject: (uri?: vscode.Uri) => chat.reject(change(uri) ?? 0),
  };

  context.subscriptions.push(
    login, chat, status,
    login.onDidChange(drawStatus),
    vscode.window.registerWebviewViewProvider(PANEL, panel),
    vscode.window.registerUriHandler({
      async handleUri({ path, query }) {
        await openPanel();
        if (path === '/login') await login.comeBack(new URLSearchParams(query));
      },
    }),
    ...Object.entries(commands).map(([name, run]) => vscode.commands.registerCommand(`vorqify.${name}`, run)),
  );
  void login.refresh();
}
