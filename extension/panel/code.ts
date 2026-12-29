/** What happens with the member's code. The words are agreed with yucelz, so ask before you change them,
 * and change them in docs/vorqify-design.md in vorqify-server too. A different promise also needs a new permission. */
import type { FromPanel } from '../src/protocol.ts';

const PROMISES = [
  'We never sell your code or publish it.',
  'To answer you, your question and the code you send with it go to an outside company, OpenRouter, and the company that runs the model for it. They don’t learn who you are from us. Please don’t send passwords or secret code.',
];
const CHOICE = 'You can allow us to use your questions to improve the next model. It’s off until you turn it on, and you can turn it off at any time.';
const RISK = 'A model can sometimes repeat small pieces of what it learned. So allow it only for code that may become public.';

export function yourCode(allowed: boolean, send: (message: FromPanel) => void): HTMLElement {
  const box = document.createElement('div');
  box.className = 'box';
  const add = (tag: string, text: string, style = '', to: HTMLElement = box) => {
    const element = document.createElement(tag);
    [element.className, element.textContent] = [style, text];
    to.append(element);
    return element;
  };
  add('h3', 'What happens with your code?');
  for (const text of PROMISES) add('p', text);
  add('p', CHOICE);

  const choice = document.createElement('input');
  [choice.type, choice.checked] = ['checkbox', allowed];
  choice.setAttribute('role', 'switch');
  choice.addEventListener('change', () => {
    const allow = choice.checked;
    choice.checked = allowed; // it changes only when the server has saved it
    send({ type: 'improveModel', allow });
  });
  const label = add('label', '', 'choice');
  label.append(choice);
  const words = add('span', '', '', label);
  add('span', 'Improve the model with my questions and code', '', words);
  words.append(document.createElement('br'));
  add('span', RISK, 'dim small', words);
  return box;
}
