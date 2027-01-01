/** Draws the panel. The extension sends the whole state after every change, and gets back what the member does. */
import type { FromPanel, PanelState, SharingMode, ShownChange, ShownFix, ShownMessage, ShownReport, ShownSharing, ToPanel } from '../src/protocol.ts';
import { yourCode } from './code.ts';
import { markdown } from './markdown.ts';
import { mention } from '../src/mention.ts';

declare function acquireVsCodeApi(): { postMessage(message: FromPanel): void };
const vscode = acquireVsCodeApi();
const send = (message: FromPanel) => vscode.postMessage(message);

type Child = Node | string | false | '' | undefined | null;
type Props = { class?: string; role?: string; title?: string; label?: string; onclick?: () => void };

function el(tag: string, props: Props = {}, ...children: Child[]): HTMLElement {
  const element = document.createElement(tag);
  if (props.class) element.className = props.class;
  if (props.role) element.setAttribute('role', props.role);
  if (props.label) element.setAttribute('aria-label', props.label);
  if (props.title) element.title = props.title;
  if (props.onclick) element.addEventListener('click', props.onclick);
  element.append(...children.filter((child): child is Node | string => !!child));
  return element;
}
const p = (text: Child, style = '') => el('p', { class: style }, text);
const button = (text: string, message: FromPanel | (() => void), style = '') =>
  el('button', { class: style, onclick: typeof message === 'function' ? message : () => send(message) }, text);

/** What the member has opened stays open when the panel is drawn again. */
const opened = new Set<string>();
/** Technical things that nobody needs to know. */
function more(key: string, ...facts: (string | false | null | undefined)[]): Child {
  const shown = facts.filter((fact): fact is string => !!fact);
  if (!shown.length) return null;
  const details = document.createElement('details');
  details.className = 'dim small';
  details.open = opened.has(key);
  details.addEventListener('toggle', () => (details.open ? opened.add(key) : opened.delete(key)));
  details.append(el('summary', {}, 'More details'), el('div', { class: 'stack' }, ...shown.map((fact) => p(fact))));
  return details;
}

// The parts that stay, so that typing is never interrupted by a redraw.
const tabs = el('div', { role: 'tablist', class: 'tabs' });
const notice = el('p', { class: 'bad', role: 'alert' });
const body = el('main');
const chip = el('div', { class: 'chip' });
const question = document.createElement('textarea');
question.rows = 3;
question.placeholder = 'Ask vorqify to write or change code. Type @ to add files';
question.setAttribute('aria-label', 'Your question');
const action = el('div', { class: 'row' });
const choices = el('div', { class: 'choices', role: 'listbox', label: 'Files and folders' });
choices.hidden = true;
const composer = el('div', { class: 'ask' }, choices, chip, question, action);
const limit = el('p', { class: 'limit dim small', role: 'status' });
document.body.append(tabs, body, notice, limit, composer);

let state: PanelState | undefined;

function ask(text = question.value) {
  if (!text.trim() || state?.busy) return;
  send({ type: 'ask', text });
  question.value = '';
  choose([]);
}

/** What is being typed after @, if the cursor is there. */
function typed(): { from: number; text: string } | null {
  if (question.selectionStart !== question.selectionEnd) return null;
  const found = /(?:^|[\s(,])@(?:"([^"\n]*)|([^\s"(),;]*))$/.exec(question.value.slice(0, question.selectionStart));
  const text = found?.[1] ?? found?.[2] ?? '';
  return found && { from: question.selectionStart - text.length - (found[1] === undefined ? 1 : 2), text };
}

let names: string[] = [];
let chosen = 0;
/** Shows the files to choose from. An empty list closes it. */
function choose(next: string[], at = 0) {
  [names, chosen] = [next, at];
  choices.hidden = !names.length;
  choices.replaceChildren(...names.map((name, i) => {
    const item = el('button', { role: 'option' }, name);
    item.setAttribute('aria-selected', String(i === chosen));
    item.tabIndex = -1;
    // Before the question loses the cursor.
    item.addEventListener('mousedown', (event) => {
      event.preventDefault();
      insert(name);
    });
    return item;
  }));
  choices.children[chosen]?.scrollIntoView({ block: 'nearest' });
}
function insert(name: string) {
  const word = typed();
  if (word) question.setRangeText(`${mention(name)} `, word.from, question.selectionStart, 'end');
  choose([]);
}
const look = () => {
  const word = typed();
  if (word) send({ type: 'files', typed: word.text });
  else choose([]);
};
question.addEventListener('input', look);
question.addEventListener('click', look);
question.addEventListener('blur', () => choose([]));

question.addEventListener('keydown', (event) => {
  if (names.length && !event.isComposing) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step) choose(names, (chosen + step + names.length) % names.length);
    else if (event.key === 'Escape') choose([]);
    else if ((event.key === 'Enter' && !event.shiftKey) || event.key === 'Tab') insert(names[chosen]!);
    if (step || ['Escape', 'Enter', 'Tab'].includes(event.key)) return event.preventDefault();
  }
  if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return;
  event.preventDefault();
  ask();
});

function start(): Child[] {
  return [
    el('h2', {}, 'A coding model that we build together'),
    p('Ask for code, and let vorqify repair yours until the tests pass.'),
    button('Register', { type: 'website', page: 'register' }, 'primary huge'),
    button('Log in', { type: 'website', page: 'login' }, 'wide'),
    p('Both open the vorqify website in your browser.', 'dim'),
    p('This is a beta version. Sharing your GPU is coming soon.', 'dim'),
  ];
}

function browser(loggingIn: boolean): Child[] {
  if (loggingIn) return [p('Logging in…')];
  const code = document.createElement('input');
  code.setAttribute('aria-label', 'Code from the website');
  code.placeholder = 'Paste the code here';
  const use = () => code.value.trim() && send({ type: 'code', code: code.value });
  code.addEventListener('keydown', (event) => event.key === 'Enter' && use());
  return [
    el('h2', {}, 'Continue in your browser'),
    p('The vorqify website is open. When you finish there, press “Open VS Code” on the page.'),
    el('div', { class: 'wrap' }, button('Open the page again', { type: 'website', page: 'login' }), button('Cancel', { type: 'cancelLogin' })),
    el('details', {}, el('summary', {}, 'I have a code'), el('div', { class: 'stack' }, p('The website shows it if it can’t open VS Code.', 'dim'), code, button('Log in with this code', use))),
  ];
}

const terms = (): Child[] => [
  el('h2', {}, 'Our texts have changed'),
  p('Read and accept the new user agreement and privacy notice on the website. Then come back here.'),
  button('Open the website', { type: 'terms' }, 'primary wide'),
  button('I accepted them', { type: 'termsDone' }, 'wide'),
];

/** Why to share, and the button. */
function intro({ card, message }: ShownSharing): Child[] {
  return [
    p('Your computer can help. It earns credits while you’re away.'),
    p('Sharing uses only your GPU. vorqify doesn’t open your personal files.', 'note'),
    button('Share my GPU', { type: 'share' }, 'primary huge'),
    message && p(message, 'bad'),
    p('By sharing, you agree:', 'dim small'),
    el('ul', { class: 'dim small' }, ...[
      'You share only a computer you are allowed to use.',
      'You don’t read or change other members’ questions.',
      'Sharing uses electricity and internet, and first downloads one part of the model.',
      'It continues after you close VS Code. You can stop it here at any time.',
    ].map((text) => el('li', {}, text))),
    more('intro', `Your ${card} runs a part of a big model for other members.`, 'This test version only counts trial credits.'),
  ];
}

/** What it does now, in a few words. The tray icon says the same, in crates/agent/src/tray.rs. */
const GETTING_READY = 'Getting ready';
const STATES: Record<Exclude<ShownSharing['state'], 'off'>, [title: string, text: string, details: string]> = {
  starting: [GETTING_READY, '', ''],
  checking: [GETTING_READY, '', 'Checking this computer.'],
  testing: [GETTING_READY, '', 'Testing the speed. This takes about a minute.'],
  waiting: ['Waiting for work', '', ''],
  downloading: [GETTING_READY, 'You can close VS Code, and it continues.', ''],
  loading: [GETTING_READY, '', 'Putting the model part into the memory of your card.'],
  ready: ['Ready', 'Waiting for a question from a member.', ''],
  paused: ['Paused', '', ''],
  problem: ['Problem', 'Something went wrong. We try again by ourselves.', ''],
  stopping: ['Stopping', '', 'Freeing the memory of your card.'],
};

/** "Paused" is only for what the member did. Everything else ends by itself. */
const PAUSES: Record<NonNullable<ShownSharing['pause']>, [title: string, text: string, details: string]> = {
  asked: ['Paused by you', '', 'Your card is free. Sharing starts again when you press Resume.'],
  card_in_use: ['Waiting until your card is free', '', 'Another program is using the card. Sharing starts by itself when the card has been free for 5 minutes.'],
  hot: ['Waiting until your card has cooled down', '', 'The graphics card is too hot. Sharing starts by itself when it has cooled down.'],
  battery: ['Waiting until your laptop is plugged in', '', 'The laptop is on battery. Sharing starts by itself when it is plugged in.'],
  in_use: ['Waiting until you’re away', '', 'Sharing starts by itself when you have not used the computer for 5 minutes. Until then, your card is free. To share right now, choose Always.'],
  unknown: ['Not sharing yet. Choose Always to share', '', 'This desktop doesn’t tell vorqify whether you are using the computer.'],
};

/** One part alone can't answer. */
const isAlone = ({ state, model, connected }: ShownSharing) => state === 'ready' && !connected && !!model && model.parts > 1;

const ALONE: [title: string, text: string, details: string] = ['Ready. Waiting for other members', '', 'Your card has its part of the model, but no other computer of the group is connected. Questions come when the other parts are online.'];

/** Said by the agent and by vorqify-server, with numbers. */
const isTooFull = ({ state, message }: ShownSharing) => (state === 'problem' || state === 'waiting') && message.includes('free memory');

/** The color of the dot. The title says the same in words. */
function light(shown: ShownSharing): string {
  const { state, pause } = shown;
  if (isAlone(shown)) return 'blue';
  if (state === 'ready') return 'green';
  if (state === 'problem') return 'red';
  return pause === 'asked' ? 'yellow' : 'blue';
}

function when({ mode }: ShownSharing): HTMLElement {
  const choices: [SharingMode, string, string][] = [
    ['idle', 'When I’m not using my computer', 'vorqify gets the full GPU, and stops when you come back.'],
    ['always', 'Always', 'It also works in the background while you use the computer. Games still come first.'],
  ];
  return el('fieldset', { class: 'box' }, el('legend', {}, 'When to share'),
    ...choices.map(([value, name, text]) => {
      const choice = document.createElement('input');
      [choice.type, choice.name, choice.checked] = ['radio', 'mode', mode === value];
      choice.addEventListener('change', () => send({ type: 'sharingMode', mode: value }));
      return el('label', { class: 'choice' }, choice, el('span', {}, name, el('br'), el('span', { class: 'dim small' }, text)));
    }));
}

function sharing(shown: ShownSharing): Child[] {
  const { card, possible, state, message, pause, model, download, questions, connected, locked } = shown;
  if (state === 'off') {
    if (shown.soon) return [el('div', { class: 'box' }, el('h3', { class: 'light blue' }, 'Coming soon'), p('Your graphics card will help build our own coding model, and you earn credits and badges.'), p('Until then, you can use vorqify without sharing.', 'dim'))];
    if (possible) return intro(shown);
    return [p('This computer can’t share yet. You can still ask for code.'), more('cannot', 'Sharing needs Linux and an NVIDIA card with its driver.')];
  }
  const paused = state === 'paused' && pause ? PAUSES[pause] : null;
  const [title, text, details] = questions ? ['Working', 'Helping to answer a question.', ''] : paused ?? (isAlone(shown) ? ALONE : STATES[state]);
  const canChange = state !== 'stopping' && state !== 'starting';
  const facts = [
    details,
    // It starts with a small letter when it comes from the sharing program.
    message && !paused && message[0]!.toUpperCase() + message.slice(1),
    card && `Your card: ${card}`,
    model && `Part ${model.part} of ${model.parts} of ${model.name}`,
    state === 'ready' && !isAlone(shown) && `Connected to ${connected} other ${connected === 1 ? 'computer' : 'computers'}`,
    download && `${download.done_mb} of ${download.total_mb} MB`,
  ];
  const bar = document.createElement('progress');
  if (download) [bar.max, bar.value] = [Math.max(download.total_mb, 1), download.done_mb];
  bar.setAttribute('aria-label', 'Download');
  return [
    el('div', { class: 'box' },
      el('h3', { role: 'status', class: `light ${light(shown)}` }, title),
      isTooFull(shown) ? p('Your card is too full at the moment. We try again by ourselves.') : text && p(text),
      download && el('div', { class: 'row' }, bar, `${Math.floor((bar.value / bar.max) * 100)}%`),
      locked && p('Your files are locked: the sharing program can’t open them.', 'dim'),
      more('sharing', ...facts),
      canChange && el('div', { class: 'wrap' },
        pause === 'asked' ? button('Resume', { type: 'pauseSharing', pause: false }, 'primary') : button('Pause', { type: 'pauseSharing', pause: true }),
        button('Stop sharing', { type: 'stopSharing' }))),
    canChange && when(shown),
  ];
}

const amount = (credits: number) => credits.toLocaleString(undefined, { maximumFractionDigits: 2 });

function earned({ earned: work, sharing: { state } }: PanelState): Child {
  if (!work || (state === 'off' && !work.answers && !work.own_answers)) return null;
  const answers = (count: number) => `${count.toLocaleString()} ${count === 1 ? 'answer' : 'answers'}`;
  return el('div', { class: 'box' },
    el('h3', {}, `Credits: ${amount(work.pay ? work.left : work.credits)}`),
    p(`Your computers worked on ${answers(work.answers)} for other members.`),
    work.waiting > 0 && p(`${amount(work.waiting)} more credits are being checked.`),
    work.refused > 0 && p(`${amount(work.refused)} do not count, because the answers were often different from those of other computers.`, 'dim'),
    work.pay && p('After your free questions of the day, credits pay for more.', 'dim'),
    work.goes_first && p('When it is busy, your questions go first.'),
    work.trial && p(`This is a trial. ${work.pay ? 'The' : 'These credits pay for nothing yet, and the'} rules can still change.`, 'dim small'),
    more('credits',
      'One credit is about 1,000 tokens, read or written.',
      !!work.own_answers && `Your computers also worked on ${answers(work.own_answers)} for yourself. Your own questions earn nothing.`,
      'Now and then, another member’s computer repeats a small piece of an answer. Credits count once both have often said the same.'));
}

const offer = ({ sharing }: PanelState): Child[] => [
  el('h2', {}, 'Share your GPU and get more from vorqify'),
  ...intro(sharing),
  button('Not now', { type: 'offered' }, 'wide'),
];

const warning = (): Child[] => [
  p('Your question and code go to an outside company.'),
  button('Start coding', { type: 'agreed' }, 'primary wide'),
];

const fixButton = (style = '') => button('Fix my code until the tests pass', { type: 'fix' }, style);

function samples({ file }: PanelState): Child {
  if (!file?.sent) return el('div', { class: 'stack' }, fixButton(), p('Or open a file to ask about it.', 'dim'));
  const questions = ['Explain this file', 'Find mistakes in this file', 'Write tests for this file'];
  return el('div', { class: 'stack' }, p('Try one of these:', 'dim'), el('div', { class: 'wrap' }, ...questions.map((text) => button(text, () => ask(text))), fixButton()));
}

function changeBox({ id, file, added, removed, state }: ShownChange & { id: number }, accept: string, accepted: string): HTMLElement {
  return el('div', { class: 'box' },
    el('div', { class: 'row' }, state === 'open' ? button(file, { type: 'review', id }, 'link') : file,
      el('span', {}, el('span', { class: 'ok' }, `+${added}`), ' ', el('span', { class: 'bad' }, `−${removed}`))),
    state === 'open' && el('div', { class: 'wrap' }, button(accept, { type: 'accept', id }, 'primary'), button('Reject', { type: 'reject', id })),
    state === 'accepted' && p(accepted, 'ok'),
    state === 'rejected' && p('Not used.', 'dim'));
}

const MARKS = { doing: '', good: '✓', bad: '✗', plain: '•' };

/** The small agent: first the command, then each step. */
function fixing(id: number, { stage, command, folder, problem, install, unsaved, most, steps, note, undo, others, wrongFolder }: ShownFix): HTMLElement {
  const openFolder = button('Open another folder', { type: 'openFolder' });
  if (stage === 'ask') {
    const input = document.createElement('input');
    [input.value, input.placeholder] = [command, 'Your test command'];
    input.setAttribute('aria-label', 'Command that runs the tests');
    const run = () => send({ type: 'runTests', id, command: input.value });
    input.addEventListener('keydown', (event) => event.key === 'Enter' && !event.isComposing && run());
    return el('div', { class: 'box' },
      ...(command ? [p(`vorqify runs this on your computer, in the folder ${folder}:`)] : [
        el('h3', {}, others.length ? 'Which project?' : 'No tests found'),
        p(others.length ? `Several folders in ${folder} have tests: ${others.slice(0, 5).join(', ')}${others.length > 5 ? ' and more' : ''}. Open a file from the one you want, and start again.` : `vorqify found no tests in the folder ${folder}. Is this your project?`),
        p('If you know the command that runs your tests, type it here:'),
      ]),
      input,
      problem && p(problem, 'bad'),
      install && p('Nothing was changed, and no question was used. Check the name, run this in the terminal of VS Code, and then run the tests again:'),
      install && el('pre', {}, install),
      p(`If tests fail, vorqify suggests a repair and asks before it changes anything. Each try is one question, and it stops after ${most}. Running tests is free.`, 'dim'),
      unsaved > 0 && p('Your unsaved files are saved first.', 'dim'),
      el('div', { class: 'wrap' }, button(unsaved ? 'Save and run the tests' : 'Run the tests', run, command ? 'primary' : ''), wrongFolder && openFolder, button('Cancel', { type: 'cancelFix', id })));
  }
  const tests = steps.some(({ text }) => text.includes('tests') || text.includes('test '));
  return el('div', { class: 'steps' },
    ...steps.map(({ text, state, said, change }) => el('div', { class: `step ${state}` },
      el('p', {}, el('span', { class: 'mark', label: state }, MARKS[state]), text),
      said ? markdown(said) : null,
      change && changeBox(change, 'Accept and run the tests', 'Accepted and saved.'),
      change?.state === 'open' && p('The tests will run this code on your computer.', 'dim small'))),
    stage === 'passed' && steps.length > 1 && p('Done. All tests pass.', 'ok'),
    note && p(note),
    stage !== 'working' && el('div', { class: 'wrap' },
      tests && button('Show the test output', { type: 'output' }, 'link'),
      stage === 'ended' && wrongFolder && openFolder,
      undo && stage !== 'review' && button('Undo all changes', { type: 'undoFix', id }, 'link')));
}

function message({ id, question, sent, answer, state, note, model, changes, newCode, fix }: ShownMessage, test: boolean): HTMLElement {
  const status = state === 'thinking' ? p('Thinking…', 'dim') : state === 'waiting' && p(sent ? `Reading ${sent}…` : 'Reading your question…', 'dim');
  return el('article', {},
    el('div', { class: 'me' }, question),
    status,
    answer ? markdown(answer) : null,
    fix ? fixing(id, fix) : null,
    ...(changes ?? []).map((change) => changeBox(change, 'Accept', 'Accepted. The file is not saved yet.')),
    newCode && el('div', {}, button('Open as a new file', { type: 'newFile', id })),
    note && p(note, state === 'failed' ? 'bad' : 'dim'),
    (state === 'done' && !fix?.stage.match(/ask|working/)) && more(`answer ${id}`, sent && `Sent with your question: ${sent}.`, model && `Answered by ${model}${test ? ', on this computer' : ''}.`),
    (state === 'failed' || fix?.stage === 'ended') && button('Report a problem', { type: 'report' }, 'link'));
}

function main(state: PanelState): Child[] {
  if (state.tab === 'share') return [el('h2', {}, 'Share my GPU'), ...sharing(state.sharing), earned(state), state.improveModel !== null && yourCode(state.improveModel, send)];
  if (state.messages.length) return state.messages.map((shown) => message(shown, state.test));
  return [
    el('h2', {}, 'Write code as you always do'),
    p('Your code stays in the editor. Ask below when you want help. vorqify shows its changes in the editor, and you accept or reject them.'),
    p('Type @ to add other files or a folder to your question.'),
    p(`To change only one part, select it first.${state.test ? ' That works best with this small test model.' : ''}`),
    samples(state),
    button('Report a problem', { type: 'report' }, 'link'),
  ];
}

/** Everything that is sent can be read here first. */
function reporting({ details, stage }: ShownReport): Child[] {
  const back = button('Back', { type: 'closeReport' });
  if (stage === 'sent') return [el('h2', {}, 'Thank you'), p('Your report has arrived. We answer in My account on the website, and tell you by email.'), back];
  const text = document.createElement('textarea');
  [text.rows, text.maxLength, text.placeholder, text.value] = [5, 1200, 'What happened?', reportText];
  text.setAttribute('aria-label', 'What happened?');
  text.addEventListener('input', () => (reportText = text.value));
  const add = document.createElement('input');
  [add.type, add.checked] = ['checkbox', reportDetails];
  add.addEventListener('change', () => (reportDetails = add.checked));
  const sendIt = button(stage === 'sending' ? 'Sending…' : 'Send', () => send({ type: 'sendReport', text: text.value, details: add.checked }), 'primary') as HTMLButtonElement;
  sendIt.disabled = stage === 'sending';
  return [
    el('h2', {}, 'Report a problem'),
    text,
    el('label', { class: 'choice' }, add, el('span', {}, 'Also send these details:')),
    el('pre', { class: 'small' }, details),
    p('We get only this and your account. Your code, questions and file names are not in it, unless you write them above.', 'dim small'),
    el('div', { class: 'wrap' }, sendIt, back),
  ];
}
let reportText = '';
let reportDetails = true;

function drawComposer({ test, file, busy, messages, left, earned: work }: PanelState) {
  const again = left && new Date(left.resetsAt).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const count = !left ? '' : left.questions ? `Free today: ${left.questions} of ${left.limit} questions left`
    : work?.pay && work.left > 0 ? `Free limit used for today. Your credits pay now: ${amount(work.left)} left.`
    : `Free limit used for today. New questions from ${again}.`;
  if (limit.textContent !== count) limit.textContent = count;
  const name = file && [file.name, file.lines].filter(Boolean).join(', ');
  if (!file) chip.replaceChildren(el('span', { class: 'dim' }, 'No file is open'));
  else if (file.blocked) chip.replaceChildren(el('span', { class: 'dim' }, `${file.name} ${file.blocked}`));
  else if (file.sent) chip.replaceChildren(el('span', { class: 'file' }, name, el('button', { class: 'x', label: `Do not send ${file.name}`, title: 'Do not send this file', onclick: () => send({ type: 'sendFile', send: false }) }, '×')));
  else chip.replaceChildren(button(`Add ${file.name}`, { type: 'sendFile', send: true }));
  action.replaceChildren(el('span', { class: 'dim small' }, test ? 'Small test model, on this computer' : 'vorqify is an AI and can make mistakes'), ...(busy ? [button('Stop', { type: 'stop' })] : [messages.length > 0 && el('button', { title: 'Fix my code until the tests pass', onclick: () => send({ type: 'fix' }) }, 'Fix tests'), button('Ask', () => ask(), 'primary')].filter((child) => child !== false)));
}

function draw(next: PanelState) {
  const last = state;
  state = next;
  const asking = next.view === 'main' && next.tab === 'ask';
  const same = JSON.stringify([last?.view, last?.tab, last?.messages.length]) === JSON.stringify([next.view, next.tab, next.messages.length]);
  const atEnd = body.scrollHeight - body.scrollTop - body.clientHeight < 60;

  tabs.hidden = next.view !== 'main';
  if (last?.tab !== next.tab || last.view !== next.view) {
    tabs.replaceChildren(...(['ask', 'share'] as const).map((tab) => {
      const item = button(tab === 'ask' ? 'Ask' : 'Sharing', { type: 'tab', tab });
      item.setAttribute('role', 'tab');
      item.setAttribute('aria-selected', String(next.tab === tab));
      return item;
    }));
  }
  notice.textContent = next.notice;
  notice.hidden = !next.notice;
  composer.hidden = !asking;
  limit.hidden = !asking || !next.left;
  if (asking) drawComposer(next);

  const relevant = ({ view, tab, loggingIn, messages, file, sharing, improveModel, report }: PanelState) =>
    JSON.stringify([view, tab, loggingIn, messages, messages.length ? 0 : file?.sent, view === 'offer' || tab === 'share' ? sharing : 0, improveModel, report]);
  if (last && relevant(last) === relevant(next)) return;
  if (next.report?.stage === 'sent') reportText = '';
  const views = { report: () => reporting(next.report!), start, browser: () => browser(next.loggingIn), terms, offer: () => offer(next), warning, main: () => main(next) };
  const rows = views[next.view]().filter((child): child is Node | string => !!child);
  // Only the last answer grows, so the others stay as they are. That keeps the text that someone selects.
  if (same && asking && next.messages.length) {
    next.messages.forEach((shown, i) => {
      if (JSON.stringify(shown) !== JSON.stringify(last!.messages[i])) body.children[i]!.replaceWith(rows[i] as Node);
    });
  } else {
    body.replaceChildren(...rows);
  }
  if (asking && next.messages.length && (!same || atEnd)) body.scrollTop = body.scrollHeight;
}

addEventListener('message', ({ data }: MessageEvent<ToPanel>) => {
  if (data.type === 'state') draw(data.state);
  else if (data.type === 'files') {
    // An old list can arrive after the next letter.
    if (typed()?.text === data.typed && document.activeElement === question) choose(data.names);
  }
  else if (!question.value) question.value = data.text;
});
send({ type: 'ready' });
