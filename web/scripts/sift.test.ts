// Tests for the search of small lists.
// Run: node web/scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { edits, mend, plain, sift } from '../src/sift.ts';

const apps = ['Claude Code', 'Visual Studio Code', 'Crème brûlée', 'Weekly_plan', 'Backup server', 'Bayar listrik', 'Web hook'];
const find = (q: string): string[] => sift(apps, q, (x) => x);

test('all the words, in any order, accents or not', () => {
  assert.deepEqual(find('code claude'), ['Claude Code']);
  assert.deepEqual(find('CODE'), ['Claude Code', 'Visual Studio Code']);
  assert.deepEqual(find('creme brulee'), ['Crème brûlée']);
  assert.deepEqual(find('weekly plan'), ['Weekly_plan']);
  assert.deepEqual(find('  '), apps);
});

test('a slip, another form, two words as one', () => {
  assert.deepEqual(find('cluade'), ['Claude Code']);
  assert.deepEqual(find('studoi code'), ['Visual Studio Code']);
  assert.deepEqual(find('backups'), ['Backup server']);
  assert.deepEqual(find('pembayaran'), ['Bayar listrik']);
  assert.deepEqual(find('webhook'), ['Web hook']);
});

test('what is there wins, and nothing is made up', () => {
  assert.deepEqual(sift(['cart', 'card'], 'card', (x) => x), ['card']);
  assert.deepEqual(find('zebra'), []);
  assert.deepEqual(find('cde'), []);
  assert.deepEqual(mend('2026', ['2025']), ['2026']);
  assert.equal(edits('webhook', 'wehbook', 2), 1);
  assert.equal(plain('Two-Words_here'), 'two words here');
});
