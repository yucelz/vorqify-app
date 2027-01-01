import { match, pieces } from './match.js';

/** Finds the page for an address. The most exact pattern wins, and not the first one. */
export class Router {
  constructor() {
    this.pages = [];
  }

  add(pattern, page) {
    this.pages.push({ pattern, page });
    this.pages.sort((a, b) => compare(a.pattern, b.pattern));
    return this;
  }

  find(address) {
    const [path, search = ''] = address.split('?');
    for (const { pattern, page } of this.pages) {
      const values = match(pattern, path);
      if (values) return { page, values, search: Object.fromEntries(new URLSearchParams(search)) };
    }
    return null;
  }
}

const weight = (piece) => (piece.startsWith('*') ? 3 : piece.endsWith('?') ? 2 : piece.startsWith(':') ? 1 : 0);

/** Negative if pattern a is more exact than b: the first piece that differs decides. */
function compare(a, b) {
  const sum = (pattern) => pieces(pattern).reduce((all, piece) => all + weight(piece), 0);
  return sum(a) - sum(b);
}
