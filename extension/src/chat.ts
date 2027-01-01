/** The conversation: what was asked, the answers, and the changes in them. */
import * as vscode from 'vscode';
import { codeBlock, countChanges, place, withChange, type Block } from './change.ts';
import { readFiles } from './files.ts';
import { findProject, Fix } from './fix.ts';
import type { Login } from './login.ts';
import { findNamed, fitting, isText, mention, mentionsIn, some, suggest } from './mention.ts';
import { answer, findModel } from './model.ts';
import { hasSecret, isSecretFile, questionHasSecret } from './private.ts';
import type { PanelState, ShownMessage } from './protocol.ts';
import { allComplete, prepare, roomFor, type Attached } from './question.ts';
import { Review, textOf, type Change } from './review.ts';
import { getUsage, isTest, ServerError, type Usage } from './server.ts';
import { happened, kindOf } from './steps.ts';

/** On a server on this computer, the member starts the model. */
const START_MODEL = 'VS Code uses the vorqify server on this computer, and no model is running there. For online answers, open the VS Code settings, search for vorqify, and enter the online addresses. For a local test, run bash tests/local/start.sh in your vorqify-app folder.';
const noModel = (error: ServerError, server = '') => isTest(server) ? START_MODEL : error.message;

interface Entry {
  shown: ShownMessage;
  changes?: Change[];
  code?: Block;
  fix?: Fix;
}

/** A file that goes with a question. */
interface Sent extends Attached {
  uri: vscode.Uri;
}

/** Folders with code that the project did not write itself. */
const LEFT_OUT = '**/{node_modules,bower_components,.git,.venv,venv,site-packages,__pycache__,dist,build,target,out,.next,.astro,coverage}/**';
const MOST_FILES = 10_000;
/** The list of files is used again while someone types. */
const LIST_SECONDS = 10;

const refused = (message: string) => new ServerError('question_refused', message);

export class Chat implements vscode.Disposable {
  private entries: Entry[] = [];
  private nextId = 1;
  private running: AbortController | null = null;
  private editor: vscode.TextEditor | undefined;
  private sendFile = true;
  private usage: Usage | null = null;
  private usageOf = '';
  private readonly login: Login;
  private readonly memory: vscode.Memento;
  private readonly review = new Review();
  private readonly output = vscode.window.createOutputChannel('vorqify tests');
  private readonly changed = new vscode.EventEmitter<void>();
  readonly onDidChange = this.changed.event;
  private readonly listeners: vscode.Disposable[];

  constructor(login: Login, memory: vscode.Memento) {
    this.login = login;
    this.memory = memory;
    this.follow(vscode.window.activeTextEditor);
    this.listeners = [
      vscode.window.onDidChangeActiveTextEditor((editor) => this.follow(editor)),
      vscode.window.onDidChangeTextEditorSelection(({ textEditor }) => {
        if (textEditor === this.editor) this.changed.fire();
      }),
      vscode.workspace.onDidCloseTextDocument((document) => {
        if (document === this.editor?.document) this.follow(undefined);
      }),
      login.onDidChange(() => {
        const id = login.member?.id ?? '';
        if (id === this.usageOf) return;
        this.usageOf = id;
        this.usage = null;
        void this.count();
      }),
    ];
  }

  dispose() {
    this.stop();
    for (const thing of [this.review, this.output, this.changed, ...this.listeners]) thing.dispose();
  }

  get messages(): ShownMessage[] {
    return this.entries.map(({ shown }) => shown);
  }

  get busy() {
    return this.running !== null || this.entries.some(({ fix }) => fix?.busy);
  }

  /** The file that goes with the next question. */
  get file(): PanelState['file'] {
    if (!this.editor) return null;
    const { document } = this.editor;
    const selection = this.selection();
    const lines = !selection ? '' : selection.start === selection.end ? `line ${selection.start + 1}` : `lines ${selection.start + 1} to ${selection.end + 1}`;
    const blocked = isSecretFile(document.fileName) ? 'is not sent, because files like this often hold passwords or keys' : '';
    return { name: nameOf(document), lines, sent: this.sendFile && !blocked, blocked };
  }

  /** The free questions that are left today, if we know it. */
  get left(): PanelState['left'] {
    if (!this.usage) return null;
    const { asked, limit, resets_at } = this.usage;
    const newDay = Date.now() >= Date.parse(resets_at);
    return { questions: newDay ? limit : Math.max(0, limit - asked), limit, resetsAt: resets_at };
  }

  /** What the member's computers have earned, if we know it. */
  get earned(): PanelState['earned'] {
    return this.usage?.earned ?? null;
  }

  /** Asks the server, because questions from other computers count too. */
  async count() {
    const member = this.usageOf;
    const connection = member ? await this.login.connection() : null;
    if (!connection) return;
    // Without an answer the old number stays. The server decides anyway.
    const usage = await getUsage(connection.server, connection.key).catch(() => null);
    if (!usage || member !== this.usageOf) return;
    this.usage = usage;
    this.changed.fire();
  }

  setSendFile(send: boolean) {
    this.sendFile = send;
    this.changed.fire();
  }

  private list: { at: number; files: Promise<Map<string, vscode.Uri>> } | null = null;

  /** The text files of the project, with their names from its folder. */
  private files(): Promise<Map<string, vscode.Uri>> {
    if (!this.list || Date.now() - this.list.at > LIST_SECONDS * 1000) {
      const files = Promise.resolve(vscode.workspace.findFiles('**/*', LEFT_OUT, MOST_FILES)).then(
        (found) => new Map(found.map((uri) => [vscode.workspace.asRelativePath(uri), uri] as const).filter(([name]) => isText(name))),
      );
      this.list = { at: Date.now(), files };
    }
    return this.list.files;
  }

  /** What to show while someone types after @. */
  async suggest(typed: string): Promise<string[]> {
    const open = vscode.window.tabGroups.all.flatMap(({ tabs }) => tabs).flatMap(({ input }) => (input instanceof vscode.TabInputText ? [vscode.workspace.asRelativePath(input.uri)] : []));
    return suggest(typed, [...(await this.files()).keys()], open);
  }

  /** Reads the files that the question names with @. Throws if something can't be sent. */
  private async named(question: string, room: number): Promise<{ files: Sent[]; leftOut: string[] }> {
    if (!mentionsIn(question).length) return { files: [], leftOut: [] };
    this.list = null;
    const known = await this.files();
    const { files: names, folders, problem } = findNamed(question, [...known.keys()]);
    if (problem) throw refused(problem);
    const all = [...new Set([...names, ...[...folders.values()].flat()])];
    const size = async (name: string) => ({ name, letters: await vscode.workspace.fs.stat(known.get(name)!).then(({ size }) => size, () => 0) });
    const sizes = await Promise.all(all.map(size));
    if (sizes.reduce((sum, { letters }) => sum + letters, 0) > room) {
      const fit = fitting(sizes, room);
      const what = folders.size ? `${[...folders.keys()].join(', ')} ${folders.size > 1 ? 'are' : 'is'} too big for one question (${all.length} files)` : 'These files are too long for one question';
      throw refused(`${what}, so nothing was sent. ${fit.length ? `These would fit together: ${some(fit.map(mention))}. Name only the files that you need.` : 'Open the file, select the lines you need, and ask without @.'}`);
    }
    const files: Sent[] = [];
    const leftOut: string[] = [];
    for (const name of all) {
      const uri = known.get(name)!;
      const document = await vscode.workspace.openTextDocument(uri).then((found) => found, () => null);
      const text = document && textOf(document);
      if (text === null) leftOut.push(`${name} (can’t be read)`);
      else if (!hasSecret(text)) files.push({ name, language: document!.languageId, text, uri });
      // In a folder it is left out. A file that was asked for by name must not be missing without a word.
      else if (names.includes(name)) throw refused(`${name} looks like it contains a password or key, so nothing was sent. Ask without this file.`);
      else leftOut.push(`${name} (looks like it contains a password or key)`);
    }
    return { files, leftOut };
  }

  /** Returns why the question was not sent, or nothing. */
  async ask(question: string): Promise<string> {
    question = question.trim();
    if (!question || this.busy) return '';
    if (questionHasSecret(question)) return 'This looks like it contains a password or key, so it was not sent. Remove it and try again.';
    const document = this.file?.sent ? this.editor!.document : undefined;
    const selection = document && this.selection();
    const file: Attached | undefined = document && { name: nameOf(document), language: document.languageId, text: textOf(document), selection };
    const secretFile = !!file && hasSecret(file.text);
    if (secretFile) {
      const selected = selection && file.text.split('\n').slice(selection.start, selection.end + 1).join('\n');
      if (!selected || hasSecret(selected)) {
        return `${file.name} looks like it contains a password or key, so nothing was sent. Select only the lines you need, or ask without the file.`;
      }
    }

    const shown: ShownMessage = {
      id: this.nextId++, question, answer: '', state: 'waiting', note: '', model: '',
      sent: file ? [file.name, this.file!.lines].filter(Boolean).join(', ') : '',
    };
    const earlier = this.entries.filter((entry) => entry.shown.state === 'done' && !entry.fix).map((entry) => entry.shown);
    const entry: Entry = { shown };
    this.entries.push(entry);
    const running = (this.running = new AbortController());
    this.changed.fire();
    try {
      const connection = await this.login.connection();
      if (!connection) throw new ServerError('not_logged_in', 'Log in first.');
      const model = await findModel(connection, running.signal);
      shown.model = model.name;
      const { files: named, leftOut } = await this.named(question, roomFor(model.context, question));
      const others = named.filter(({ uri }) => uri.toString() !== document?.uri.toString());
      if (file && others.length) file.name = vscode.workspace.asRelativePath(document!.uri);
      const sent: Sent[] = [...(file ? [{ ...file, uri: document!.uri }] : []), ...others];
      if (others.length) shown.sent = some([...(shown.sent ? [shown.sent] : []), ...others.map(({ name }) => name)], 30);
      this.changed.fire();
      const prepared = prepare(question, file, secretFile, earlier, model.context, others);
      if (!prepared && others.length) throw refused('The files together are too long for one question, so nothing was sent. Name fewer files, or press × to leave out the open file.');
      if (!prepared) {
        throw new ServerError('question_refused', file && !selection
          ? `${file.name} is too long for this model. Select the lines you need and ask again.`
          : 'This is too long for this model. Ask with less code.');
      }
      const complete = await answer(connection, prepared, running.signal, (text) => {
        shown.answer += text;
        shown.state = 'writing';
        this.changed.fire();
      }, () => {
        if (shown.state !== 'waiting') return;
        shown.state = 'thinking';
        this.changed.fire();
      });
      shown.state = 'done';
      happened(complete ? 'A question was answered' : 'An answer was cut off');
      if (!complete) shown.note = 'The answer became too long and was cut off.';
      else if (others.length) await this.useFiles(entry, sent);
      else await this.useCode(entry, document?.uri, file);
      if (leftOut.length) shown.note = [shown.note, `Not sent: ${some(leftOut)}.`].filter(Boolean).join(' ');
    } catch (error) {
      if (running.signal.aborted) {
        shown.state = 'stopped';
        happened('A question was stopped');
        shown.note = 'You stopped this answer.';
      } else {
        shown.state = 'failed';
        happened(`A question failed: ${kindOf(error)}`);
        const known = error instanceof ServerError ? error : null;
        shown.note = known?.code === 'model_offline' ? noModel(known, (await this.login.connection())?.server) : known?.message ?? 'Something went wrong. Try again.';
        if (!known) console.error('vorqify:', error);
        // The panel then shows Log in, or the new texts.
        if (known?.code === 'not_logged_in' || known?.code === 'terms_changed') void this.login.refresh();
      }
    }
    if (this.running === running) this.running = null;
    this.changed.fire();
    void this.count();
    return '';
  }

  stop() {
    this.running?.abort();
    for (const { fix } of this.entries) fix?.stop();
  }

  /** Offers to run the tests. Nothing runs yet. Returns why it can't, or nothing. */
  async startFix(): Promise<string> {
    if (this.busy) return '';
    const project = findProject(this.editor?.document);
    if (typeof project === 'string') return project;
    // One at a time. The changes of an earlier one stay.
    for (const { fix } of this.entries) await fix?.close();
    this.entries = this.entries.filter(({ fix }) => !fix || fix.shown.steps.length);
    const fix = new Fix(project, {
      review: this.review,
      output: this.output,
      memory: this.memory,
      connection: async () => {
        const connection = await this.login.connection();
        if (!connection) throw new ServerError('not_logged_in', 'Log in first.');
        return connection;
      },
      newId: () => this.nextId++,
      changed: () => {
        shown.model = fix.model;
        this.changed.fire();
      },
      asked: () => void this.count(),
    });
    const shown: ShownMessage = { id: this.nextId++, question: 'Fix my code until the tests pass', sent: '', answer: '', state: 'done', note: '', model: '', fix: fix.shown };
    this.entries.push({ shown, fix });
    this.changed.fire();
    return '';
  }

  async runTests(id: number, command: string) {
    await this.withFix(id, (fix) => fix.start(command));
  }

  async cancelFix(id: number) {
    const fix = this.find(id)?.fix;
    await fix?.close();
    if (!fix?.shown.steps.length) this.entries = this.entries.filter((entry) => entry.shown.id !== id);
    this.changed.fire();
  }

  async undoFix(id: number) {
    await this.withFix(id, (fix) => fix.undo());
  }

  showOutput() {
    this.output.show(true);
  }

  /** Only one thing works at a time. */
  private async withFix(id: number, todo: (fix: Fix) => Promise<void>) {
    const fix = this.find(id)?.fix;
    if (!fix) return;
    if (this.busy) {
      void vscode.window.showInformationMessage('vorqify is still working. Wait until it is finished, or press Stop.');
      return;
    }
    await todo(fix);
    const known = fix.failure instanceof ServerError ? fix.failure : null;
    const code = known?.code;
    if (known?.code === 'model_offline') fix.shown.note = noModel(known, (await this.login.connection())?.server);
    this.changed.fire();
    // The panel then shows Log in, or the new texts.
    if (code === 'not_logged_in' || code === 'terms_changed') void this.login.refresh();
  }

  /** The small agent, if this change is one of its repairs. */
  private fixOf(change: number) {
    return this.entries.find(({ fix }) => fix && fix.changeId === change);
  }

  async clear() {
    this.stop();
    for (const { fix } of this.entries) void fix?.close();
    const open = this.entries.flatMap(({ shown }) => shown.changes ?? []).filter(({ state }) => state === 'open');
    this.entries = [];
    this.changed.fire();
    for (const { id } of open) await this.review.close(id);
  }

  async show(id: number) {
    await this.fixOf(id)?.fix!.showChange();
    const change = this.changeOf(id)?.change;
    if (change) await this.review.show(change);
  }

  async accept(id: number) {
    const repair = this.fixOf(id);
    if (repair) return this.withFix(repair.shown.id, (fix) => fix.accept());
    const found = this.changeOf(id);
    if (found?.shown.state !== 'open') return;
    found.entry.shown.note = await this.review.accept(id);
    if (!found.entry.shown.note) found.shown.state = 'accepted';
    this.changed.fire();
    if (found.shown.state === 'accepted') await this.showNext(found.entry);
  }

  async reject(id: number, next = true) {
    const repair = this.fixOf(id);
    if (repair) return this.withFix(repair.shown.id, (fix) => fix.reject());
    const found = this.changeOf(id);
    if (found?.shown.state !== 'open') return;
    found.shown.state = 'rejected';
    found.entry.shown.note = '';
    this.changed.fire();
    await this.review.close(id);
    if (next) await this.showNext(found.entry);
  }

  /** An answer can change several files. They are looked at one after the other. */
  private async showNext({ shown, changes }: Entry) {
    const open = shown.changes?.find(({ state }) => state === 'open');
    const change = open && changes?.find(({ id }) => id === open.id);
    if (change) await this.review.show(change);
  }

  private changeOf(id: number) {
    for (const entry of this.entries) {
      const change = entry.changes?.find((change) => change.id === id);
      if (change) return { entry, change, shown: entry.shown.changes!.find((shown) => shown.id === id)! };
    }
    return undefined;
  }

  async openNewFile(id: number) {
    const code = this.find(id)?.code;
    if (!code) return;
    const known = await vscode.languages.getLanguages();
    const language = known.includes(code.language) ? code.language : undefined;
    await vscode.window.showTextDocument(await vscode.workspace.openTextDocument({ content: code.code + '\n', language }), { preview: false });
  }

  /** Looks for code in a finished answer. It becomes a change of the file, or code for a new file. */
  private async useCode(entry: Entry, uri: vscode.Uri | undefined, file: Attached | undefined) {
    const { shown } = entry;
    const code = codeBlock(shown.answer);
    if (!code) return;
    const placed = file && place(file.text, code.code, file.selection);
    if (!uri || !placed) {
      entry.code = code;
      shown.newCode = true;
      return;
    }
    const after = withChange(file.text, placed);
    // Without the code, a last line such as "Code:" says nothing.
    const words = [code.before.replace(/(^|\n)[^\n]{0,30}:$/, '').trim(), code.after].filter(Boolean).join('\n\n');
    shown.answer = words || 'Here is the change.';
    if (after === file.text) {
      shown.note = 'The model gave back the same code, so there is nothing to change.';
      return;
    }
    await this.offer(entry, [{ uri, name: file.name, before: file.text, after, placed }]);
  }

  /** The same for an answer that can change several files. */
  private async useFiles(entry: Entry, files: Sent[]) {
    const { shown } = entry;
    const { changes, words, newFile } = readFiles(shown.answer, files, allComplete(files));
    if (newFile) {
      entry.code = newFile;
      shown.newCode = true;
    }
    if (!changes.length) return;
    shown.answer = words || 'Here are the changes.';
    await this.offer(entry, changes.map(({ file, after, placed }) => ({ uri: (file as Sent).uri, name: file.name, before: file.text, after, placed })));
  }

  private async offer(entry: Entry, changes: { uri: vscode.Uri; name: string; before: string; after: string; placed: Change['placed'] }[]) {
    // Only one change of a file can be open, because the next one starts from the file as it is.
    const same = new Set(changes.map(({ uri }) => uri.toString()));
    for (const other of this.entries) {
      for (const { id, file } of other.changes ?? []) if (same.has(file.toString())) await this.reject(id, false);
    }
    entry.changes = changes.map(({ uri, before, placed }) => ({ id: this.nextId++, file: uri, before, placed }));
    entry.shown.changes = changes.map(({ name, before, after }, i) => ({ id: entry.changes![i]!.id, file: name, ...countChanges(before, after), state: 'open' }));
    await this.showNext(entry);
  }

  private find(id: number) {
    return this.entries.find(({ shown }) => shown.id === id);
  }

  /** Remembers the last real file, also while the member looks at a change or at the panel. */
  private follow(editor: vscode.TextEditor | undefined) {
    if (editor && !['file', 'untitled', 'vscode-remote', 'vscode-vfs'].includes(editor.document.uri.scheme)) return;
    if (!editor && this.editor && !this.editor.document.isClosed) return;
    if (editor?.document !== this.editor?.document) this.sendFile = true;
    this.editor = editor;
    this.changed.fire();
  }

  /** Whole lines, because models work better with them. */
  private selection() {
    const selection = this.editor?.selection;
    if (!selection || selection.isEmpty) return undefined;
    const end = selection.end.character === 0 ? selection.end.line - 1 : selection.end.line;
    return { start: selection.start.line, end };
  }
}

const nameOf = (document: vscode.TextDocument) => document.uri.path.split('/').pop()!;
