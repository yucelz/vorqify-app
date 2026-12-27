/**
 * Shows the little Markdown that models use in answers: paragraphs, headings, lists, bold text and code.
 * It only makes text and a few plain elements, so an answer can't bring its own HTML, links or images.
 */
export function markdown(text: string): HTMLElement {
  const root = document.createElement('div');
  root.className = 'answer';
  let list: HTMLElement | null = null;
  let paragraph: string[] = [];
  const add = (tag: string, content: string, parent: HTMLElement = root) => {
    const element = document.createElement(tag);
    inline(element, content);
    parent.append(element);
  };
  const finish = () => {
    if (paragraph.length) add('p', paragraph.join(' '));
    paragraph = [];
  };

  // The last block may still be open while the answer is being written.
  text.split(/^```[^\n]*\n?/m).forEach((part, i) => {
    if (i % 2) {
      const code = document.createElement('pre');
      code.textContent = part.replace(/\n$/, '');
      code.tabIndex = 0;
      root.append(code);
      return;
    }
    for (const line of part.split('\n')) {
      const item = /^\s*([-*]|\d+[.)])\s+(.*)/.exec(line);
      const heading = /^#{1,6}\s+(.*)/.exec(line);
      if (!line.trim() || item || heading) finish();
      if (item) {
        const tag = /\d/.test(item[1]!) ? 'ol' : 'ul';
        if (list?.localName !== tag) root.append((list = document.createElement(tag)));
        add('li', item[2]!, list);
        continue;
      }
      if (line.trim()) list = null;
      if (heading) add('h3', heading[1]!);
      else if (line.trim()) paragraph.push(line.trim());
    }
    finish();
    list = null;
  });
  return root;
}

function inline(element: HTMLElement, text: string) {
  for (const part of text.split(/(`[^`]+`|\*\*[^*]+\*\*)/)) {
    const tag = part.length > 2 && part.startsWith('`') ? 'code' : part.length > 4 && part.startsWith('**') ? 'b' : '';
    if (!tag) {
      element.append(part);
      continue;
    }
    const inner = document.createElement(tag);
    inner.textContent = tag === 'code' ? part.slice(1, -1) : part.slice(2, -2);
    element.append(inner);
  }
}
