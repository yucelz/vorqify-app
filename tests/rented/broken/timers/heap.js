/** Keeps the smallest entry on top. `before(a, b)` says whether a comes first. */
export class Heap {
  constructor(before) {
    this.before = before;
    this.items = [];
  }

  get size() {
    return this.items.length;
  }

  get top() {
    return this.items[0];
  }

  add(item) {
    this.items.push(item);
    this.up(this.items.length - 1);
  }

  /** Takes out the top, or the entry at this place. */
  remove(at = 0) {
    const removed = this.items[at];
    const last = this.items.pop();
    if (at < this.items.length) {
      this.items[at] = last;
      this.down(at);
      this.up(at);
    }
    return removed;
  }

  up(at) {
    while (at > 0) {
      const parent = (at - 1) >> 1;
      if (!this.before(this.items[at], this.items[parent])) return;
      this.swap(at, parent);
      at = parent;
    }
  }

  down(at) {
    for (;;) {
      const left = 2 * at + 1;
      const right = left + 1;
      let first = at;
      if (left < this.size && this.before(this.items[left], this.items[at])) first = left;
      if (right < this.size && this.before(this.items[right], this.items[at])) first = right;
      if (first === at) return;
      this.swap(at, first);
      at = first;
    }
  }

  swap(a, b) {
    [this.items[a], this.items[b]] = [this.items[b], this.items[a]];
  }
}
