// Tests for how Mnemo counts a reply's time (it must not start over when a view comes back).
// Run: node scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { eventTime, fmtSecs, runStart, turnTook } from '../src/assistant/clock.ts';

test('a view that comes back counts from the reply start, not from now', () => {
  // The reply had been running 42 s when this view attached at t = 1000 s.
  const start = runStart(1_000_000, 42_000);
  assert.equal(start, 958_000);
  assert.equal(fmtSecs(1_000_000 - start), '42s');
  // An event replayed from 30 s into the reply happened 12 s ago.
  assert.equal(eventTime(start, 30_000, 1_000_000), 988_000);
});

test('watched or not, the elapsed time is the same', () => {
  // Watching from the start: attached at 0 ms into the reply.
  const watched = runStart(5_000, 0);
  // Coming back 20 s later to the same reply.
  const back = runStart(25_000, 20_000);
  assert.equal(watched, back);
  assert.equal(eventTime(watched, 3_000, 25_000), eventTime(back, 3_000, 25_000));
});

test('unknown or broken times fall back to now', () => {
  assert.equal(runStart(500, undefined), 500);
  assert.equal(runStart(500, -3), 500);
  assert.equal(runStart(500, Number.NaN), 500);
  assert.equal(eventTime(null, 100, 900), 900);
  assert.equal(eventTime(0, 'x', 900), 900);
  // A clock a little ahead never puts an event in the future.
  assert.equal(eventTime(800, 500, 900), 900);
});

test('a stored turn takes the last time of each reply, added up after a steer', () => {
  assert.equal(turnTook([]), 0);
  assert.equal(turnTook([1200, 5400, 9100]), 9100);
  assert.equal(turnTook([1200, 9100, 800, 4000]), 13_100);
  assert.equal(turnTook([null, 'x', 3000, undefined]), 3000);
});

test('times read short', () => {
  assert.equal(fmtSecs(0), '0s');
  assert.equal(fmtSecs(59_999), '59s');
  assert.equal(fmtSecs(125_000), '2m 05s');
  assert.equal(fmtSecs(-5), '0s');
});
