/** Finds the code in an answer, and where it belongs in the file. No VS Code in here, so it is easy to test. */

/** Whole lines of a file. Counted from 0, and `end` is included. */
export interface Lines {
  start: number;
  end: number;
}

export interface Block {
  language: string;
  code: string;
}

export interface Placed extends Lines {
  /** What replaces these lines. */
  text: string;
}

/** Comparing takes lines times lines, so very long files are left out. */
const MOST_LINES = 3000;
const MOST_PLACES = 12;

/** The longest finished code block. Its text is the change, the rest explains it. */
export function codeBlock(answer: string): (Block & { before: string; after: string }) | null {
  let best: (Block & { before: string; after: string }) | null = null;
  for (const match of answer.matchAll(/^```([^\n`]*)\n([\s\S]*?)\n?^```[ \t]*$/gm)) {
    const [whole, info = '', code = ''] = match;
    if (best && best.code.length >= code.length) continue;
    const language = info.trim().split(/\s/)[0]!.toLowerCase();
    best = { language, code, before: answer.slice(0, match.index).trim(), after: answer.slice(match.index + whole.length).trim() };
  }
  return best;
}

const isBlank = (line: string | undefined) => !line?.trim();

/** The same lines without blank ones at both ends, or null if nothing is left. */
function trimBlank(lines: string[], { start, end }: Lines): Lines | null {
  while (start <= end && isBlank(lines[start])) start++;
  while (end >= start && isBlank(lines[end])) end--;
  return start <= end ? { start, end } : null;
}

/** How many lines stay the same, in order. */
function sameLines(a: string[], b: string[]): number {
  let previous = new Uint16Array(b.length + 1);
  for (const line of a) {
    const row = new Uint16Array(b.length + 1);
    for (let i = 0; i < b.length; i++) row[i + 1] = line === b[i] ? previous[i]! + 1 : Math.max(previous[i + 1]!, row[i]!);
    previous = row;
  }
  return previous[b.length]!;
}

export function countChanges(before: string, after: string): { added: number; removed: number } {
  const a = before.split('\n');
  const b = after.split('\n');
  const same = sameLines(a, b);
  return { added: b.length - same, removed: a.length - same };
}

/** A model often forgets how far a selected piece was indented. */
function indentLike(code: string[], first: string): string[] {
  const indent = (line: string) => /^\s*/.exec(line)![0];
  const missing = indent(first).slice(indent(code[0]!).length);
  if (!missing || indent(code[0]!) + missing !== indent(first)) return code;
  return code.map((line) => (isBlank(line) ? line : missing + line));
}

const positions = (lines: string[], line: string, from: number, to: number) =>
  lines.flatMap((other, i) => (i >= from && i <= to && other === line ? [i] : [])).slice(0, MOST_PLACES);

/**
 * Which lines of the file the code replaces. Null: it belongs somewhere else, such as in a new file.
 *
 * Small models don't always return exactly what we asked for. Asked for the whole file, they may return one function.
 * Asked for the selected lines, they may add the function below. So we look where the first and the last line of the
 * code already are in the file, and take the place that changes the fewest lines. The member reviews it anyway.
 */
export function place(file: string, code: string, selection?: Lines): Placed | null {
  const lines = file.split('\n');
  let answer = code.split('\n').map((line) => line.trimEnd());
  const used = trimBlank(answer, { start: 0, end: answer.length - 1 });
  if (!used || lines.length > MOST_LINES || answer.length > MOST_LINES) return null;
  answer = answer.slice(used.start, used.end + 1);

  const whole = trimBlank(lines, { start: 0, end: lines.length - 1 });
  if (!whole) return { start: 0, end: lines.length - 1, text: answer.join('\n') + '\n' };
  const compared = lines.map((line) => line.trimEnd());
  const wanted = selection && trimBlank(lines, selection);
  if (wanted) answer = indentLike(answer, compared[wanted.start]!);

  const first = answer[0]!;
  const last = answer.at(-1)!;
  const starts = positions(compared, first, 0, wanted ? wanted.start - 1 : lines.length - 1);
  const ends = positions(compared, last, wanted ? wanted.end + 1 : 0, lines.length - 1);
  if (wanted) {
    starts.push(wanted.start);
    ends.push(wanted.end);
  }

  let best: { place: Lines; changes: number } | null = null;
  const consider = (place: Lines, always: boolean) => {
    const old = compared.slice(place.start, place.end + 1);
    const same = sameLines(old, answer);
    if (!always && same * 2 < old.filter((line) => !isBlank(line)).length) return;
    const changes = old.length + answer.length - 2 * same;
    if (!best || changes < best.changes) best = { place, changes };
  };
  if (wanted) consider(wanted, true);
  else consider(whole, false);
  for (const start of starts) for (const end of ends) if (end >= start) consider({ start, end }, false);
  const found = best as { place: Lines } | null;
  return found && { ...found.place, text: answer.join('\n') };
}

/** The file with the change in it. */
export function withChange(file: string, { start, end, text }: Placed): string {
  const lines = file.split('\n');
  lines.splice(start, end - start + 1, ...text.split('\n'));
  return lines.join('\n');
}

/**
 * Where the old lines are now. The member may have changed other lines while the model was answering.
 * Null: they are gone, or there more than once.
 */
export function findAgain(file: string, before: string, { start, end }: Lines): Lines | null {
  if (file === before) return { start, end };
  const old = before.split('\n').slice(start, end + 1);
  const lines = file.split('\n');
  const found: number[] = [];
  for (let i = 0; i + old.length <= lines.length; i++) if (old.every((line, n) => lines[i + n] === line)) found.push(i);
  return found.length === 1 ? { start: found[0]!, end: found[0]! + old.length - 1 } : null;
}
