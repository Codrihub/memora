// The Structure tab's open folders: each on its own, closing a folder closes all it holds.
// Run: node scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { closeFolderIn, isOpen, openDiff, openFolderIn, prefixes, restoreOpen, toggleFolderIn } from '../src/vault/structure-model.ts';

test('prefixes run from just below the base down to the folder', () => {
  assert.deepEqual(prefixes('A/B/C'), ['A', 'A/B', 'A/B/C']);
  assert.deepEqual(prefixes('A/B/C', 'A'), ['A/B', 'A/B/C']);
  assert.deepEqual(prefixes('A', 'A'), []);
  assert.deepEqual(prefixes('AB/C', 'A'), []);
  assert.deepEqual(prefixes('X/Y', 'A'), []);
  assert.deepEqual(prefixes(''), []);
  assert.deepEqual(prefixes('A//B'), []);
});

test('opening a folder leaves the others open', () => {
  let b: string[] = [];
  for (const p of ['A', 'A/B', 'C', 'A/D']) b = toggleFolderIn(b, p);
  assert.deepEqual(b, ['A', 'A/B', 'C', 'A/D']);
  assert.ok(isOpen(b, 'A/B'));
  assert.deepEqual(toggleFolderIn(b, 'A/B'), ['A', 'C', 'A/D']);
});

test('opening a folder opens the way to it, once', () => {
  assert.deepEqual(openFolderIn(['A'], 'A/B/C'), ['A', 'A/B', 'A/B/C']);
  assert.deepEqual(openFolderIn(['A/B'], 'A/B/C', 'A'), ['A/B', 'A/B/C']);
});

test('closing a folder closes everything below it, and only that', () => {
  const b = ['A', 'A/B', 'A/B/C'];
  assert.deepEqual(closeFolderIn(b, 'A/B'), ['A']);
  assert.deepEqual(closeFolderIn(b, 'A'), []);
  // A folder whose name only starts the same stays open.
  assert.deepEqual(closeFolderIn(['A', 'AB'], 'A'), ['AB']);
});

test('saved folders come back when they and the way to them still exist', () => {
  const exists = (p: string): boolean => ['A', 'A/B', 'X'].includes(p);
  assert.deepEqual(restoreOpen(['A/B', 'A', 'X', 'Q'], '', exists), ['A', 'X', 'A/B']);
  assert.deepEqual(restoreOpen(['A', 'A/B', 'A/B/C'], '', exists), ['A', 'A/B']);
  assert.deepEqual(restoreOpen(['A/B', 'X'], 'A', exists), ['A/B']);
  // Its parent was closed: nothing to show it in.
  assert.deepEqual(restoreOpen(['A/B'], '', exists), []);
});

test('a change says what to close (deepest first) and what to open (top first)', () => {
  assert.deepEqual(openDiff(['A', 'A/B', 'A/B/C'], ['A', 'A/D']), { close: ['A/B/C', 'A/B'], open: ['A/D'] });
  assert.deepEqual(openDiff([], ['A', 'A/B']), { close: [], open: ['A', 'A/B'] });
});
