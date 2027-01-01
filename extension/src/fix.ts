/** The small agent: runs the project's tests, asks the model for a repair, and repeats until they pass. */
import { dirname, relative } from 'node:path';
import * as vscode from 'vscode';
import { countChanges, withChange } from './change.ts';
import { answer, findModel, type Connection } from './model.ts';
import type { ShownFix, ShownStep } from './protocol.ts';
import { findSuspects, prepareRepair, readRepair } from './repair.ts';
import { textOf, type Review } from './review.ts';
import { findMissing, findTests, runTests, type TestCommand, type TestRun } from './runner.ts';
import { ServerError } from './server.ts';
import { happened, kindOf } from './steps.ts';

export const MOST_TRIES = 5;
/** A model that repeats itself must be able to say something else. So it is also not reminded of what it said. */
const TEMPERATURE_AFTER_A_MISS = 1;
const MOST_MISSES = 2;

export interface Helpers {
  review: Review;
  output: vscode.OutputChannel;
  memory: vscode.Memento;
  connection(): Promise<Connection>;
  newId(): number;
  /** Something to draw. */
  changed(): void;
  /** A question was asked, or given back. */
  asked(): void;
}

interface Touched {
  before: string;
  after: string;
}

/** Why nothing can start, or the folder of the project and the open file. */
export function findProject(open: vscode.TextDocument | undefined): { root: string; open?: string } | string {
  const file = open?.uri.scheme === 'file' ? open.uri : undefined;
  const folder = (file && vscode.workspace.getWorkspaceFolder(file)) ?? vscode.workspace.workspaceFolders?.[0];
  if (!folder) return 'Open the folder of your project first, with File, Open Folder.';
  if (folder.uri.scheme !== 'file') return 'This works only for folders on this computer.';
  if (!vscode.workspace.isTrusted) return 'Tests run your project’s own code. To allow that, open “Workspaces: Manage Workspace Trust” in VS Code and trust this folder.';
  const inside = file && vscode.workspace.getWorkspaceFolder(file) === folder;
  return { root: folder.uri.fsPath, ...(inside && { open: file.fsPath }) };
}

const unsaved = () => vscode.workspace.textDocuments.filter((document) => document.isDirty && document.uri.scheme === 'file').length;

const files = (count: number) => `${count} test file${count === 1 ? '' : 's'}`;

export class Fix {
  readonly shown: ShownFix;
  model = '';
  private readonly root: string;
  private readonly open: string | undefined;
  private readonly tests: TestCommand;
  private readonly helpers: Helpers;
  private running: AbortController | null = null;
  private tries = 0;
  /** Answers in a row that changed nothing. */
  private missed = 0;
  /** What the model said about repairs that did not help. */
  private readonly said: string[] = [];
  private readonly touched = new Map<string, Touched>();
  private last: TestRun | null = null;
  private file: vscode.Uri | null = null;

  constructor({ root, open }: { root: string; open?: string }, helpers: Helpers) {
    this.root = root;
    this.open = open;
    this.helpers = helpers;
    this.tests = findTests(root, open && dirname(open));
    this.tests.command = helpers.memory.get<string>(this.memoryKey) ?? this.tests.command;
    this.shown = {
      stage: 'ask', command: this.tests.command, folder: vscode.workspace.asRelativePath(this.tests.folder, true), problem: '', install: '', others: this.tests.others ?? [], wrongFolder: !this.tests.command,
      unsaved: unsaved(), most: MOST_TRIES, steps: [], note: '', undo: false,
    };
    if (this.tests.folder === root) this.shown.folder = root.split(/[\\/]/).pop()!;
  }

  private get memoryKey() {
    return `vorqify.testCommand.${this.tests.folder}`;
  }

  get busy() {
    return this.running !== null;
  }

  /** The change that waits for the member. */
  get changeId(): number | null {
    return this.shown.stage === 'review' ? this.shown.steps.at(-1)!.change!.id : null;
  }

  /** The file of the change that waits. */
  get changedFile(): string {
    return this.changeId === null ? '' : this.file!.toString();
  }

  stop() {
    this.running?.abort();
  }

  /** The member has seen the command and allows it. */
  async start(command: string) {
    command = command.trim();
    if (this.shown.stage !== 'ask' || this.busy) return;
    if (!command) {
      this.shown.command = '';
      this.shown.problem = 'The command is empty. Type the command that runs your tests, or open the folder of your project.';
      this.shown.wrongFolder = true;
      return this.helpers.changed();
    }
    this.tests.command = this.shown.command = command;
    this.shown.problem = this.shown.install = '';
    await this.work(async (signal) => {
      const run = await this.test(signal);
      const missing = run.passed ? null : findMissing(run.output, this.tests, this.root);
      await this.helpers.memory.update(this.memoryKey, run.problem && !missing ? undefined : command);
      if (missing) {
        // No change of the code can repair that, so it costs no question.
        happened('Tests: a package is missing');
        const { notStarted } = run;
        const names = missing.names.join(', ');
        this.shown.steps = [];
        this.shown.stage = 'ask';
        this.shown.problem = `${notStarted ? `${files(notStarted)} couldn’t start` : run.problem ? 'The tests can’t start' : 'Some tests can’t work'}, because ${missing.names.length > 1 ? `these packages are not installed: ${names}` : `the package ${names} is not installed`}.`;
        this.shown.install = missing.install;
        this.shown.wrongFolder = false;
        return;
      }
      if (run.problem) {
        // Nothing has changed yet, so the member can correct the command.
        this.shown.steps = [];
        this.shown.stage = 'ask';
        this.shown.problem = run.problem;
        this.shown.wrongFolder = true;
        return;
      }
      await this.next(run, signal);
    });
  }

  /** Puts the change in, and runs the same command again. */
  async accept() {
    const id = this.changeId;
    if (id === null || this.busy) return;
    const step = this.shown.steps.at(-1)!;
    await this.work(async (signal) => {
      const path = this.file!.fsPath;
      const document = await vscode.workspace.openTextDocument(this.file!);
      const before = document.getText();
      const problem = await this.helpers.review.accept(id);
      if (problem) {
        step.change!.state = 'rejected';
        await this.helpers.review.close(id);
        return this.end(problem);
      }
      step.change!.state = 'accepted';
      const saved = await document.save();
      this.touched.set(path, { before: this.touched.get(path)?.before ?? before, after: document.getText() });
      this.shown.undo = true;
      if (!saved) return this.end('VS Code could not save the file, so the tests were not run again.');
      this.said.push(step.said || 'A change without an explanation.');
      const run = await this.test(signal);
      if (run.problem) return this.end(run.problem);
      await this.next(run, signal);
    });
  }

  async reject() {
    const id = this.changeId;
    if (id === null || this.busy) return;
    this.shown.steps.at(-1)!.change!.state = 'rejected';
    this.end(this.shown.undo ? 'You rejected this change. The changes before it are still there.' : 'You rejected this change. Nothing was changed.');
    await this.helpers.review.close(id);
  }

  showChange() {
    return this.changeId === null ? undefined : this.helpers.review.again(this.changeId);
  }

  /** Puts all files back, as they were before the first change. */
  async undo() {
    if (!this.shown.undo || this.busy || this.changeId !== null) return;
    const kept: string[] = [];
    for (const [path, { before, after }] of this.touched) {
      const document = await vscode.workspace.openTextDocument(vscode.Uri.file(path)).then((found) => found, () => null);
      const name = relative(this.root, path);
      if (document?.getText() === before) continue;
      if (document?.getText() !== after) {
        kept.push(name);
        continue;
      }
      const edit = new vscode.WorkspaceEdit();
      edit.replace(document.uri, new vscode.Range(0, 0, document.lineCount, 0), before);
      if (!(await vscode.workspace.applyEdit(edit)) || !(await document.save())) kept.push(name);
    }
    this.shown.undo = false;
    this.shown.stage = 'ended';
    this.shown.note = kept.length ? `Not put back, because they were changed since then: ${kept.join(', ')}. The other files are as before.` : 'All changes are undone. The files are as before.';
    this.helpers.changed();
  }

  /** Nothing goes on after this. Changes that were accepted stay. */
  async close() {
    this.stop();
    const id = this.changeId;
    if (id !== null) {
      this.shown.steps.at(-1)!.change!.state = 'rejected';
      await this.helpers.review.close(id);
    }
    if (this.shown.stage === 'ask' || this.shown.stage === 'review') this.end('Cancelled.');
  }

  private end(note: string) {
    this.shown.stage = 'ended';
    this.shown.note = note;
    this.helpers.changed();
  }

  private step(text: string): ShownStep {
    const step: ShownStep = { text, state: 'doing' };
    this.shown.steps.push(step);
    this.helpers.changed();
    return step;
  }

  /** Everything that takes time. Stop ends it at any place. */
  private async work(todo: (signal: AbortSignal) => Promise<void>) {
    const running = (this.running = new AbortController());
    this.shown.stage = 'working';
    this.helpers.changed();
    try {
      await todo(running.signal);
    } catch (error) {
      for (const step of this.shown.steps) if (step.state === 'doing') step.state = 'plain';
      if (running.signal.aborted) this.end('You stopped it.');
      else {
        if (!(error instanceof ServerError)) console.error('vorqify:', error);
        happened(`Repair failed: ${kindOf(error)}`);
        this.end(error instanceof ServerError ? error.message : 'Something went wrong. Try again.');
        this.failure = error;
      }
    }
    this.running = null;
    this.helpers.changed();
  }
  /** Why it ended, if that was not planned. */
  failure: unknown;

  private async test(signal: AbortSignal): Promise<TestRun> {
    const step = this.step('Running the tests');
    // The tests read the files on the disk, not those in the editor.
    await vscode.workspace.saveAll(false);
    const { output } = this.helpers;
    output.clear();
    output.appendLine(`${this.tests.folder}\n> ${this.tests.command}\n`);
    const run = await runTests(this.tests, signal, (text) => output.append(text));
    this.last = run;
    happened(run.passed ? 'Tests: all pass' : run.problem ? 'Tests: did not run' : run.notStarted ? `Tests: ${files(run.notStarted)} could not start` : `Tests: ${run.failed ?? 'some'} failed`);
    step.state = run.passed ? 'good' : 'bad';
    step.text = run.passed ? 'The tests pass' : run.problem ? 'The tests did not run' : run.notStarted ? `${files(run.notStarted)} couldn’t start, so no test ran` : !run.failed ? 'The tests fail' : run.failed === 1 ? '1 test fails' : `${run.failed} tests fail`;
    this.helpers.changed();
    return run;
  }

  private async next(run: TestRun, signal: AbortSignal) {
    if (run.passed) {
      this.shown.stage = 'passed';
      this.shown.note = this.tries ? '' : 'There is nothing to repair, and no question was used.';
      return;
    }
    this.missed = 0;
    while (this.tries < MOST_TRIES) {
      if (await this.ask(signal)) return;
      if (this.missed >= MOST_MISSES && this.tries < MOST_TRIES) {
        return this.end(`The model gave no new repair ${MOST_MISSES} times in a row, so vorqify stopped here and saves your questions. This may be too hard for this model.`);
      }
    }
    this.end(`Some tests still fail after ${MOST_TRIES} tries. This may be too hard for this model. You can keep the changes or undo them.`);
  }

  /** One question to the model. Returns whether to stop asking, because there is a change to look at or no way on. */
  private async ask(signal: AbortSignal): Promise<boolean> {
    const output = this.last!.output;
    const suspects = findSuspects(output, this.tests.folder, this.root, this.open);
    if (!suspects.sources.length) {
      // A test that can't load its code says nothing about the test itself.
      const onlyTests = suspects.tests.length > 0 && !/ModuleNotFoundError|ImportError|Cannot find (module|package)|ERR_MODULE_NOT_FOUND/.test(output);
      if (suspects.secret.length) {
        happened('Repair: nothing sent, a file may contain a password or key');
        this.end(`${suspects.secret.join(', ')} looks like it contains a password or key, so nothing was sent.`);
      } else if (onlyTests) {
        happened('Repair: found no code to repair, only tests');
        this.end('The mistakes seem to be in the tests themselves, because vorqify found no code of yours that they use. A repair never changes tests. To correct the tests, open the test file and use Ask. If they should test other code, open that file and start again.');
      } else {
        happened('Repair: found no code to repair');
        this.end(`The tests failed, but vorqify found no code to repair in the folder ${this.shown.folder}. If this is not your project, open its folder. If it is, open the file with the mistake and start again.`);
        this.shown.wrongFolder = true;
      }
      return true;
    }
    const step = this.step('Asking the model');
    const connection = await this.helpers.connection();
    const model = await findModel(connection, signal);
    this.model = model.name;
    const question = prepareRepair(suspects, output, this.tests.folder, this.missed ? [] : this.said, model.context);
    if (!question) {
      step.state = 'plain';
      this.end('The code around this mistake is too long for this model.');
      return true;
    }
    this.tries++;
    step.text = `Try ${this.tries} of ${MOST_TRIES}: reading ${question.names.join(', ')}`;
    this.helpers.changed();
    let text = '';
    try {
      await answer(connection, { ...question, temperature: this.missed ? TEMPERATURE_AFTER_A_MISS : 0 }, signal, (piece) => {
        text += piece;
        if (!step.said) step.text = `Try ${this.tries} of ${MOST_TRIES}: writing a repair`;
        // The code comes later, as a comparison.
        step.said = text.split(/^(?:```|[*#` ]*File:)/m)[0]!.trim();
        this.helpers.changed();
      }, () => {
        const thinking = `Try ${this.tries} of ${MOST_TRIES}: thinking`;
        if (step.text === thinking) return;
        step.text = thinking;
        this.helpers.changed();
      });
    } finally {
      this.helpers.asked();
    }
    const repair = readRepair(text, question.sources);
    const after = repair && withChange(repair.file.text, repair.placed);
    step.text = `Try ${this.tries} of ${MOST_TRIES}`;
    if (!repair || after === repair.file.text) {
      this.missed++;
      happened(repair ? 'Repair: the model gave back the same code' : 'Repair: no code that fits');
      step.state = 'bad';
      step.text += repair ? ': the model gave back the same code' : ': the answer had no code that fits';
      return false;
    }
    this.missed = 0;
    this.file = vscode.Uri.file(repair.file.path);
    // Someone may have typed in the meantime.
    const before = textOf(await vscode.workspace.openTextDocument(this.file));
    if (before !== repair.file.text) {
      step.state = 'plain';
      this.end(`You changed ${repair.file.name} in the meantime. Start again when you are ready.`);
      return true;
    }
    const id = this.helpers.newId();
    happened('Repair: suggested a change');
    step.state = 'plain';
    step.said = repair.said;
    step.change = { id, file: repair.file.name, ...countChanges(before, after!), state: 'open' };
    this.shown.stage = 'review';
    await this.helpers.review.show({ id, file: this.file, before, placed: repair.placed });
    return true;
  }
}
