/** Turns failing tests into a question for the model, and its answer into a change. No VS Code in here. */
import { readFileSync, realpathSync, statSync } from 'node:fs';
import { homedir } from 'node:os';
import { basename, dirname, extname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { BLOCKS, codeBlock, codeBlocks, definedName, place, placeAll, type Placed } from './change.ts';
import { hasSecret, isSecretFile, withoutSecrets } from './private.ts';
import { countTokens, fence, type Prepared } from './question.ts';

export interface SourceFile {
  /** The full path. */
  path: string;
  /** From the project's folder, for people and for the model. */
  name: string;
  /** With \n line ends. */
  text: string;
}

const SCRIPT = ['ts', 'tsx', 'mts', 'cts', 'js', 'jsx', 'mjs', 'cjs', 'vue', 'svelte'];
const LANGUAGES = [...SCRIPT, 'py', 'rs', 'go', 'java', 'kt', 'rb', 'php', 'c', 'cc', 'cpp', 'h', 'hpp', 'cs', 'swift'];
/** Code that the project did not write itself. */
const NOT_OURS = /(^|[\\/])(node_modules|site-packages|\.?venv|\.git|dist|build|target|__pycache__)([\\/]|$)/;
const MOST_LETTERS = 300_000;

export const isTest = (name: string) =>
  /(^|[\\/])(tests?|__tests__|specs?)[\\/]/.test(name) || /^(test_.*|.*_test\.\w+|.*\.(test|spec)\.\w+|conftest\.py|tests?\.\w+)$/.test(basename(name));

/** A file that may be sent: code, inside the project, and written by its people. */
export function openFile(root: string, path: string): SourceFile | null {
  try {
    // A link must not lead out of the project.
    const real = realpathSync(path);
    const name = relative(realpathSync(root), real);
    if (name.startsWith('..') || isAbsolute(name) || NOT_OURS.test(name) || isSecretFile(real)) return null;
    if (!LANGUAGES.includes(extname(real).slice(1))) return null;
    const about = statSync(real);
    if (!about.isFile() || about.size > MOST_LETTERS) return null;
    return { path: real, name: name.split(sep).join('/'), text: readFileSync(real, 'utf8').replace(/\r\n/g, '\n') };
  } catch {
    return null;
  }
}

/** The files in the output, with the lines that it names. The last ones come first, because errors usually start there. */
export function filesIn(output: string, folder: string): Map<string, number[]> {
  const found = new Map<string, number[]>();
  const pattern = /File "([^"\n]+)", line (\d+)|((?:file:\/\/)?[^\s'"`()<>,;=|]{1,300}?\.[a-z]{1,6})(?:[:(](\d+))?(?![\w.])/g;
  for (const [, quoted, quotedLine, bare, bareLine] of output.matchAll(pattern)) {
    let path = quoted ?? bare!;
    if (path.startsWith('file://')) {
      try {
        path = fileURLToPath(path);
      } catch {
        continue;
      }
    }
    if (!LANGUAGES.includes(extname(path).slice(1))) continue;
    path = resolve(folder, path);
    const lines = found.get(path) ?? [];
    const line = Number(quotedLine ?? bareLine);
    if (line) lines.push(line - 1);
    found.delete(path);
    found.set(path, lines);
  }
  return new Map([...found].reverse());
}

/** The files of the project that this file uses. */
function imports(file: SourceFile, folder: string, root: string): string[] {
  const from = dirname(file.path);
  if (file.name.endsWith('.py')) {
    const modules: [string[], string][] = [];
    const roots = [folder, join(folder, 'src'), from, root, join(root, 'src')];
    for (const [, dots = '', module = '', names = ''] of file.text.matchAll(/^[ \t]*from[ \t]+(\.*)([\w.]*)[ \t]+import[ \t]+(\([^)]*\)|[^#\n]+)/gm)) {
      const start = dots ? [resolve(from, ...Array<string>(dots.length - 1).fill('..'))] : roots;
      const parts = module.split('.').filter(Boolean);
      for (const name of names.match(/\w+/g) ?? []) modules.push([start, join(...parts, name)]);
      if (parts.length) modules.push([start, join(...parts)]);
      else if (dots) modules.push([start, '__init__']);
    }
    for (const [, names = ''] of file.text.matchAll(/^[ \t]*import[ \t]+([\w., \t]+)/gm)) {
      for (const name of names.split(',')) modules.push([roots, join(...name.trim().split(/\s/)[0]!.split('.'))]);
    }
    return modules.flatMap(([starts, module]) => starts.flatMap((start) => [join(start, `${module}.py`), join(start, module, '__init__.py')]));
  }
  if (!SCRIPT.includes(extname(file.name).slice(1))) return [];
  return [...file.text.matchAll(/(?:from|import|require\(|import\()\s*['"](\.{1,2}\/[^'"]*|\.{1,2})['"]/g)].flatMap(([, target]) => {
    const path = resolve(from, target!);
    const bare = path.replace(/\.[mc]?jsx?$/, '');
    return [path, ...SCRIPT.map((ending) => `${bare}.${ending}`), ...SCRIPT.map((ending) => join(path, `index.${ending}`))];
  });
}

export interface Suspects {
  /** The model may change these. The best guess comes first. */
  sources: SourceFile[];
  tests: SourceFile[];
  /** Files that would be needed, but look like they hold a password or key. */
  secret: string[];
  /** The lines that the output names, for each path. */
  lines: Map<string, number[]>;
}

const MOST_SUSPECTS = 12;

/** Which files belong to the failure: those in the output, then what they use, then the open one. */
export function findSuspects(output: string, folder: string, root: string, open?: string): Suspects {
  const named = filesIn(output, folder);
  const found = new Map<string, SourceFile>();
  const lines = new Map<string, number[]>();
  const add = (path: string, places: number[] = []) => {
    const file = found.size < MOST_SUSPECTS ? openFile(root, path) : null;
    if (!file || found.has(file.path)) return;
    found.set(file.path, file);
    lines.set(file.path, places);
  };
  for (const [path, places] of named) add(path, places);
  // Twice, because a test often uses a file that only passes things on.
  for (let step = 0; step < 2; step++) for (const file of [...found.values()]) for (const path of imports(file, folder, root)) add(path);
  if (open) add(open);

  const files = [...found.values()];
  // A file that only passes things on is rarely the mistake.
  const passesOn = ({ text }: SourceFile) => text.split('\n').every((line) => /^\s*($|\/\/|#|export .* from |(import|from|__all__)\b)/.test(line));
  const sources = files.filter(({ name }) => !isTest(name)).sort((a, b) => Number(passesOn(a)) - Number(passesOn(b)));
  return {
    sources: sources.filter(({ text }) => !hasSecret(text)),
    tests: files.filter(({ name }) => isTest(name)).map((file) => ({ ...file, text: withoutSecrets(file.text) })),
    secret: sources.filter(({ text }) => hasSecret(text)).map(({ name }) => name),
    lines,
  };
}

/** The part of the output that says what is wrong, without the member's folders and secrets. */
export function shortOutput(output: string, folder: string, letters: number): string {
  let text = withoutSecrets(output).split(folder + sep).join('').split(folder).join('.').split(homedir()).join('~');
  text = text.replace(/\n{3,}/g, '\n\n').trim();
  if (text.length <= letters) return text;
  const start = Math.max(0, text.search(/^.*(\bFAIL|\bERROR|Error\b|\berror\b|✕|✖|✗|×|not ok|=== FAILURES)/m));
  if (text.length - start <= letters) return `…\n${text.slice(-letters)}`;
  const first = Math.floor(letters * 0.7);
  return `${start ? '…\n' : ''}${text.slice(start, start + first)}\n…\n${text.slice(first - letters)}`;
}

/** Pieces of a long file: around the lines that the output names, or where its words are defined. */
export function excerpt(text: string, places: number[], words: string, letters: number): string | null {
  const lines = text.split('\n');
  const used = new Set(words.match(/[A-Za-z_]\w{2,}/g));
  const defined = lines.flatMap((line, i) => {
    const name = definedName(line);
    return name && used.has(name) ? [i] : [];
  });
  const kept = new Set<number>();
  let left = letters;
  for (const place of [...places.filter((line) => line < lines.length), ...defined]) {
    // More below than above, because a definition starts at its line.
    for (let i = Math.max(0, place - 20); i < Math.min(lines.length, place + 50); i++) {
      if (kept.has(i)) continue;
      left -= lines[i]!.length + 1;
      if (left < 0) break;
      kept.add(i);
    }
  }
  if (!kept.size) return null;
  let last = -1;
  const pieces: string[] = [];
  for (const i of [...kept].sort((a, b) => a - b)) {
    if (i !== last + 1) pieces.push('…');
    pieces.push(lines[i]!);
    last = i;
  }
  if (last < lines.length - 1) pieces.push('…');
  return pieces.join('\n');
}

const RULES = `You are vorqify, a coding agent. You repair code until its tests pass.
Find every mistake in the code that can make the tests fail. Look for more than the output shows, because one error, such as wrong syntax, can hide others. Correct each mistake where it really is: if a constant is wrong, correct the constant and not the functions that use it. The tests are right, so never change them, and never write code that only fits the numbers in a test. Change nothing that is not wrong.
First say in one to three short sentences what was wrong. Then write a line with "File: " and the name of the one file to change. Then give the repaired code: one code block for each function that you changed, complete. For a changed line outside of a function, such as a constant, one code block with only that line. Write nothing else. If more than one file has a mistake, repair only one file now.`;

const OUTPUT_LETTERS = 3500;
const TEST_LETTERS = 3500;
const WHOLE_FILE_LETTERS = 7000;
const MOST_SOURCES = 3;
const LONGEST_ANSWER = 4000;

export interface Repair extends Prepared {
  /** What the model sees and may change. */
  sources: SourceFile[];
  /** Everything that is sent, for the member. */
  names: string[];
}

/** Null: nothing useful fits into this model. `failedBefore` is what earlier tries said. */
export function prepareRepair({ sources, tests, lines }: Suspects, output: string, folder: string, failedBefore: string[], context: number): Repair | null {
  const language = ({ name }: SourceFile) => extname(name).slice(1);
  const show = (file: SourceFile, letters: number) => {
    if (file.text.length <= letters) return { file, whole: true, text: file.text };
    const text = excerpt(file.text, lines.get(file.path) ?? [], output, letters);
    return text === null ? null : { file, whole: false, text };
  };
  // Less and less, until it fits.
  for (const [count, share] of [[MOST_SOURCES, 1], [2, 1], [1, 1], [1, 0.5], [1, 0.25]] as const) {
    const shown = sources.flatMap((file) => show(file, WHOLE_FILE_LETTERS * share) ?? []).slice(0, count);
    if (!shown.length) return null;
    const test = tests.flatMap((file) => show(file, TEST_LETTERS * share) ?? [])[0];
    const parts = [
      `Some tests fail with the code below. This is their output:\n${fence('', shortOutput(output, folder, OUTPUT_LETTERS * share))}`,
      test && `The test file ${test.file.name}${test.whole ? '' : ', only pieces'}:\n${fence(language(test.file), test.text)}`,
      ...shown.map(({ file, whole, text }) => `The file ${file.name}${whole ? '' : ', only pieces'}:\n${fence(language(file), text)}`),
      failedBefore.length && `These repairs were already made, so don't repeat them. Something else is still wrong:\n${failedBefore.map((said) => `- ${said.slice(0, 200)}`).join('\n')}`,
      `Repair ${shown.length === 1 ? shown[0]!.file.name : 'the one file that has the mistakes'}.`,
    ];
    const messages: Prepared['messages'] = [{ role: 'system', content: RULES }, { role: 'user', content: parts.filter(Boolean).join('\n\n') }];
    const left = context - countTokens(messages);
    const longest = Math.max(...shown.map(({ text }) => text.length));
    if (left < countTokens([{ role: 'assistant', content: 'x'.repeat(longest * 1.2 + 600) }])) continue;
    return { messages, maxTokens: Math.min(left, LONGEST_ANSWER), sources: shown.map(({ file }) => file), names: [...(test ? [test.file.name] : []), ...shown.map(({ file }) => file.name)] };
  }
  return null;
}

/** Which file the answer changes, and how. Null: there is no code that fits. */
export function readRepair(answer: string, sources: SourceFile[]): { file: SourceFile; placed: Placed; said: string } | null {
  const code = codeBlock(answer);
  if (!code) return null;
  const said = answer.replace(BLOCKS, '').replace(/^[\s*#`]*File:.*$/gim, '').replace(/(^|\n)[^\n]{0,30}:\s*$/, '').replace(/\n{3,}/g, '\n\n').trim();
  const nameIn = (text: string) => [...text.matchAll(/^[\s*#`]*File:[\s*`]*([^\s`*]+)/gim)].at(-1)?.[1];
  const blocks = codeBlocks(answer).map(({ code, before }) => ({ code, named: nameIn(before) }));
  // One file for each try, so the code for another one is left out.
  const named = blocks.find(({ named }) => named)?.named;
  const codes = blocks.filter((block) => !block.named || block.named === named).map(({ code }) => code);
  // A small model may name a test, or nothing. Then the code itself shows where it belongs.
  const first = sources.filter(({ name }) => named && (name === named || name.endsWith(`/${named}`) || named.endsWith(`/${name}`)));
  for (const file of [...first, ...sources.filter((source) => !first.includes(source))]) {
    const longest = codes.reduce((a, b) => (b.length > a.length ? b : a), '');
    const placed = placeAll(file.text, codes) ?? place(file.text, longest);
    if (placed) return { file, placed, said };
  }
  return null;
}
