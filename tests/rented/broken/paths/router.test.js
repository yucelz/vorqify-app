import assert from 'node:assert/strict';
import { test } from 'node:test';
import { match } from './match.js';
import { Router } from './router.js';

test('usual patterns', () => {
  assert.deepEqual(match('/users/:id', '/users/7'), { id: '7' });
  assert.equal(match('/users/:id', '/users'), null);
  assert.deepEqual(match('/users/:id?', '/users'), {});
  assert.deepEqual(match('/files/*path', '/files/a/b%20c'), { path: 'a/b c' });
  assert.deepEqual(match('/files/*path', '/files'), { path: '' });
});

test('something follows the star', () => {
  assert.deepEqual(match('/files/*path/edit', '/files/a/b/edit'), { path: 'a/b' });
  assert.deepEqual(match('/files/*path/edit', '/files/edit/edit'), { path: 'edit' });
  assert.equal(match('/files/*path/edit', '/files/a/b'), null);
});

test('something follows a piece that may be missing', () => {
  assert.deepEqual(match('/:language?/about', '/about'), {});
  assert.deepEqual(match('/:language?/about', '/tr/about'), { language: 'tr' });
});

test('a wrong code in the address fits nothing', () => {
  assert.equal(match('/users/:id', '/users/%E0%A4%A'), null);
});

test('the most exact page wins', () => {
  const router = new Router().add('/*all', 'lost').add('/:kind/new', 'any new').add('/users/:id', 'user').add('/users/new', 'new user');
  assert.equal(router.find('/users/new').page, 'new user');
  assert.equal(router.find('/users/8').page, 'user');
  assert.equal(router.find('/teams/new').page, 'any new');
  assert.equal(router.find('/a/b/c').page, 'lost');
});

test('the first piece that differs decides', () => {
  const router = new Router().add('/:a/b/c', 'late').add('/a/:b/:c', 'early');
  assert.equal(router.find('/a/b/c').page, 'early');
});

test('the search', () => {
  assert.deepEqual(new Router().add('/find', 'find').find('/find?q=a%20b').search, { q: 'a b' });
});
