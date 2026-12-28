/** Finds the command that runs a project's tests, and runs it. No VS Code in here, so it is easy to test. */
import { spawn } from 'node:child_process';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';

export interface TestCommand {
  folder: string;
  /** Empty: we don't know it, and the member can type it. */
  command: string;
  /** Folders below with tests of their own, if there are several and we can't choose. */
  others?: string[];
}

const PYTHON_PROJECT = ['pyproject.toml', 'setup.py', 'setup.cfg', 'pytest.ini', 'tox.ini', 'requirements.txt'];
const LOCK_FILES = [['pnpm-lock.yaml', 'pnpm'], ['yarn.lock', 'yarn'], ['bun.lock', 'bun run'], ['bun.lockb', 'bun run']] as const;

const read = (path: string) => {
  try {
    return readFileSync(path, 'utf8');
  } catch {
    return '';
  }
};
const list = (folder: string) => {
  try {
    return readdirSync(folder);
  } catch {
    return [];
  }
};

/** From a folder up to the root, and nothing above it. */
function upTo(root: string, from: string): string[] {
  const folders = [];
  for (let folder = from; !relative(root, folder).startsWith('..'); folder = dirname(folder)) {
    folders.push(folder);
    if (folder === root || folder === dirname(folder)) break;
  }
  return folders.at(-1) === root ? folders : [root];
}

function nodeCommand(root: string, folder: string): string {
  let script: unknown;
  try {
    script = (JSON.parse(read(join(folder, 'package.json'))) as { scripts?: { test?: unknown } }).scripts?.test;
  } catch {
    return '';
  }
  // npm writes this one into every new project.
  if (typeof script !== 'string' || script.includes('no test specified')) return '';
  for (const place of upTo(root, folder)) {
    const found = LOCK_FILES.find(([file]) => existsSync(join(place, file)));
    if (found) return `${found[1]} test`;
  }
  return 'npm test';
}

function pythonCommand(root: string, folder: string): string {
  const names = list(folder);
  const places = [folder, ...['tests', 'test'].filter((name) => names.includes(name)).map((name) => join(folder, name))];
  const tests = places.flatMap((place) => list(place).filter((name) => /^test_.*\.py$|_test\.py$/.test(name)).map((name) => join(place, name)));
  if (!tests.length && !(names.some((name) => PYTHON_PROJECT.includes(name)) && places.length > 1)) return '';
  const windows = process.platform === 'win32';
  let python = windows ? 'python' : 'python3';
  for (const place of upTo(root, folder)) {
    const own = ['.venv', 'venv'].map((name) => join(place, name, ...(windows ? ['Scripts', 'python.exe'] : ['bin', 'python']))).find(existsSync);
    if (own) {
      python = relative(folder, own);
      if (python.includes(' ')) python = `"${python}"`;
      break;
    }
  }
  // unittest comes with Python, pytest must be installed. pytest can run both.
  const texts = tests.slice(0, 20).map(read);
  const settings = ['pyproject.toml', 'pytest.ini', 'setup.cfg', 'tox.ini', 'requirements.txt', 'conftest.py'].map((name) => read(join(folder, name))).join('\n');
  const onlyUnittest = texts.length > 0 && !settings.includes('pytest') && texts.every((text) => /\bunittest\b/.test(text) && !/\bpytest\b/.test(text));
  if (!onlyUnittest) return `${python} -m pytest --tb=short`;
  return places.length > 1 && !tests.some((test) => dirname(test) === folder) ? `${python} -m unittest discover -s ${relative(folder, places[1]!)} -t .` : `${python} -m unittest`;
}

/** Looks next to the open file first, then in the folders above it. */
export function findTests(root: string, from = root): TestCommand {
  for (const folder of upTo(root, from)) {
    const command = nodeCommand(root, folder) || pythonCommand(root, folder);
    if (command) return { folder, command };
  }
  const below = testsBelow(root);
  return below.length === 1 ? below[0]! : { folder: root, command: '', others: below.map(({ folder }) => relative(root, folder)) };
}

const MOST_FOLDERS = 500;
const DEEPEST = 3;

/** The opened folder may only contain the project. */
function testsBelow(root: string): TestCommand[] {
  const found: TestCommand[] = [];
  let folders = [root];
  let seen = 0;
  for (let depth = 0; depth < DEEPEST; depth++) {
    const next: string[] = [];
    for (const parent of folders) {
      let names: string[] = [];
      try {
        names = readdirSync(parent, { withFileTypes: true }).filter((entry) => entry.isDirectory() && !/^(\.|node_modules$|venv$|dist$|build$|target$|__pycache__$)/.test(entry.name)).map(({ name }) => name);
      } catch {
        // A folder that we may not read.
      }
      for (const name of names) {
        if (++seen > MOST_FOLDERS) return found;
        const folder = join(parent, name);
        const command = nodeCommand(root, folder) || pythonCommand(root, folder);
        if (command) found.push({ folder, command });
        else next.push(folder);
      }
    }
    folders = next;
  }
  return found;
}

export interface TestRun {
  passed: boolean;
  output: string;
  /** The tests could not start, or there are none. The model can't repair that. */
  problem: string;
  /** How many tests failed, if the output says so. */
  failed: number | null;
}

/** Enough to find the first failure, and the summary at the end. */
const KEEP = 400_000;
const LONGEST_MINUTES = 10;

/** Colors and other commands for a terminal. */
// eslint-disable-next-line no-control-regex
const plain = (text: string) => text.replace(/\x1b\[[0-9;?]*[A-Za-z]|\x1b\][^\x07]*\x07/g, '').replace(/\r\n?/g, '\n');

export function countFailed(output: string): number | null {
  const last = (pattern: RegExp) => [...output.matchAll(pattern)].at(-1);
  const unittest = last(/^FAILED \(([^)]*)\)/gm);
  if (unittest) return [...unittest[1]!.matchAll(/(?:failures|errors)=(\d+)/g)].reduce((sum, [, count]) => sum + Number(count), 0) || null;
  const pytest = last(/^=+ (.*\b(?:failed|errors?)\b.*) in [\d.]+/gm);
  if (pytest) return [...pytest[1]!.matchAll(/(\d+) (?:failed|errors?)/g)].reduce((sum, [, count]) => sum + Number(count), 0) || null;
  const other = last(/^\s*Tests:?\s+(\d+) failed/gm) ?? last(/^(?:#|ℹ) fail (\d+)/gm) ?? last(/\b(\d+) (?:failed|failing)\b/g);
  return Number(other?.[1]) || null;
}

function problemOf(code: number | null, output: string): string {
  if (code === 126 || code === 127 || /is not recognized as an internal or external command/.test(output)) return 'This command, or a program that it needs, was not found. Is everything installed that the project needs?';
  if (/No module named '?pytest'?/.test(output)) return 'pytest is not installed for this Python. Install it, or change the command.';
  if (/(npm error|npm ERR!)[^\n]*(enoent|package\.json)/i.test(output) && /could not read package\.json/i.test(output)) return 'There is no npm project in this folder.';
  if (/npm error Missing script|npm ERR! Missing script/i.test(output)) return 'This project has no test script.';
  if (/\bno tests ran\b|^Ran 0 tests\b|NO TESTS RAN|No test files found|No tests found/m.test(output) && !countFailed(output)) return 'The command found no tests.';
  return '';
}

/** The settings of VS Code itself must not reach the tests. */
function environment(): NodeJS.ProcessEnv {
  const kept = Object.entries(process.env).filter(([name]) => !/^(ELECTRON_|VSCODE_|NODE_OPTIONS$)/.test(name));
  // CI: test programs then run once, instead of waiting for changes.
  return { ...Object.fromEntries(kept), CI: '1', NO_COLOR: '1' };
}

/** Runs the command in a shell, like a terminal does. `signal` ends it, with everything it started. */
export function runTests({ folder, command }: TestCommand, signal: AbortSignal, onText: (text: string) => void): Promise<TestRun> {
  signal.throwIfAborted();
  return new Promise((resolve, reject) => {
    const windows = process.platform === 'win32';
    const child = spawn(command, { cwd: folder, shell: true, env: environment(), detached: !windows, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
    let output = '';
    let late = false;
    const take = (text: string) => {
      output += text;
      if (output.length > KEEP * 1.5) output = `${output.slice(0, KEEP / 2)}\n…\n${output.slice(-KEEP / 2)}`;
      onText(plain(text));
    };
    for (const stream of [child.stdout, child.stderr]) stream.setEncoding('utf8').on('data', take);
    const end = () => {
      if (!child.pid) return;
      if (windows) spawn('taskkill', ['/pid', String(child.pid), '/T', '/F'], { windowsHide: true });
      else {
        try {
          process.kill(-child.pid, 'SIGKILL');
        } catch {
          // It has just ended by itself.
        }
      }
    };
    signal.addEventListener('abort', end, { once: true });
    const timer = setTimeout(() => {
      late = true;
      end();
    }, LONGEST_MINUTES * 60_000);
    const finish = () => {
      clearTimeout(timer);
      signal.removeEventListener('abort', end);
    };
    child.on('error', (error) => {
      finish();
      reject(error);
    });
    // Something that the tests started may live on and keep the output open.
    child.on('exit', () => setTimeout(end, 1000).unref());
    child.on('close', (code) => {
      finish();
      if (signal.aborted) return reject(signal.reason);
      const text = plain(output);
      const problem = late ? `The tests were still running after ${LONGEST_MINUTES} minutes, so vorqify ended them.` : problemOf(code, text);
      resolve({ passed: code === 0 && !problem, output: text, problem, failed: code === 0 ? null : countFailed(text) });
    });
  });
}
