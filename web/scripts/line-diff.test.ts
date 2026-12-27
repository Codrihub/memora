// The difference the owner sees before approving a change, and the words for a schedule.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { lineDiff } from '../src/ui/line-diff.ts';
import { cadenceWords } from '../src/ui/when.ts';
import { timeText } from '../src/ui/zone.ts';

const show = (a: string, b: string): string => lineDiff(a, b).map((l) => ({ add: '+', del: '-', ctx: ' ', hunk: '~' })[l.kind] + l.text).join('|');

test('a change shows with the lines around it', () => {
  assert.equal(show('a\nb\nc\n', 'a\nx\nc\n'), ' a|-b|+x| c');
  assert.equal(show('', 'new\n'), '+new');
  assert.equal(show('old\n', ''), '-old');
  assert.equal(show('same\n', 'same\n'), '');
  const long = Array.from({ length: 30 }, (_, i) => `l${i}`);
  const edited = long.with(15, 'changed');
  assert.equal(show(long.join('\n'), edited.join('\n')), '~| l12| l13| l14|-l15|+changed| l16| l17| l18|~');
});

test('every line of both texts is accounted for', () => {
  const words = 'a b c d'.split(' ');
  for (let seed = 1; seed < 200; seed++) {
    let r = seed;
    const text = (): string => Array.from({ length: (r = (r * 48271) % 2147483647) % 7 }, () => words[(r = (r * 48271) % 2147483647) % 4]).join('\n');
    const [a, b] = [text(), text()];
    const d = lineDiff(a, b).filter((l) => l.kind !== 'hunk');
    if (!d.length) {
      assert.equal(a, b);
      continue;
    }
    const side = (skip: string): string => d.filter((l) => l.kind !== skip).map((l) => l.text).join('\n');
    assert.ok(a.includes(side('add')) && b.includes(side('del')), `${JSON.stringify(a)} -> ${JSON.stringify(b)}`);
  }
});

test('huge texts do not hang the page', () => {
  const big = (p: string): string => Array.from({ length: 20_000 }, (_, i) => p + i).join('\n');
  const began = Date.now();
  assert.equal(lineDiff(big('a'), big('b')).length, 40_000);
  assert.ok(Date.now() - began < 2000);
});

test('when something runs is said in words', () => {
  const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
  assert.equal(cadenceWords({ every: 'day', days: [], at: 450, tz }), `Every day at ${timeText(450)}`);
  assert.equal(cadenceWords({ every: 'week', days: [1, 5], at: 0, tz }), `Monday, Friday at ${timeText(0)}`);
  assert.equal(cadenceWords({ every: 'month', days: [31], at: 60, tz: 'Mars/Base' }), `Day 31 of every month at ${timeText(60)} (Mars/Base)`);
});
