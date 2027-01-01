import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { withChange } from '../src/change.ts';
import { findSuspects, prepareRepair, readRepair, shortOutput } from '../src/repair.ts';
import { countFailed, countNotStarted, findMissing, findTests, runTests } from '../src/runner.ts';

function project(files: Record<string, string>): string {
  const root = mkdtempSync(join(tmpdir(), 'vorqify-'));
  for (const [name, text] of Object.entries(files)) {
    mkdirSync(dirname(join(root, name)), { recursive: true });
    writeFileSync(join(root, name), text);
  }
  return root;
}
const never = new AbortController().signal;

test('finds the command that runs the tests', () => {
  const script = '{"scripts":{"test":"vitest"}}';
  const command = (files: Record<string, string>, from = '') => {
    const root = project(files);
    return findTests(root, join(root, from)).command;
  };
  assert.equal(command({ 'package.json': script }), 'npm test');
  assert.equal(command({ 'pnpm-lock.yaml': '', 'packages/a/package.json': script, 'packages/a/src/a.ts': '' }, 'packages/a/src'), 'pnpm test');
  assert.equal(command({ 'package.json': '{"scripts":{"test":"echo \\"Error: no test specified\\" && exit 1"}}' }), '');
  assert.match(command({ 'tests/test_a.py': 'def test_a(): pass' }), /-m pytest/);
  assert.match(command({ 'test_a.py': 'import unittest' }), /-m unittest$/);
  assert.equal(command({ 'readme.md': '' }), '');
});

test('starts Python tests in the main folder, and names packages that are missing', () => {
  const root = project({ 'pyproject.toml': '', 'app/cart.py': '', 'tests/unit/test_a.py': 'import pytest', 'tests/test_b.py': 'import pytest', '.venv/bin/python': '' });
  for (const from of ['tests', 'tests/unit', 'app', '']) assert.deepEqual(findTests(root, join(root, from)), { folder: root, command: '.venv/bin/python -m pytest --tb=short' });
  const plain = project({ 'cart.py': '', 'tests/test_b.py': 'import unittest' });
  assert.deepEqual(findTests(plain, join(plain, 'tests')), { folder: plain, command: 'python3 -m unittest discover -s tests' });

  const output = "E   ModuleNotFoundError: No module named 'yaml.nodes'\nE   ModuleNotFoundError: No module named 'app.cartt'\n!!!! Interrupted: 2 errors during collection !!!!";
  assert.equal(countNotStarted(output), 2);
  assert.deepEqual(findMissing(output, { folder: join(root, 'tests'), command: '../.venv/bin/python -m pytest' }, root), { names: ['PyYAML'], install: '.venv/bin/python -m pip install PyYAML' });
  assert.equal(findMissing("ModuleNotFoundError: No module named 'app.cartt'\nCannot find module './cart'\nCannot find module '@/cart'", { folder: root, command: '' }, root), null);
  assert.equal(findMissing("Cannot find package 'zod' imported from /p/a.ts", { folder: root, command: 'pnpm test' }, root)!.install, 'pnpm add zod');
});

test('counts failed tests', () => {
  assert.equal(countFailed('======= 2 failed, 1 passed, 1 error in 0.03s ======='), 3);
  assert.equal(countFailed('FAILED (failures=1, errors=2)'), 3);
  assert.equal(countFailed(' Test Files  1 failed (1)\n      Tests  2 failed (2)'), 2);
  assert.equal(countFailed('# pass 3\n# fail 4'), 4);
});

test('Stop ends the tests and everything they started', async () => {
  const stop = new AbortController();
  const run = runTests({ folder: tmpdir(), command: 'sleep 20 & sleep 20' }, stop.signal, () => {});
  setTimeout(() => stop.abort(), 200);
  await assert.rejects(run);
  const missing = await runTests({ folder: tmpdir(), command: 'no-such-program' }, never, () => {});
  assert.match(missing.problem, /not found/);
});

test('sends only what belongs to the failure, and nothing private', () => {
  const outside = project({ 'other.py': 'x = 1' });
  const root = project({
    'app/__init__.py': 'from .cart import total',
    'app/cart.py': 'def total(): return 1',
    'app/keys.py': 'API_KEY = "abcd1234efgh"',
    'app/unused.py': '',
    'tests/test_cart.py': 'from app import total\nfrom app.keys import API_KEY\nimport linked\ndef test(): assert total() == 2',
  });
  symlinkSync(join(outside, 'other.py'), join(root, 'linked.py'));
  const output = `File "${root}/tests/test_cart.py", line 4, in test\npassword = "hunter2222"\nFAILED`;
  const found = findSuspects(output, root, root);
  assert.deepEqual(found.sources.map(({ name }) => name), ['app/cart.py', 'app/__init__.py']);
  assert.deepEqual(found.tests.map(({ name }) => name), ['tests/test_cart.py']);
  assert.deepEqual(found.secret, ['app/keys.py']);
  const text = JSON.stringify(prepareRepair(found, output, root, [], 8192)!.messages);
  assert.doesNotMatch(text, /hunter2222|abcd1234efgh/);
  assert.ok(!text.includes(root));
  assert.ok(shortOutput('x\n'.repeat(9000) + 'FAILED here\n' + 'y\n'.repeat(9000), root, 1000).includes('FAILED here'));
});

test('tests that use no code of the project leave nothing to repair', () => {
  const root = project({ 'cart.py': 'def total(): return 1\n', 'test_failures.py': 'import math\n\ndef test_math():\n    assert math.sqrt(16) == 5\n' });
  const found = findSuspects('test_failures.py:4: AssertionError\nFAILED test_failures.py::test_math - assert 4.0 == 5', root, root, join(root, 'test_failures.py'));
  assert.deepEqual([found.sources.length, found.secret.length, found.tests.map(({ name }) => name)], [0, 0, ['test_failures.py']]);
});

test('a repair changes the named file, and never a test', () => {
  const file = (name: string, text: string) => ({ path: `/p/${name}`, name, text });
  const sources = [file('a.py', 'def a():\n    return 1\n'), file('b.py', 'def b():\n    return 1\n')];
  const repair = readRepair('It returned 1.\n\nFile: b.py\n```python\ndef b():\n    return 2\n```', sources)!;
  assert.equal(repair.file.name, 'b.py');
  assert.equal(repair.said, 'It returned 1.');
  const method = [file('c.py', 'class C:\n    def one(self):\n        return 1\n')];
  assert.equal(readRepair('```python\ndef one(self):\n    return 2\n```', method)!.placed.text, '    def one(self):\n        return 2');
  assert.equal(readRepair('File: test_b.py\n```python\nassert True\n```', sources), null);
});

test('one answer can correct several mistakes of a file', () => {
  const text = 'from decimal import Decimal\n\nCENTS = Decimal(100),\n\n\ndef price(cents);\n    return cents / CENTS\n\n\ndef free():\n    return 0\n\n\ndef total(cents) ->> Decimal:\n    return price(sum(cents))\n';
  const right = text.replace('(100),', '(100)').replace('cents);', 'cents):').replace('->>', '->');
  const blocks = ['CENTS = Decimal(100)', 'def price(cents):\n    return cents / CENTS', 'def total(cents) -> Decimal:\n    return price(sum(cents))'];
  const sources = [{ path: '/p/shop.py', name: 'shop.py', text }, { path: '/p/b.py', name: 'b.py', text: 'def free():\n    return 1\n' }];
  const answer = (codes: string[]) => `Three mistakes.\n\nFile: shop.py\n${codes.map((code) => `\`\`\`python\n${code}\n\`\`\``).join('\n\n')}`;
  for (const codes of [blocks, [blocks.join('\n\n')], [...blocks].reverse(), ['pip install shop', ...blocks]]) {
    const repair = readRepair(`${answer(codes)}\n\nFile: b.py\n\`\`\`python\ndef free():\n    return 2\n\`\`\``, sources)!;
    assert.equal(repair.file.name, 'shop.py');
    assert.equal(withChange(text, repair.placed), right);
    assert.equal(repair.said, 'Three mistakes.');
  }
  assert.equal(withChange(text, readRepair(answer(blocks.slice(0, 1)), sources)!.placed), text.replace('(100),', '(100)'));
});
