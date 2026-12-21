// The Structure tab's accordion: one open folder per level, closing a folder closes all it holds.
// Run: node scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  branchDiff,
  closeBranch,
  deepest,
  isOpen,
  openBranch,
  prefixes,
  restoreBranch,
  toggleBranch,
} from '../src/vault/structure-model.ts';

test('prefixes run from just below the base down to the folder', () => {
  assert.deepEqual(prefixes('A/B/C'), ['A', 'A/B', 'A/B/C']);
  assert.deepEqual(prefixes('A/B/C', 'A'), ['A/B', 'A/B/C']);
  assert.deepEqual(prefixes('A', 'A'), []);
  assert.deepEqual(prefixes('AB/C', 'A'), []);
  assert.deepEqual(prefixes('X/Y', 'A'), []);
  assert.deepEqual(prefixes(''), []);
  assert.deepEqual(prefixes('A//B'), []);
});

test('opening a folder closes any open sibling and everything inside it', () => {
  let b: string[] = [];
  b = toggleBranch(b, 'A');
  b = toggleBranch(b, 'A/B');
  b = toggleBranch(b, 'A/B/C');
  assert.deepEqual(b, ['A', 'A/B', 'A/B/C']);
  // A sibling at the second level: A/B and A/B/C close.
  b = toggleBranch(b, 'A/D');
  assert.deepEqual(b, ['A', 'A/D']);
  assert.ok(!isOpen(b, 'A/B') && !isOpen(b, 'A/B/C'));
  // A sibling at the top: the whole chain under A closes.
  b = toggleBranch(b, 'Z');
  assert.deepEqual(b, ['Z']);
});

test('only one folder is open per level, whatever the order', () => {
  let b: string[] = [];
  for (const p of ['A', 'A/B', 'C', 'C/D', 'C/E', 'C/E/F', 'A/B/G']) {
    b = openBranch(b, p);
    const levels = b.map((x) => x.split('/').length);
    assert.equal(new Set(levels).size, levels.length, p);
    for (let i = 1; i < b.length; i++) assert.ok(b[i].startsWith(b[i - 1] + '/'), p);
  }
  assert.deepEqual(b, ['A', 'A/B', 'A/B/G']);
});

test('closing a folder closes everything below it, and only that', () => {
  const b = ['A', 'A/B', 'A/B/C'];
  assert.deepEqual(closeBranch(b, 'A/B'), ['A']);
  assert.deepEqual(closeBranch(b, 'A'), []);
  assert.deepEqual(closeBranch(b, 'A/B/C'), ['A', 'A/B']);
  // A folder whose name only starts the same stays open.
  assert.deepEqual(closeBranch(['A', 'AB'], 'A'), ['AB']);
  assert.deepEqual(toggleBranch(b, 'A/B'), ['A']);
});

test('the branch is rebuilt from its deepest folder, up to what still exists', () => {
  const exists = (p: string): boolean => ['A', 'A/B', 'X'].includes(p);
  assert.equal(deepest(['A', 'A/B']), 'A/B');
  assert.equal(deepest([]), '');
  assert.deepEqual(restoreBranch('A/B', '', exists), ['A', 'A/B']);
  assert.deepEqual(restoreBranch('A/B/C/D', '', exists), ['A', 'A/B']);
  assert.deepEqual(restoreBranch('A/B', 'A', exists), ['A/B']);
  assert.deepEqual(restoreBranch('Q/R', '', exists), []);
  assert.deepEqual(restoreBranch('X/Y', 'A', exists), []);
});

test('a branch change says what to close (deepest first) and what to open (top first)', () => {
  assert.deepEqual(branchDiff(['A', 'A/B', 'A/B/C'], ['A', 'A/D']), { close: ['A/B/C', 'A/B'], open: ['A/D'] });
  assert.deepEqual(branchDiff([], ['A', 'A/B']), { close: [], open: ['A', 'A/B'] });
  assert.deepEqual(branchDiff(['A'], []), { close: ['A'], open: [] });
});
