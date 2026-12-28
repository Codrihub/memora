// The order of notes and folders: whose order a folder follows, and how each one compares.
// Run: node scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { byOrder, foldersBy, orderIn, pageOf, usual, type SortKey } from '../src/vault/sort-model.ts';
import type { NoteRef } from '../src/types.ts';

const note = (path: string, mtime: number, created: number, size: number): NoteRef => ({ path, name: path.split('/').pop()!.replace('.md', ''), folder: '', mtime, created, size });
const notes = [note('Work/Week 10.md', 30, 1, 5), note('Work/Week 2.md', 20, 3, 9), note('a.md', 10, 2, 1)];
const titles: Record<string, string> = { 'Work/Week 10.md': 'Alpha', 'Work/Week 2.md': 'beta', 'a.md': 'Zed' };
const sorted = (k: SortKey, d?: 1 | -1): string[] => notes.slice().sort(byOrder({ ...usual(k), ...(d ? { d } : {}) }, (p) => titles[p])).map((n) => n.name);

test('a folder follows its own order, then the nearest one above, then Root', () => {
  const meta = { Root: { sort: 'title', order: 'asc' }, 'A/B': { sort: 'created', order: 'desc' }, C: { color: '#fff' } as never, D: { sort: 'mood' } };
  assert.deepEqual(orderIn(meta, 'A/B/Deep/er'), { k: 'created', d: -1, from: 'A/B' });
  assert.deepEqual(orderIn(meta, 'A'), { k: 'title', d: 1, from: '' });
  assert.deepEqual(orderIn(meta, 'C')?.from, '');
  assert.deepEqual(orderIn(meta, 'D')?.k, 'title', 'an order it does not know is none');
  assert.equal(orderIn({}, 'A/B'), null);
});

test('notes compare by date, name, title, folder and size, both ways', () => {
  assert.deepEqual(sorted('updated'), ['Week 10', 'Week 2', 'a']);
  assert.deepEqual(sorted('created'), ['Week 2', 'a', 'Week 10']);
  assert.deepEqual(sorted('name'), ['a', 'Week 2', 'Week 10']);
  assert.deepEqual(sorted('name', -1), ['Week 10', 'Week 2', 'a']);
  assert.deepEqual(sorted('title'), ['Week 10', 'Week 2', 'a']);
  assert.deepEqual(sorted('folder'), ['a', 'Week 10', 'Week 2']);
  assert.deepEqual(sorted('size'), ['Week 2', 'Week 10', 'a']);
});

test('folders follow the same order: dates, how much they hold, else the name', () => {
  const f = [
    { name: 'b', total: 1, updated: 9, created: 1 },
    { name: 'A', total: 5, updated: 3, created: 8 },
  ];
  const by = (k: SortKey): string => f.slice().sort(foldersBy(usual(k)))[0].name;
  assert.deepEqual((['updated', 'created', 'size', 'title', 'folder'] as SortKey[]).map(by), ['b', 'A', 'A', 'A', 'A']);
});

test('a page says which part it shows and stays inside the list', () => {
  assert.deepEqual(pageOf(341, 2, 100), { page: 2, pages: 4, from: 101, to: 200 });
  assert.deepEqual(pageOf(341, 9, 100), { page: 4, pages: 4, from: 301, to: 341 });
  assert.deepEqual(pageOf(0, 1, 100), { page: 1, pages: 1, from: 0, to: 0 });
});
