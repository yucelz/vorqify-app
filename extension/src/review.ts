/** Shows a change next to the file, and puts it in only when the member accepts it. */
import * as vscode from 'vscode';
import { findAgain, withChange, type Placed } from './change.ts';

export const SCHEME = 'vorqify-change';

export interface Change {
  id: number;
  file: vscode.Uri;
  /** The whole file when the question was asked, with \n line ends. */
  before: string;
  placed: Placed;
}

const lineEnds = (text: string) => text.replace(/\r\n/g, '\n');
export const textOf = (document: vscode.TextDocument) => lineEnds(document.getText());

export class Review implements vscode.Disposable {
  private readonly changes = new Map<number, Change>();
  private readonly provider: vscode.Disposable;

  constructor() {
    this.provider = vscode.workspace.registerTextDocumentContentProvider(SCHEME, {
      provideTextDocumentContent: (uri) => {
        const change = this.changes.get(changeId(uri)!);
        if (!change) return '';
        return uri.authority === 'before' ? change.before : withChange(change.before, change.placed);
      },
    });
  }

  dispose() {
    this.provider.dispose();
  }

  async show(change: Change) {
    this.changes.set(change.id, change);
    // The path of a file that was never saved, such as Untitled-1, has no slash. An address needs one.
    const path = change.file.path.replace(/^\/*/, '/');
    const side = (authority: string) => vscode.Uri.from({ scheme: SCHEME, authority, path, query: String(change.id) });
    const name = change.file.path.split('/').pop();
    await vscode.commands.executeCommand('vscode.diff', side('before'), side('after'), `${name}: change from vorqify`, {
      preview: true,
      preserveFocus: true,
      selection: new vscode.Range(change.placed.start, 0, change.placed.start, 0),
    });
  }

  /** Opens the comparison again, if the member has closed it. */
  async again(id: number) {
    const change = this.changes.get(id);
    if (change) await this.show(change);
  }

  /** Returns why it didn't work, or nothing. The file is changed but not saved, so Undo works as always. */
  async accept(id: number): Promise<string> {
    const change = this.changes.get(id);
    if (!change) return 'This change is gone. Ask again.';
    const document = await vscode.workspace.openTextDocument(change.file);
    const lines = findAgain(textOf(document), change.before, change.placed);
    if (!lines) return 'You changed these lines after you asked, so nothing was changed. Ask again.';
    const range = new vscode.Range(lines.start, 0, lines.end, document.lineAt(lines.end).text.length);
    const edit = new vscode.WorkspaceEdit();
    edit.replace(change.file, range, change.placed.text);
    if (!(await vscode.workspace.applyEdit(edit))) return 'VS Code could not change the file. Is it read-only?';
    await this.close(id);
    await vscode.window.showTextDocument(document, { selection: new vscode.Range(lines.start, 0, lines.start, 0) });
    return '';
  }

  /** Closes the comparison, and forgets the change. */
  async close(id: number) {
    const tabs = vscode.window.tabGroups.all
      .flatMap((group) => group.tabs)
      .filter(({ input }) => input instanceof vscode.TabInputTextDiff && input.modified.scheme === SCHEME && changeId(input.modified) === id);
    this.changes.delete(id);
    if (tabs.length) await vscode.window.tabGroups.close(tabs);
  }
}

/** Which change a comparison shows. */
export function changeId(uri: vscode.Uri | undefined): number | undefined {
  return uri?.scheme === SCHEME ? Number(uri.query) : undefined;
}
