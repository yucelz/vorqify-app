import assert from 'node:assert/strict';
import { test } from 'node:test';
import { withChange } from '../src/change.ts';
import { readFiles } from '../src/files.ts';
import { findNamed, fitting, mention, mentionsIn, suggest } from '../src/mention.ts';
import { prepare } from '../src/question.ts';

const names = ['src/prices.py', 'src/report.py', 'docs/report.py', 'my notes/a b.md', 'README.md'];

test('finds the files and folders after @', () => {
  assert.deepEqual(mentionsIn('Use @src/prices.py, and (@"my notes/a b.md"). Mail me@example.com @README.md.'), ['src/prices.py', 'my notes/a b.md', 'README.md']);
  assert.deepEqual(findNamed('@prices.py and @src/', names), { files: ['src/prices.py'], folders: new Map([['src/', ['src/prices.py', 'src/report.py']]]), problem: '' });
  assert.match(findNamed('@report.py', names).problem, /more than one/);
  assert.match(findNamed('@pricse.py', names).problem, /found no/);
  for (const secret of ['@.env', '@src/.env.local', '@server.pem']) assert.match(findNamed(secret, names).problem, /not sent/);
  assert.equal(findNamed('What does @property do? And @types/node?', names).problem, '');
  assert.deepEqual(suggest('rep', names, ['docs/report.py']), ['docs/report.py', 'src/report.py']);
  assert.deepEqual(suggest('sr', names)[0], 'src/');
  assert.equal(mention('my notes/a b.md'), '@"my notes/a b.md"');
  assert.deepEqual(fitting([{ name: 'a', letters: 5 }, { name: 'b', letters: 9 }, { name: 'c', letters: 4 }], 10), ['a', 'c']);
});

test('one answer changes several files', () => {
  const prices = { name: 'src/prices.py', language: 'python', text: 'import os\n\nRATE = 2\n\n\ndef price(a):\n    return a\n\n\nif __name__ == "__main__":\n    print(price(1))\n' };
  const report = { name: 'src/report.py', language: 'python', text: '"""Reports."""\n\n\ndef show():\n    return 1\n' };
  const answer = 'I added an export.\n\nFile: src/prices.py\n```python\nRATE = 3\n\ndef double(a):\n    return a * 2\n```\n\n**File:** `report.py`\n```python\nimport csv\n\ndef show():\n    return 2\n```\n\nFile: src/new.py\n```python\nx = 1\n```';
  const { changes, newFile } = readFiles(answer, [prices, report], false);
  assert.deepEqual(changes.map(({ after }) => after), [
    'import os\n\nRATE = 3\n\n\ndef price(a):\n    return a\n\n\ndef double(a):\n    return a * 2\n\n\nif __name__ == "__main__":\n    print(price(1))\n',
    '"""Reports."""\n\nimport csv\n\n\ndef show():\n    return 2\n',
  ]);
  for (const { file, placed, after } of changes) assert.equal(withChange(file.text, placed), after);
  assert.equal(newFile!.code, 'x = 1');
  // Whole files: what is gone in the answer goes.
  const whole = readFiles(`Done.\n\nFile: src/prices.py\n\`\`\`python\n${prices.text.replace('RATE = 2\n\n\n', '')}\`\`\``, [prices, report], true);
  assert.equal(whole.changes[0]!.after, prices.text.replace('RATE = 2\n\n\n', ''));
  assert.equal(whole.words, 'Done.');
  const asked = prepare('Add an export', prices, false, [], 32_000, [report])!.messages;
  assert.match(asked[0]!.content, /each file that you changed, complete/);
  assert.match(asked[1]!.content, /File src\/report.py:[\s\S]*File src\/prices.py:/);
});
