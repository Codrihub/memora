// Tests for a note's cover: what its frontmatter line may say, and setting it without touching the rest.
// Run: node --experimental-strip-types --test web/scripts/cover-model.test.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { coverIn, parseCover, withCover } from '../src/vault/cover-model.ts';

const SCENES = ['alps', 'sea'];

test('a cover is a scene, a colour or a picture', () => {
  assert.deepEqual(parseCover('Sea', SCENES, 'Trips'), { kind: 'scene', id: 'sea' });
  assert.deepEqual(parseCover('#F0B48C', SCENES, 'Trips'), { kind: 'color', hex: '#f0b48c' });
  for (const [v, folder, path] of [
    ['a b.png', 'Trips', 'Trips/a b.png'],
    ['a%20b.png', 'Trips', 'Trips/a b.png'],
    ['path:a.png', 'Trips', 'Trips/a.png'],
    ['./a.png', '', 'a.png'],
    ['Other/a.png', 'Trips', 'Other/a.png'],
  ])
    assert.deepEqual(parseCover(v, SCENES, folder), { kind: 'image', src: `/api/vault/file?path=${encodeURIComponent(path)}` });
  assert.deepEqual(parseCover('https://example.com/x', SCENES, 'Trips'), { kind: 'image', src: 'https://example.com/x' });
});

test('anything else is no cover', () => {
  for (const v of ['', 'moon', '#fff;x', '../secret.png', '%2e%2e/secret.png', '/etc/x.png', 'javascript:x.png', 'http://example.com/x.png', 'note.md'])
    assert.equal(parseCover(v, SCENES, 'Trips'), null, v);
});

test('setting a cover changes one line', () => {
  const note = '---\ntitle: a --- b\ntags: [x]\n---\nbody\n';
  const sea = withCover(note, 'sea');
  assert.equal(sea, '---\ntitle: a --- b\ntags: [x]\ncover: sea\n---\nbody\n');
  assert.equal(coverIn(sea), 'sea');
  const plain = withCover(sea, '#f0b48c');
  assert.equal(plain, '---\ntitle: a --- b\ntags: [x]\ncover: "#f0b48c"\n---\nbody\n');
  assert.equal(coverIn(plain), '#f0b48c');
  assert.equal(withCover(plain, ''), note);
});

test('a note without frontmatter gets some, and loses it again', () => {
  const made = withCover('# Hi\n\n---\ntext', 'sea');
  assert.equal(made, '---\ncover: sea\n---\n# Hi\n\n---\ntext');
  assert.equal(withCover(made, ''), '# Hi\n\n---\ntext');
  assert.equal(withCover('# Hi', ''), '# Hi');
  assert.equal(coverIn('# Hi\ncover: sea'), '');
});

test('Windows line ends stay', () => {
  assert.equal(withCover('---\r\na: 1\r\n---\r\nx', 'sea'), '---\r\na: 1\r\ncover: sea\r\n---\r\nx');
});
