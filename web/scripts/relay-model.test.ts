// Tests for the Relay page's pure helpers.
// Run: node scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  RELAY_FILTERS,
  RELAY_STATUSES,
  canCancel,
  countOf,
  isHeldForApproval,
  isRelayFilter,
  isRelayStatus,
  pillClass,
  snippet,
  type RelayCounts,
} from '../src/views/relay-model.ts';

test('relay statuses and filters are recognised, unknown values are not', () => {
  assert.deepEqual(RELAY_FILTERS, ['all', ...RELAY_STATUSES]);
  for (const s of RELAY_STATUSES) {
    assert.equal(isRelayStatus(s), true, s);
    assert.equal(isRelayFilter(s), true, s);
  }
  assert.equal(isRelayFilter('all'), true);
  assert.equal(isRelayStatus('all'), false);
  for (const bad of ['', 'done', 'QUEUED', null, undefined, 3, {}]) {
    assert.equal(isRelayStatus(bad), false);
    assert.equal(isRelayFilter(bad), false);
  }
});

test('snippet collapses whitespace and cuts with an ellipsis', () => {
  assert.equal(snippet('  hello \n  world\t '), 'hello world');
  assert.equal(snippet('abcdef', 6), 'abcdef');
  assert.equal(snippet('abcdef', 5), 'abcd…');
  assert.equal(snippet('hello   world', 7), 'hello…');
  assert.equal(snippet(null), '');
  assert.equal(snippet(undefined), '');
  assert.equal(snippet('line one\nline two', 80), 'line one line two');
});

test('only queued requests can be cancelled', () => {
  assert.equal(canCancel({ status: 'queued' }), true);
  for (const s of RELAY_STATUSES.filter((x) => x !== 'queued')) {
    assert.equal(canCancel({ status: s }), false, s);
  }
});

test('only unapproved queued high-risk requests are held', () => {
  assert.equal(isHeldForApproval({ status: 'queued', needs_approval: true, approved_at: null }), true);
  assert.equal(isHeldForApproval({ status: 'queued', needs_approval: true, approved_at: 10 }), false);
  assert.equal(isHeldForApproval({ status: 'claimed', needs_approval: true, approved_at: null }), false);
  assert.equal(isHeldForApproval({ status: 'queued', needs_approval: false, approved_at: null }), false);
});

test('pill classes mark queued, claimed, answered and failed', () => {
  assert.equal(pillClass('queued'), 'acc');
  assert.equal(pillClass('claimed'), 'warn');
  assert.equal(pillClass('answered'), 'ok');
  assert.equal(pillClass('failed'), 'err');
  assert.equal(pillClass('expired'), '');
  assert.equal(pillClass('cancelled'), '');
});

test('counts read the named filter and never show a bogus badge', () => {
  const counts: RelayCounts = { all: 7, queued: 2, claimed: 1, answered: 3, failed: 0, expired: 1, cancelled: 0 };
  assert.equal(countOf(counts, 'all'), 7);
  assert.equal(countOf(counts, 'queued'), 2);
  assert.equal(countOf(counts, 'failed'), 0);
  assert.equal(countOf(counts, 'cancelled'), 0);
  assert.equal(countOf(null, 'all'), 0);
  assert.equal(countOf(undefined, 'queued'), 0);
  assert.equal(countOf({ ...counts, queued: -4 }, 'queued'), 0);
  assert.equal(countOf({ ...counts, queued: Number.NaN }, 'queued'), 0);
  assert.equal(countOf({ all: 1 } as RelayCounts, 'expired'), 0);
});
