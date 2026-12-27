import assert from 'node:assert/strict';
import { test } from 'node:test';
import { foldSteps, stepsTo } from '../src/vault/path-steps';

test('stepsTo lists every folder on the way, the outermost first', () => {
  assert.deepEqual(stepsTo(''), []);
  assert.deepEqual(stepsTo('Work/Plans/2026'), ['Work', 'Work/Plans', 'Work/Plans/2026']);
});

test('a short path keeps its folders, a long one only the nearest', () => {
  assert.deepEqual(foldSteps([]), { folded: [], kept: [] });
  assert.deepEqual(foldSteps(['a', 'a/b']), { folded: [], kept: ['a', 'a/b'] });
  assert.deepEqual(foldSteps(['a', 'a/b', 'a/b/c']), { folded: ['a', 'a/b'], kept: ['a/b/c'] });
});
