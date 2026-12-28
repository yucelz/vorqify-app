/** Draws the panel. The extension sends the whole state after every change, and gets back what the member does. */
import type { FromPanel, PanelState, SharingMode, ShownMessage, ShownSharing, ToPanel } from '../src/protocol.ts';
import { markdown } from './markdown.ts';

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

// The parts that stay, so that typing is never interrupted by a redraw.
const tabs = el('div', { role: 'tablist', class: 'tabs' });
const notice = el('p', { class: 'bad', role: 'alert' });
const body = el('main');
const chip = el('div', { class: 'chip' });
const question = document.createElement('textarea');
question.rows = 3;
question.placeholder = 'Ask vorqify to write or change code';
question.setAttribute('aria-label', 'Your question');
const action = el('div', { class: 'row' });
const composer = el('div', { class: 'ask' }, chip, question, action);
const limit = el('p', { class: 'limit dim small', role: 'status' });
document.body.append(tabs, body, notice, limit, composer);

let state: PanelState | undefined;

function ask(text = question.value) {
  if (!text.trim() || state?.busy) return;
  send({ type: 'ask', text });
  question.value = '';
}
question.addEventListener('keydown', (event) => {
  if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return;
  event.preventDefault();
  ask();
});

function start(): Child[] {
  return [
    el('h2', {}, 'Big coding models, run by people like you'),
    p('Share your GPU, use vorqify free. Credits you earn never expire.'),
    button('Register', { type: 'website', page: 'register' }, 'primary huge'),
    button('Log in', { type: 'website', page: 'login' }, 'wide'),
    p('Both open the vorqify website in your browser.', 'dim'),
    p('This is a test version. Credits don’t work yet.', 'dim'),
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
    p(`Your ${card} can run a part of a big model for other members. Later, its work will earn you credits that never expire, and move you forward in the queue. This test version only counts trial credits.`),
    p('Sharing uses only your GPU. vorqify doesn’t open your personal files.', 'note'),
    button('Share my GPU', { type: 'share' }, 'primary huge'),
    message && p(message, 'bad'),
    p('By sharing, you agree to share only a computer you are allowed to use, and not to read or change other members’ questions. Sharing uses electricity and internet, and first downloads one part of the model. It continues after you close VS Code. You can stop it here at any time.', 'dim small'),
  ];
}

const STATES: Record<Exclude<ShownSharing['state'], 'off'>, [title: string, text: string]> = {
  starting: ['Starting', ''],
  checking: ['Checking this computer', ''],
  testing: ['Testing the speed', 'This takes about a minute.'],
  waiting: ['Waiting', ''],
  downloading: ['Downloading', 'You can close VS Code, and it continues.'],
  loading: ['Loading', 'Putting the model part into the memory of your card.'],
  ready: ['Ready', 'Waiting for a question from a member.'],
  paused: ['Paused', ''],
  problem: ['Problem', 'vorqify tries again by itself.'],
  stopping: ['Stopping', 'Freeing the memory of your card.'],
};

/** "Paused" is only for what the member did. Everything else ends by itself. */
const PAUSES: Record<NonNullable<ShownSharing['pause']>, [title: string, text: string]> = {
  asked: ['Paused by you', 'Your card is free. Sharing starts again when you press Resume.'],
  card_in_use: ['On, waiting for your card', 'Another program is using the card. Sharing starts by itself when the card has been free for 5 minutes.'],
  hot: ['On, waiting for your card', 'The graphics card is too hot. Sharing starts by itself when it has cooled down.'],
  battery: ['On, waiting for power', 'The laptop is on battery. Sharing starts by itself when it is plugged in.'],
  in_use: ['On, waiting until you are away', 'Sharing starts by itself when you have not used the computer for 5 minutes. Until then, your card is free. To share right now, choose Always.'],
  unknown: ['On, but not sharing', 'This desktop doesn’t tell vorqify whether you are using the computer. To share, choose Always.'],
};

/** One part alone can't answer. */
const isAlone = ({ state, model, connected }: ShownSharing) => state === 'ready' && !connected && !!model && model.parts > 1;

const ALONE: [title: string, text: string] = ['Ready, waiting for other computers', 'Your card has its part of the model, but no other computer of the group is connected. Questions come when the other parts are online.'];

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
    if (possible) return intro(shown);
    return [p('This computer can’t share yet. Sharing needs Linux and an NVIDIA card with its driver. You can still ask for code.')];
  }
  const paused = state === 'paused' && pause ? PAUSES[pause] : null;
  const [title, text] = questions ? ['Working', 'Helping to answer a question.'] : paused ?? (isAlone(shown) ? ALONE : STATES[state]);
  const canChange = state !== 'stopping' && state !== 'starting';
  const facts = [
    model && `Part ${model.part} of ${model.parts} of ${model.name}`,
    state === 'ready' && !isAlone(shown) && `Connected to ${connected} other ${connected === 1 ? 'computer' : 'computers'}`,
    locked && 'Your files are locked: the sharing program can’t open them.',
  ];
  const bar = document.createElement('progress');
  if (download) [bar.max, bar.value] = [Math.max(download.total_mb, 1), download.done_mb];
  bar.setAttribute('aria-label', 'Download');
  return [
    card && p(card, 'dim'),
    el('div', { class: 'box' },
      el('h3', { role: 'status', class: `light ${light(shown)}` }, title),
      message && !paused && p(message, state === 'problem' ? 'bad' : ''),
      text && p(text),
      download && bar,
      download && p(`${download.done_mb} of ${download.total_mb} MB`, 'dim small'),
      ...facts.map((fact) => fact && p(fact, 'dim')),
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
    el('h3', {}, `${work.trial ? 'Trial credits' : 'Credits'}: ${amount(work.pay ? work.left : work.credits)}${work.pay ? ' left' : ''}`),
    p(`Your computers worked on ${answers(work.answers)} for other members.`),
    !!work.own_answers && p(`They also worked on ${answers(work.own_answers)} for yourself. Your own questions earn nothing.`, 'dim'),
    work.waiting > 0 && p(`${amount(work.waiting)} more wait for a check. Now and then, another member’s computer repeats a small piece of an answer. Credits count once both have often said the same.`, 'dim'),
    work.refused > 0 && p(`${amount(work.refused)} do not count, because the answers were often different from those of other computers.`, 'dim'),
    work.pay && p('After your free questions of the day, credits pay for more. One credit is about 1,000 tokens, read or written.', 'dim'),
    work.goes_first && p('When it is busy, your questions go first.'),
    work.trial && p(`This is a trial. ${work.pay ? 'The' : 'These credits pay for nothing yet, and the'} rules can still change.`, 'dim small'));
}

const offer = ({ sharing }: PanelState): Child[] => [
  el('h2', {}, 'Share your GPU and get more from vorqify'),
  ...intro(sharing),
  button('Not now', { type: 'offered' }, 'wide'),
];

const warning = (): Child[] => [
  p('Your code will be processed on other members’ computers, so don’t send secrets.'),
  p('In this test version, a small model on your own computer answers.', 'dim'),
  button('Start coding', { type: 'agreed' }, 'primary wide'),
];

function samples({ file }: PanelState): Child {
  if (!file?.sent) return p('Open a file to ask about it.', 'dim');
  const questions = ['Explain this file', 'Find mistakes in this file', 'Write tests for this file'];
  return el('div', { class: 'stack' }, p('Try one of these:', 'dim'), el('div', { class: 'wrap' }, ...questions.map((text) => button(text, () => ask(text)))));
}

function message({ id, question, sent, answer, state, note, model, change, newCode }: ShownMessage): HTMLElement {
  const status = state === 'waiting' && p(sent ? `Reading ${sent}…` : 'Reading your question…', 'dim');
  return el('article', {},
    el('div', { class: 'me' }, question),
    status,
    answer ? markdown(answer) : null,
    change && el('div', { class: 'box' },
      el('div', { class: 'row' }, change.state === 'open' ? button(change.file, { type: 'review', id }, 'link') : change.file,
        el('span', {}, el('span', { class: 'ok' }, `+${change.added}`), ' ', el('span', { class: 'bad' }, `−${change.removed}`))),
      change.state === 'open' && el('div', { class: 'wrap' }, button('Accept', { type: 'accept', id }, 'primary'), button('Reject', { type: 'reject', id })),
      change.state === 'accepted' && p('Accepted. The file is not saved yet.', 'ok'),
      change.state === 'rejected' && p('Rejected. Nothing was changed.', 'dim')),
    newCode && el('div', {}, button('Open as a new file', { type: 'newFile', id })),
    note && p(note, state === 'failed' ? 'bad' : 'dim'),
    state === 'done' && p(`${model} on this computer`, 'dim small'));
}

function main(state: PanelState): Child[] {
  if (state.tab === 'share') return [el('h2', {}, 'Share my GPU'), ...sharing(state.sharing), earned(state)];
  if (state.messages.length) return state.messages.map(message);
  return [
    el('h2', {}, 'Write code as you always do'),
    p('Your code stays in the editor. Ask below when you want help. vorqify shows its changes in the editor, and you accept or reject them.'),
    p('To change only one part, select it first. That works best with this small test model.'),
    samples(state),
  ];
}

function drawComposer({ file, busy, messages, left, earned: work }: PanelState) {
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
  const model = messages.at(-1)?.model || 'Small test model';
  action.replaceChildren(el('span', { class: 'dim small' }, `${model}, on this computer`), busy ? button('Stop', { type: 'stop' }) : button('Ask', () => ask(), 'primary'));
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

  const relevant = ({ view, tab, loggingIn, messages, file, sharing }: PanelState) =>
    JSON.stringify([view, tab, loggingIn, messages, messages.length ? 0 : file?.sent, view === 'offer' || tab === 'share' ? sharing : 0]);
  if (last && relevant(last) === relevant(next)) return;
  const views = { start, browser: () => browser(next.loggingIn), terms, offer: () => offer(next), warning, main: () => main(next) };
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
  else if (!question.value) question.value = data.text;
});
send({ type: 'ready' });
