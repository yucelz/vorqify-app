/** Turns a question and a file into messages for the model. */
import type { Lines } from './change.ts';

export interface Message {
  role: 'system' | 'user' | 'assistant';
  content: string;
}

export interface Attached {
  name: string;
  language: string;
  text: string;
  selection?: Lines;
}

export interface Turn {
  question: string;
  answer: string;
}

export interface Prepared {
  messages: Message[];
  maxTokens: number;
  /** 0: always the likeliest words. */
  temperature?: number;
}

/** Code has about 3 letters for each token. A low guess is safe: the model refuses what doesn't fit. */
const LETTERS_PER_TOKEN = 3;
const LONGEST_ANSWER = 4000;
const SHORTEST_ANSWER = 400;
const TURNS = 2;
const LETTERS_PER_TURN = 1500;

/** A changed file is about as long as the old one. This one would not fit into an answer. */
const tooLongToRepeat = ({ text, selection }: Attached) => !selection && (text.length / LETTERS_PER_TOKEN) * 1.2 + 200 > LONGEST_ANSWER;

/** A guess. */
export const countTokens = (messages: Message[]) =>
  Math.ceil(messages.reduce((sum, { content }) => sum + content.length + 20, 0) / LETTERS_PER_TOKEN);

function rules(file: Attached | undefined): string {
  const wanted = !file
    ? 'If the user asks for code, say in one or two sentences what it does, then give it in one code block.'
    : `If the user asks to change the code, first say in one or two sentences what you changed. Then give ${
        file.selection ? 'only the selected code' : tooLongToRepeat(file) ? 'only the one function that you changed, complete,' : 'the complete file'
      } with the change in one code block, with nothing left out.
If the user asks for something that belongs in a new file, such as tests, give only the new file in one code block.`;
  return `You are vorqify, a coding assistant inside VS Code.
If the user asks a question, answer in a few short sentences, without repeating the code.
${wanted}`;
}

export const fence = (language: string, code: string) => `\`\`\`${language}\n${code}\n\`\`\``;

function ask(question: string, file: Attached | undefined, onlySelection: boolean): string {
  if (!file) return question;
  const selected = file.selection && file.text.split('\n').slice(file.selection.start, file.selection.end + 1).join('\n');
  const parts = [];
  if (!onlySelection) parts.push(`File ${file.name}:\n${fence(file.language, file.text)}`);
  if (selected !== undefined) parts.push(`Selected code${onlySelection ? ` from ${file.name}` : ''}:\n${fence(file.language, selected)}`);
  return [...parts, question].join('\n\n');
}

/**
 * Null: it is too long for this model, even with only the selected lines.
 * `context` is how many tokens the question and the answer may have together.
 */
export function prepare(question: string, file: Attached | undefined, onlySelection: boolean, turns: Turn[], context: number): Prepared | null {
  const earlier = turns.slice(-TURNS).flatMap((turn): Message[] => [
    { role: 'user', content: turn.question.slice(0, LETTERS_PER_TURN) },
    { role: 'assistant', content: turn.answer.slice(0, LETTERS_PER_TURN) },
  ]);
  // First with everything, then without the earlier questions, then with only the selected lines.
  for (const [before, less] of [[earlier, onlySelection], [[], onlySelection], [[], true]] as const) {
    if (less && file && !file.selection) continue;
    const messages: Message[] = [{ role: 'system', content: rules(file) }, ...before, { role: 'user', content: ask(question, file, less) }];
    // A changed file is about as long as the old one.
    const code = !file ? 0 : less || file.selection ? selectedLength(file) : file.text.length;
    const answer = Math.min(LONGEST_ANSWER, Math.max(SHORTEST_ANSWER, Math.ceil((code / LETTERS_PER_TOKEN) * 1.2) + 200));
    const left = context - countTokens(messages);
    if (left >= answer) return { messages, maxTokens: Math.min(left, LONGEST_ANSWER) };
  }
  return null;
}

const selectedLength = ({ text, selection }: Attached) =>
  selection ? text.split('\n').slice(selection.start, selection.end + 1).join('\n').length : text.length;
