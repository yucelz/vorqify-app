import assert from 'node:assert/strict';
import { test } from 'node:test';
import { Heap } from './heap.js';
import { Timers } from './timers.js';

test('the heap sorts', () => {
  const heap = new Heap((a, b) => a < b);
  const numbers = [9, 4, 7, 1, 8, 2, 6, 3, 5, 0];
  for (const number of numbers) heap.add(number);
  assert.deepEqual(numbers.map(() => heap.remove()), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
});

test('an entry in the middle can go', () => {
  const heap = new Heap((a, b) => a < b);
  for (const number of [1, 10, 2, 11, 12, 3, 4]) heap.add(number);
  heap.remove(heap.items.indexOf(11));
  assert.deepEqual(Array.from({ length: 6 }, () => heap.remove()), [1, 2, 3, 4, 10, 12]);
});

test('timers of one moment keep their order', () => {
  const timers = new Timers();
  const said = [];
  for (const name of 'abcdefgh') timers.set(() => said.push(name), 5);
  timers.advance(5);
  assert.equal(said.join(''), 'abcdefgh');
});

test('a repeated timer', () => {
  const timers = new Timers();
  const said = [];
  timers.set(() => said.push(timers.now), 10, 10);
  timers.advance(35);
  assert.deepEqual(said, [10, 20, 30]);
  assert.equal(timers.now, 35);
});

test('a repeated timer can end itself', () => {
  const timers = new Timers();
  let count = 0;
  const id = timers.set(() => {
    if (++count === 2) timers.cancel(id);
  }, 1, 1);
  timers.advance(10);
  assert.equal(count, 2);
});

test('a timer that sets another one', () => {
  const timers = new Timers();
  const said = [];
  timers.set(() => timers.set(() => said.push(timers.now), 3), 2);
  timers.advance(5);
  assert.deepEqual(said, [5]);
});
