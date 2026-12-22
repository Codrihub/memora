// Tests for how Activity tells what the AIs did: sittings, their place on the day, the days shown.
// Run: node scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { daysOf, dayStart, didChange, PAUSE, placeOf, shiftDay, sittingsOf, type Weight } from '../src/views/journal-model.ts';
import type { ActivityItem } from '../src/control/feed.ts';

const noon = new Date(2026, 11, 22, 12, 0, 0).getTime() / 1000;
let n = 0;
const act = (at: number, action: string, paths: string[] = [], more: Partial<ActivityItem> = {}): ActivityItem => ({
  id: 'x' + ++n, ts: noon + at, actor: 'Writer', action, label: '', paths, source: 'agent', ok: true, raw: { actor_id: 'k_1' }, ...more,
});
const weigh = (it: ActivityItem): Weight => (it.ok === false ? 'problem' : /^(read|search|list)/.test(it.action) ? 'look' : 'change');
const newest = (xs: ActivityItem[]): ActivityItem[] => [...xs].sort((a, b) => b.ts - a.ts);

test('work without a long pause is one sitting', () => {
  const [s, ...rest] = sittingsOf(newest([act(0, 'read_memory', ['A.md']), act(60, 'read_memory', ['B.md']), act(600, 'patch_memory', ['A.md'])]), weigh);
  assert.equal(rest.length, 0);
  assert.deepEqual([s.from, s.to], [noon, noon + 600]);
  assert.deepEqual(s.changed, ['A.md']);
  // A note it went on to change is not listed as only read.
  assert.deepEqual(s.read, ['B.md']);
  assert.equal(didChange(s, weigh), true);
});

test('a long pause, another AI or another day starts a new one', () => {
  const rows = newest([
    act(0, 'patch_memory', ['A.md']),
    act(PAUSE + 1, 'patch_memory', ['A.md']),
    act(10, 'patch_memory', ['C.md'], { actor: 'Planner', raw: { actor_id: 'k_2' } }),
  ]);
  assert.deepEqual(sittingsOf(rows, weigh).map((s) => s.who), ['Writer', 'Planner', 'Writer']);
  const night = dayStart(noon) + 86_400 - noon;
  assert.equal(sittingsOf(newest([act(night - 30, 'patch_memory', ['A.md']), act(night + 30, 'patch_memory', ['A.md'])]), weigh).length, 2);
});

test('two keys with one name stay apart, and a sitting keeps its id while it grows', () => {
  assert.equal(sittingsOf(newest([act(0, 'patch_memory'), act(5, 'patch_memory', [], { raw: { actor_id: 'k_2' } })]), weigh).length, 2);
  const first = act(0, 'patch_memory', ['A.md']);
  const [a] = sittingsOf([first], weigh);
  const [b] = sittingsOf(newest([first, act(90, 'patch_memory', ['B.md'])]), weigh);
  assert.equal(a.id, b.id);
  assert.deepEqual(b.changed, ['B.md', 'A.md']);
});

test('a moved note goes by its new path; problems change nothing', () => {
  const [s] = sittingsOf(newest([act(0, 'move_memory', ['A.md', 'Done/A.md']), act(5, 'patch_memory', ['B.md'], { ok: false })]), weigh);
  assert.deepEqual(s.changed, ['Done/A.md']);
  assert.equal(s.problems, 1);
});

test('its place on the day', () => {
  const p = placeOf({ from: noon, to: noon + 3600 });
  assert.equal(p.left, 0.5);
  assert.ok(Math.abs(p.width - 1 / 24) < 1e-9);
});

test('the days of a window, oldest first and capped', () => {
  const today = dayStart(noon);
  assert.deepEqual(daysOf(noon - 2 * 86_400, noon, 30), [shiftDay(today, -2), shiftDay(today, -1), today]);
  assert.deepEqual(daysOf(today, noon, 30), [today]);
  assert.equal(daysOf(0, noon, 14).length, 14);
});
