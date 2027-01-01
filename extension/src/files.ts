/** Reads an answer that can change several files. No VS Code in here, so it is easy to test. */
import { BLOCKS, difference, merge, place, withChange, type Block, type Placed } from './change.ts';
import type { Attached } from './question.ts';

export interface FileChange {
  file: Attached;
  after: string;
  placed: Placed;
}

const FILE_LINE = /^[\s*#`]*File:[\s*`]*([^\n`*]+?)[\s*`]*$/gim;

/** `complete`: we asked for whole files, and not only for what changed. */
export function readFiles(answer: string, files: Attached[], complete: boolean): { changes: FileChange[]; words: string; newFile?: Block } {
  const codes = new Map<Attached, string[]>();
  const used: string[] = [];
  let newFile: Block | undefined;
  let from = 0;
  for (const match of answer.matchAll(BLOCKS)) {
    const [block, info = '', code = ''] = match;
    const before = answer.slice(from, match.index);
    from = match.index + block.length;
    const line = [...before.matchAll(FILE_LINE)].at(-1);
    const named = line?.[1]!.replace(/^\.\//, '');
    const file = named
      ? files.find(({ name }) => name === named) ?? files.find(({ name }) => name.endsWith(`/${named}`) || named.endsWith(`/${name}`))
      : files.find((file) => change(file, [code], complete));
    if (file) {
      codes.set(file, [...(codes.get(file) ?? []), code]);
      used.push(block);
    } else if (named) newFile ??= { language: info.trim().split(/\s/)[0]!.toLowerCase(), code };
  }
  const changes: FileChange[] = [];
  let failed = false;
  for (const [file, parts] of codes) {
    const after = change(file, parts, complete);
    if (after === null) failed = true;
    else if (after !== file.text) changes.push({ file, after, placed: difference(file.text, after) });
  }
  // Code without a clear place stays in the answer, so that nothing gets lost.
  let words = answer;
  if (!failed) {
    for (const block of used) words = words.replace(block, () => '');
    if (!newFile) words = words.replace(FILE_LINE, '');
  }
  return { changes, words: words.replace(/\n{3,}/g, '\n\n').trim(), newFile };
}

function change({ text, selection }: Attached, codes: string[], complete: boolean): string | null {
  const placed = () => {
    const found = codes.length === 1 ? place(text, codes[0]!, selection) : null;
    return found && withChange(text, found);
  };
  return complete ? placed() ?? merge(text, codes) : merge(text, codes) ?? placed();
}
