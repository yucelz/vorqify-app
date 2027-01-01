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
export const BLOCKS = /^```([^\n`]*)\n([\s\S]*?)\n?^```[ \t]*$/gm;

/** All finished code blocks, each with the text before it. */
export const codeBlocks = (answer: string) => [...answer.matchAll(BLOCKS)].map((match) => ({ code: match[2]!, before: answer.slice(0, match.index) }));

/** The longest finished code block. Its text is the change, the rest explains it. */
export function codeBlock(answer: string): (Block & { before: string; after: string }) | null {
  let best: (Block & { before: string; after: string }) | null = null;
  for (const match of answer.matchAll(BLOCKS)) {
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

/** The name that a line defines, in the usual languages. */
export const definedName = (line: string): string | undefined =>
  /^\s*(?:export\s+)?(?:default\s+)?(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:def|function\*?|class|const|let|fn|func|interface|type)\s+(\w+)/.exec(line)?.[1];

/** The last line of the function that starts here, by its indentation. */
function blockEnd(lines: string[], start: number): number {
  const depth = (line: string) => /^\s*/.exec(line)![0].length;
  let end = start;
  for (let i = start + 1; i < lines.length; i++) {
    const line = lines[i]!;
    if (isBlank(line)) continue;
    if (depth(line) > depth(lines[start]!)) end = i;
    else if (depth(line) === depth(lines[start]!) && /^\s*[)\]}]/.test(line)) {
      end = i;
      if (!/^\s*[)\]].*[:{]$/.test(line)) break;
    } else break;
  }
  return end;
}

/** If the code is one or more functions that the file has too, in the same order: where the old ones are. */
function sameFunctions(lines: string[], code: string[]): Lines | null {
  const at = code.findIndex((line) => definedName(line));
  if (at < 0) return null;
  const names: string[] = [];
  let last = at - 1;
  for (let i = at; i < code.length; i++) {
    if (isBlank(code[i])) continue;
    const name = definedName(code[i]!);
    if (!name) return null;
    names.push(name);
    last = i = blockEnd(code, i);
  }
  if (last !== code.length - 1) return null;
  const depth = /^\s*/;
  // Two classes can have a function with the same name. Then it is the one that is most like the new one.
  const found = lines
    .flatMap((line, i) => (definedName(line) === names[0] ? [i] : []))
    .map((start) => ({ start, same: sameLines(lines.slice(start, blockEnd(lines, start) + 1), code.slice(at)) }))
    .sort((a, b) => b.same - a.same);
  if (!found.length || found[0]!.same === found[1]?.same) return null;
  const start = found[0]!.start;
  let end = blockEnd(lines, start);
  for (const name of names.slice(1)) {
    const next = lines.findIndex((line, i) => i > end && !isBlank(line));
    if (next < 0 || definedName(lines[next]!) !== name || depth.exec(lines[next]!)![0] !== depth.exec(lines[start]!)![0]) return null;
    end = blockEnd(lines, next);
  }
  // Its comment may have come with it.
  if (!code.slice(0, at).every((line, i) => lines[start - at + i]?.trim() === line.trim())) return null;
  return { start: start - at, end };
}

/** The name that a line gives a value, such as a constant. */
const assignedName = (line: string): string | undefined => /^\s*([A-Za-z_]\w*)\s*(?::[^=]+)?=(?![=>])/.exec(line)?.[1];

/** One after the other: functions, classes and named values, each with the comments above it. Null: there is something else too. */
function namedPieces(code: string[]): string[][] | null {
  const pieces: string[][] = [];
  let start = -1;
  for (let i = 0; i < code.length; i++) {
    const line = code[i]!;
    if (isBlank(line)) continue;
    if (start < 0) start = i;
    if (/^\s*(#|\/\/|@)/.test(line)) continue;
    if (!definedName(line) && !assignedName(line)) return null;
    i = blockEnd(code, i);
    pieces.push(code.slice(start, i + 1));
    start = -1;
  }
  return start < 0 && pieces.length ? pieces : null;
}

function placePiece(lines: string[], piece: string[]): Placed | null {
  let found = sameFunctions(lines, piece);
  if (!found) {
    const at = piece.findIndex((line) => assignedName(line));
    if (at < 0 || piece.slice(0, at).some((line) => definedName(line))) return null;
    const indent = (line: string) => /^\s*/.exec(line)![0];
    const starts = lines.flatMap((line, i) => (assignedName(line) === assignedName(piece[at]!) && indent(line) === indent(piece[at]!) ? [i] : []));
    // The same name in two places: we can't know which one is meant.
    if (starts.length !== 1) return null;
    const start = starts[0]!;
    if (!piece.slice(0, at).every((line, i) => lines[start - at + i]?.trim() === line.trim())) return null;
    found = { start: start - at, end: blockEnd(lines, start) };
  }
  return { ...found, text: indentLike(piece, lines[found.start]!).join('\n') };
}

/** Several corrections of one file, as one change from the first to the last. Code that has no clear place is left out. Null: nothing has one. */
export function placeAll(file: string, codes: string[]): Placed | null {
  const lines = file.split('\n');
  if (lines.length > MOST_LINES) return null;
  const compared = lines.map((line) => line.trimEnd());
  let all: Placed[] = [];
  for (const code of codes) {
    const places = namedPieces(code.split('\n').map((line) => line.trimEnd()))?.map((piece) => placePiece(compared, piece));
    for (const place of places?.every((place) => place !== null) ? (places as Placed[]) : []) {
      // If the answer has the same function twice, the last one counts.
      all = [...all.filter(({ start, end }) => end < place.start || start > place.end), place];
    }
  }
  if (!all.length) return null;
  all.sort((a, b) => a.start - b.start);
  const text = all.flatMap((place, i) => [...(i ? lines.slice(all[i - 1]!.end + 1, place.start) : []), place.text]);
  return { start: all[0]!.start, end: all.at(-1)!.end, text: text.join('\n') };
}

const IMPORT = /^(import\b|from\s+\S+\s+import\b|use\s+[\w:]|(const|let|var)\s+[\w{}\s,]+=\s*require\()/;

/**
 * The whole file with changed functions put in, and new ones added. Null: the code also has something else.
 * New imports go below the old ones, and new functions to the end.
 */
export function merge(file: string, codes: string[]): string | null {
  let lines = file.split('\n');
  if (lines.length > MOST_LINES) return null;
  for (const code of codes) {
    const imports: string[] = [];
    const rest: string[] = [];
    const all = code.split('\n').map((line) => line.trimEnd());
    for (let i = 0; i < all.length; i++) {
      if (!IMPORT.test(all[i]!)) {
        rest.push(all[i]!);
        continue;
      }
      // One import can go over several lines.
      const end = /[({]\s*$/.test(all[i]!) ? all.findIndex((line, n) => n > i && /^\s*[)}]/.test(line)) : i;
      if (end < 0) return null;
      imports.push(all.slice(i, end + 1).join('\n'));
      i = end;
    }
    const pieces = rest.some((line) => !isBlank(line)) ? namedPieces(rest) : [];
    if (!pieces) return null;
    for (const piece of pieces) {
      const compared = lines.map((line) => line.trimEnd());
      const placed = placePiece(compared, piece);
      if (placed) {
        lines = withChange(lines.join('\n'), placed).split('\n');
        continue;
      }
      // Something indented belongs into a class, and we can't know which one.
      const first = piece.find((line) => !/^\s*(#|\/\/|@)/.test(line))!;
      const name = definedName(first) ?? assignedName(first);
      if (/^\s/.test(first) || compared.some((line) => !/^\s/.test(line) && (definedName(line) ?? assignedName(line)) === name)) return null;
      const main = compared.findIndex((line) => /^if __name__\s*==/.test(line));
      let at = main < 0 ? lines.length : main;
      while (at > 0 && isBlank(lines[at - 1])) at--;
      const gap = Array<string>(at === 0 ? 0 : /^\s*(async\s+)?(def|class)\b/.test(first) ? 2 : 1).fill('');
      const after = main < 0 ? [''] : ['', '', ...lines.slice(main)];
      lines = [...lines.slice(0, at), ...gap, ...piece, ...after];
    }
    const text = lines.join('\n');
    const missing = imports.filter((line) => !text.includes(line));
    if (!missing.length) continue;
    let last = lines.findLastIndex((line) => IMPORT.test(line));
    if (last >= 0 && /[({]\s*$/.test(lines[last]!)) last = lines.findIndex((line, n) => n > last && /^\s*[)}]/.test(line));
    // Without imports, they go below the first comments.
    if (last < 0) while (/^\s*(#|\/\/|["'](use |""|'').*["']\s*;?$)/.test(lines[last + 1] ?? '')) last++;
    const alone = !lines.some((line) => IMPORT.test(line));
    lines.splice(last + 1, 0, ...(alone && last >= 0 ? [''] : []), ...missing.flatMap((line) => line.split('\n')), ...(alone && last < 0 ? [''] : []));
  }
  return lines.join('\n');
}

/** The lines that are different, as one change. */
export function difference(before: string, after: string): Placed {
  const a = before.split('\n');
  const b = after.split('\n');
  let start = 0;
  while (start < a.length - 1 && start < b.length - 1 && a[start] === b[start]) start++;
  let end = 0;
  // At least one line stays, because a change needs a place in the file.
  while (end < a.length - start - 1 && end < b.length - start - 1 && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  return { start, end: a.length - 1 - end, text: b.slice(start, b.length - end).join('\n') };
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
  const known = wanted ? null : sameFunctions(compared, answer);
  if (wanted ?? known) answer = indentLike(answer, compared[(wanted ?? known)!.start]!);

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
  if (known) consider(known, true);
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
