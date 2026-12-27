// Tests for the time zones a schedule can have: a named one, or an offset from UTC.
// Run: node scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { offsetOf, offsetText, offsetZone, zoneText } from '../src/ui/zone.ts';

test('an offset is stored and shown the same way back', () => {
  for (const [min, stored, shown] of [
    [420, 'UTC+07:00', 'UTC+7'],
    [-210, 'UTC-03:30', 'UTC-3:30'],
    [0, 'UTC', 'UTC'],
  ] as [number, string, string][]) {
    assert.equal(offsetZone(min), stored);
    assert.equal(offsetText(min), shown);
    assert.equal(offsetOf(stored), min);
    assert.equal(zoneText(stored), shown);
  }
});

test('a city follows its summer time', () => {
  assert.equal(offsetOf('Europe/London', Date.UTC(2026, 6, 1)), 60);
  assert.equal(offsetOf('Europe/London', Date.UTC(2026, 11, 1)), 0);
  assert.equal(offsetOf('Asia/Kathmandu'), 345);
  assert.equal(zoneText('America/New_York'), 'America/New York');
});
