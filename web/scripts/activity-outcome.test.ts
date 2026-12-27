// Tests for how a stored agent call finds out whether it worked (reconcile).
// Run: node scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { reconcile } from '../src/control/sentence.ts';
import type { ActivityItem } from '../src/control/feed.ts';

let n = 0;
const row = (ts: number, action: string, path: string, source: ActivityItem['source'] = 'agent', ok?: boolean): ActivityItem => ({
  id: 'x' + ++n, ts, actor: 'Writer', action, label: path, paths: [path], source, ok, raw: {},
});

test('a write right after a read of the same note worked', () => {
  const read = row(100, 'read_memory', 'Plan.md', 'agent', true);
  const write = row(105, 'patch_memory', 'Plan.md');
  const event = row(105.1, 'node_updated', 'Plan.md', 'vault');
  for (const items of [[read, write, event], [event, write, read]]) {
    write.ok = undefined;
    event.echo = undefined;
    reconcile(items);
    assert.equal(write.ok, true);
    assert.equal(event.echo, true);
  }
});

test('a write that left no note event did not work', () => {
  const write = row(105, 'patch_memory', 'Plan.md');
  reconcile([write, row(300, 'node_updated', 'Plan.md', 'vault')]);
  assert.equal(write.ok, false);
});

test('two quick writes each keep their own note event', () => {
  const [a, b] = [row(100, 'patch_memory', 'Plan.md'), row(104, 'patch_memory', 'Plan.md')];
  const events = [row(100.1, 'node_updated', 'Plan.md', 'vault'), row(104.1, 'node_updated', 'Plan.md', 'vault')];
  reconcile([events[1], b, events[0], a]);
  assert.deepEqual([a.ok, b.ok], [true, true]);
});

test('a change approved right after it was asked for worked', () => {
  const asked = row(100, 'ask_approval', 'Plan.md', 'agent', true);
  const write = row(105, 'patch_memory', 'Plan.md');
  reconcile([asked, write, row(105.1, 'node_updated', 'Plan.md', 'vault')]);
  assert.equal(write.ok, true);
});
