// Tests for the local note ranking that mirrors the server's search tiers.
// Run: node web/scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { markRanges, parseFind, rankLocal } from '../src/find-rank.ts';

const notes = [
  { path: 'long body.md', name: 'long body', mtime: 1 },
  { path: 'My garden plan.md', name: 'My garden plan', mtime: 1 },
  { path: 'Garden tools.md', name: 'Garden tools', mtime: 1 },
  { path: 'Garden.md', name: 'Garden', mtime: 1 },
  { path: 'Gardening/seeds.md', name: 'seeds', mtime: 1 },
  { path: 'x.md', name: 'x', title: 'Garden journal', mtime: 1 },
];

test('parseFind splits words from #tag and in:folder filters', () => {
  const q = parseFind('  Rust  Notes #Lang in:Projects/Web tag:x/y in:"My Folder" ');
  assert.equal(q.phrase, 'rust notes');
  assert.deepEqual(q.words, ['rust', 'notes']);
  assert.deepEqual(q.tags, ['lang', 'x/y']);
  assert.deepEqual(q.folders, ['projects/web', 'my folder']);
  const c = parseFind('c# in:');
  assert.deepEqual(c.words, ['c']);
  assert.deepEqual(c.tags, []);
  assert.deepEqual(c.folders, []);
});

test('exact name, then starts with, then contains, then folder', () => {
  const got = rankLocal(notes, 'garden').map((h) => [h.note.path, h.matched]);
  assert.deepEqual(got, [
    ['Garden.md', 'name'],
    ['x.md', 'name'],
    ['Garden tools.md', 'name'],
    ['My garden plan.md', 'name'],
    ['Gardening/seeds.md', 'path'],
  ]);
});

test('every word in the name counts; ties go to newer notes', () => {
  const two = [
    { path: 'a/alpha one.md', name: 'alpha one', mtime: 1 },
    { path: 'b/alpha two.md', name: 'alpha two', mtime: 5 },
  ];
  assert.deepEqual(
    rankLocal(two, 'alpha').map((h) => h.note.path),
    ['b/alpha two.md', 'a/alpha one.md'],
  );
  assert.deepEqual(
    rankLocal(notes, 'plan garden').map((h) => h.note.path),
    ['My garden plan.md'],
  );
});

test('in: scopes, tags wait for the server, folder option scopes', () => {
  assert.deepEqual(
    rankLocal(notes, 'seeds in:garden').map((h) => h.note.path),
    ['Gardening/seeds.md'],
  );
  assert.deepEqual(rankLocal(notes, 'garden #plants'), []);
  assert.deepEqual(
    rankLocal(notes, 'seeds', 20, 'Gardening').map((h) => h.note.path),
    ['Gardening/seeds.md'],
  );
  assert.deepEqual(rankLocal(notes, 'garden', 20, 'Elsewhere'), []);
});

test('markRanges marks the phrase, else each word', () => {
  assert.deepEqual(markRanges('My Garden Plan', 'garden'), [[3, 9]]);
  assert.deepEqual(markRanges('My Garden Plan', 'plan garden'), [
    [3, 9],
    [10, 14],
  ]);
  assert.deepEqual(markRanges('abc', ''), []);
});
