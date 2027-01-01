import assert from 'node:assert/strict';
import { test } from 'node:test';
import { codeBlock, countChanges, findAgain, place, withChange } from '../src/change.ts';

const FILE = `import re

UNITS = {"s": 1, "m": 60, "h": 3600}


def parse(text):
    """Turn '90s' into seconds."""
    number, unit = text[:-1], text[-1]
    return int(number) * UNITS[unit]


def show(seconds):
    hours, rest = divmod(seconds, 3600)
    return f"{hours}h{rest}s"
`;
const PARSE = { start: 5, end: 8 };
const NEW_PARSE = `def parse(text):
    """Turn '90s' into seconds."""
    number, unit = text[:-1], text[-1]
    if unit not in UNITS:
        raise ValueError(unit)
    return int(number) * UNITS[unit]`;

const change = (file: string, code: string, selection?: { start: number; end: number }) => {
  const placed = place(file, code, selection);
  return placed && withChange(file, placed);
};
const EXPECTED = FILE.replace(/def parse[\s\S]*?UNITS\[unit\]/, () => NEW_PARSE);

test('finds the code in an answer', () => {
  const found = codeBlock('I changed it.\n\n```Python title\nx = 1\n```\nDone.')!;
  assert.deepEqual(found, { language: 'python', code: 'x = 1', before: 'I changed it.', after: 'Done.' });
  assert.equal(codeBlock('```\na\n```\nand\n```js\nlonger()\n```')!.code, 'longer()');
  assert.equal(codeBlock('No code, only `this`.'), null);
  assert.equal(codeBlock('```python\nnever finished'), null);
});

test('a whole file replaces the file', () => {
  assert.equal(change(FILE, EXPECTED), EXPECTED);
  assert.equal(change(FILE, FILE), FILE);
  assert.equal(change('', 'x = 1'), 'x = 1\n');
});

test('selected lines are replaced, and nothing else', () => {
  assert.equal(change(FILE, NEW_PARSE, PARSE), EXPECTED);
  // Also when blank lines are selected with them, or when everything is new.
  assert.equal(change(FILE, NEW_PARSE, { start: 3, end: 10 }), EXPECTED);
  assert.equal(change(FILE, 'parse = None', PARSE), FILE.replace(/def parse[\s\S]*?UNITS\[unit\]/, 'parse = None'));
});

test('one function finds its place without a selection', () => {
  assert.equal(change(FILE, NEW_PARSE), EXPECTED);
});

test('a function below the selection does not appear twice', () => {
  const below = FILE.slice(FILE.indexOf('def show')).trimEnd();
  assert.equal(change(FILE, `${NEW_PARSE}\n\n\n${below}`, PARSE), EXPECTED);
  assert.equal(change(FILE, EXPECTED, PARSE), EXPECTED);
});

test('a function in brackets ends at its own bracket', () => {
  const file = 'function a() {\n  if (x) {\n    one();\n  }\n}\n\nfunction b() {\n  two();\n}\n';
  assert.equal(change(file, 'function a() {\n  if (x) {\n    three();\n  }\n}'), file.replace('one', 'three'));
});

test('a function finds its place when its last line changed, or its first', () => {
  assert.equal(change(FILE, 'def show(seconds, short=False):\n    return str(seconds)'), FILE.replace(/def show[\s\S]*$/, 'def show(seconds, short=False):\n    return str(seconds)\n'));
  // Two of them, and what stands above them stays.
  const both = `${NEW_PARSE}\n\n\ndef show(seconds):\n    return str(seconds)`;
  assert.equal(change(FILE, both), EXPECTED.replace(/def show[\s\S]*$/, 'def show(seconds):\n    return str(seconds)\n'));
  const file = 'class A {\n  x = 1;\n}\n\nexport function a(\n  b: number,\n): number {\n  return b;\n}\n\nexport const c = 1;\n';
  assert.equal(change(file, 'export function a(b: number): number {\n  return b + 1;\n}'), file.replace(/export function a[\s\S]*?\n}/, 'export function a(b: number): number {\n  return b + 1;\n}'));
});

test('lost indentation comes back', () => {
  const file = 'class A:\n    def one(self):\n        return 1\n';
  assert.equal(change(file, 'def one(self):\n    return 2', { start: 1, end: 2 }), 'class A:\n    def one(self):\n        return 2\n');
});

test('code for another file has no place', () => {
  assert.equal(place(FILE, 'import pytest\nfrom durations import parse\n\ndef test_parse():\n    assert parse("90s") == 90'), null);
});

test('counts changed lines', () => {
  assert.deepEqual(countChanges(FILE, EXPECTED), { added: 2, removed: 0 });
});

test('finds the old lines after other lines changed', () => {
  const lines = PARSE;
  assert.deepEqual(findAgain(FILE, FILE, lines), lines);
  assert.deepEqual(findAgain('# new\n' + FILE, FILE, lines), { start: 6, end: 9 });
  assert.equal(findAgain(FILE.replace('int(number)', 'float(number)'), FILE, lines), null);
  assert.equal(findAgain(FILE + FILE, FILE, lines), null);
});

test('two classes have a function with this name', () => {
  const pop = (list: string, how: string) => ['    def pop(self):', `        ${list}.check()`, `        return ${list}.${how}()`];
  const file = ['class A:', ...pop('self.a', 'get'), '', 'class B:', ...pop('self.b', 'get')].join('\n');
  const fixed = pop('self.b', 'pop').join('\n');
  assert.equal(withChange(file, place(file, fixed)!), file.replace('self.b.get()', 'self.b.pop()'));
  // As much like the one as like the other: we don't guess.
  assert.equal(place(file, '    def pop(self):\n        return None'), null);
});
