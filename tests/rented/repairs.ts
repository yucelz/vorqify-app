/**
 * The small agent without VS Code: repairs the projects in broken/, and every change is accepted.
 *
 *     VQ_KEY=... node repairs.ts http://127.0.0.1:8080 FOLDER [HOW_MANY_AT_ONCE]
 *
 * FOLDER has copies of the projects, because their files change. The steps are those of
 * extension/src/fix.ts. Prints one line of JSON for each try, and one for each project.
 * It runs code that the model wrote, so use it only on a machine without private files.
 */
import { readdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { withChange } from '../../extension/src/change.ts';
import { answer, findModel, type Connection } from '../../extension/src/model.ts';
import { findSuspects, prepareRepair, readRepair } from '../../extension/src/repair.ts';
import { findTests, runTests } from '../../extension/src/runner.ts';

// The same numbers as in fix.ts, which needs VS Code.
const MOST_TRIES = 5;
const MOST_MISSES = 2;

const signal = new AbortController().signal;
const seconds = (since: number) => Math.round((performance.now() - since) / 100) / 10;
const print = (line: object) => console.log(JSON.stringify(line));

async function repair(connection: Connection, project: string, root: string) {
  const begun = performance.now();
  const tests = findTests(root);
  const said: string[] = [];
  let run = await runTests(tests, signal, () => {});
  let tries = 0;
  let missed = 0;
  const before = run.failed;
  const end = (why: string) => print({ project, passed: run.passed, tries, tests_failed: [before, run.passed ? 0 : run.failed], seconds: seconds(begun), why });
  while (!run.passed) {
    if (run.problem) return end(run.problem);
    if (tries === MOST_TRIES) return end('no more tries');
    if (missed === MOST_MISSES) return end('no new repair');
    const suspects = findSuspects(run.output, tests.folder, root);
    const model = await findModel(connection, signal);
    const question = prepareRepair(suspects, run.output, tests.folder, missed ? [] : said, model.context);
    if (!question) return end('nothing to ask');
    tries++;
    let text = '';
    let thoughts = 0;
    let first: number | null = null;
    const asked = performance.now();
    const complete = await answer(connection, { ...question, temperature: missed ? 1 : 0 }, signal, (piece) => {
      first ??= seconds(asked);
      text += piece;
    }, () => thoughts++);
    const found = readRepair(text, question.sources);
    const after = found && withChange(found.file.text, found.placed);
    const useful = found !== null && after !== found.file.text;
    const about = { project, try: tries, thoughts, first_word_s: first, seconds: seconds(asked), letters: text.length, complete };
    if (!useful) {
      missed++;
      print({ ...about, changed: null });
      continue;
    }
    missed = 0;
    writeFileSync(found.file.path, after!);
    said.push(found.said || 'A change without an explanation.');
    run = await runTests(tests, signal, () => {});
    print({ ...about, changed: found.file.name, tests_failed: run.passed ? 0 : run.failed });
  }
  end('');
}

const [server, folder, atOnce = '1'] = process.argv.slice(2);
const key = process.env['VQ_KEY'];
if (!server || !folder || !key) throw new Error('See the top of this file');
delete process.env['VQ_KEY']; // the model's code need not see it
const waiting = readdirSync(folder).sort();
await Promise.all(Array.from({ length: Number(atOnce) }, async () => {
  for (let project; (project = waiting.shift()); ) {
    await repair({ server, key }, project, resolve(join(folder, project))).catch((error: Error) => print({ project, passed: false, why: String(error.message) }));
  }
}));
