import { Heap } from './heap.js';

/** Timers for tests and games: time passes only when `advance` is called. */
export class Timers {
  constructor() {
    this.now = 0;
    this.count = 0;
    this.heap = new Heap((a, b) => a.at < b.at);
  }

  /** Calls `run` after this time, and with `every` again and again. Timers of the same moment run in the order in which they were set. */
  set(run, after, every = 0) {
    const timer = { id: ++this.count, at: this.now + after, run, every };
    this.heap.add(timer);
    return timer.id;
  }

  /** Returns whether the timer was still waiting. */
  cancel(id) {
    const at = this.heap.items.findIndex((timer) => timer.id === id);
    if (at < 0) return false;
    this.heap.remove(at);
    return true;
  }

  /** Runs everything that is due, also what is set in the meantime. During a call, `now` is the moment of that timer. */
  advance(time) {
    const end = this.now + time;
    while (this.heap.size && this.heap.top.at <= end) {
      const timer = this.heap.remove();
      this.now = timer.at;
      timer.run();
      if (timer.every) this.heap.add({ ...timer, at: timer.at + timer.every });
    }
    this.now = end;
  }
}
