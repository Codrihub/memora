// Token limits as the owner types them, and as the app shows them.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fmtTokens } from '../src/assistant/api.ts';
import { parseTokens } from '../src/assistant/model-settings.ts';

test('limits are read with or without a unit', () => {
  const read: [string, number | null][] = [
    ['128000', 128_000],
    ['128,000', 128_000],
    ['1.048.576', 1_048_576],
    ['128k', 128_000],
    ['1M', 1_000_000],
    ['1.05m', 1_050_000],
    ['1,05 M', 1_050_000],
    ['  ', null],
  ];
  for (const [text, want] of read) assert.equal(parseTokens(text), want, text);
  for (const text of ['many', '12.5', '-3', '1kk']) assert.ok(Number.isNaN(parseTokens(text)), text);
});

test('limits keep the figures that matter', () => {
  assert.deepEqual([999, 4096, 32_000, 1_000_000, 1_050_000, 20_000_000].map(fmtTokens), ['999', '4.1k', '32k', '1M', '1.05M', '20M']);
});
