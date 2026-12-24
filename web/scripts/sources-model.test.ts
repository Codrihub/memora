// Tests for a note's sources: reading and writing the frontmatter list without touching the rest.
// Run: node --experimental-strip-types --test web/scripts/sources-model.test.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { sourceKind, sourcesIn, withSources } from '../src/vault/sources-model.ts';

const NOTE = '---\ntitle: A\ntags:\n  - one\n---\n\nBody\n';

test('every kind of source reads back as written', () => {
  const given = ['https://e.com/a?b=1,2#c', 'Tech/N.md', '[[Meeting]]', 'Recap: "next week"', 'C:\\docs\\p.pdf', '- dash', '2026'];
  const text = withSources(NOTE, given);
  assert.deepEqual(sourcesIn(text), given);
  assert.ok(text.startsWith('---\ntitle: A\ntags:\n  - one\nsources:\n  - https://e.com'));
  assert.ok(text.endsWith('---\n\nBody\n'));
  assert.equal(withSources(text, []), NOTE);
});

test('a note without the field, and one whose source is not known', () => {
  assert.equal(sourcesIn(NOTE), null);
  assert.equal(sourcesIn('Body'), null);
  assert.deepEqual(sourcesIn('---\nsources: "-"\n---\nBody'), []);
  assert.deepEqual(sourcesIn('---\nsources: https://e.com\n---\n'), ['https://e.com']);
});

test('the frontmatter comes and goes with the only field in it', () => {
  const text = withSources('Body\n', ['a.md']);
  assert.equal(text, '---\nsources:\n  - a.md\n---\nBody\n');
  assert.equal(withSources(text, []), 'Body\n');
  assert.equal(withSources('---\nsources: "-"\n---\nBody\n', ['a.md']), text);
});

test('only web addresses become links', () => {
  assert.equal(sourceKind('https://e.com/x').kind, 'url');
  assert.equal(sourceKind('javascript:alert(1)').kind, 'text');
  assert.deepEqual(sourceKind('[[Plan|the plan]]'), { kind: 'note', target: 'Plan' });
  assert.equal(sourceKind('Tech/N.md').kind, 'note');
  assert.equal(sourceKind('told by the shop on Monday').kind, 'text');
});

test('nothing but a web address is ever opened', () => {
  for (const s of ['javascript:alert(1)', ' javascript:alert(1)', 'data:text/html,<script>', 'vbscript:x', 'file:///etc/passwd', 'https:alert(1)', 'https://e.com/ onclick=x', '//e.com'])
    assert.notEqual(sourceKind(s).kind, 'url', s);
});
