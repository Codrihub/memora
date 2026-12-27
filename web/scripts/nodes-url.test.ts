// Note and folder addresses: what the app writes reads back as the same path, and nothing unsafe reads at all.
// Run: node scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  decodePath,
  folderUrl,
  looksLikeNote,
  nodeUrl,
  notesUrl,
  parseNodesPath,
  resolveRoute,
  safeNodePath,
  viewOf,
  type Route,
} from '../src/nodes-url.ts';

const PATHS = [
  'Plan.md',
  'Work/Q1 plans/Launch plan.md',
  'Riset/Ümlaut & ß/日本語ノート.md',
  'a/b/c/d/e/f.md',
  'Odd #1 ?q=x&y/100% sure.md',
  'v1.2/notes',
  "Quote's/\"dq\"/<tag>.md",
];

test('note and folder addresses round-trip through the parser', () => {
  for (const p of PATHS) {
    const n = parseNodesPath(nodeUrl(p));
    assert.deepEqual(n, { kind: 'node', path: p }, p);
    const f = parseNodesPath(folderUrl(p));
    assert.deepEqual(f, { kind: 'folder', path: p }, p);
  }
  assert.deepEqual(parseNodesPath('/nodes'), { kind: 'folder', path: '' });
  assert.equal(folderUrl(''), '/nodes');
});

test('folder addresses match what the MCP tools emit', () => {
  assert.equal(folderUrl('Work/Q1 plans'), '/nodes/Work/Q1%20plans');
  assert.equal(folderUrl('Work'), '/nodes/Work');
  assert.equal(nodeUrl('Work/Q1 plans/Launch.md'), '/node/Work/Q1%20plans/Launch.md');
});

test('the tab rides along as ?view= except for the default one', () => {
  assert.equal(notesUrl('Work'), '/nodes/Work');
  assert.equal(notesUrl('Work', 'structure'), '/nodes/Work');
  assert.equal(notesUrl('Work', 'nodes'), '/nodes/Work?view=nodes');
  assert.equal(notesUrl('', 'folders'), '/nodes?view=folders');
  assert.equal(viewOf('nodes'), 'nodes');
  assert.equal(viewOf('folders'), 'folders');
  for (const v of [null, undefined, '', 'structure', 'NODES', '<script>', 'nodes ']) assert.equal(viewOf(v), 'structure', String(v));
});

test('dot segments, encoded slashes and empty segments are refused', () => {
  for (const rest of [
    '..',
    '.',
    'a/../b',
    'a/./b',
    '%2E%2E/secret',
    '%2e%2e%2Fsecret',
    'a%2Fb',
    'a%2fb/c',
    'a%5Cb',
    'a\\b',
    'a//b',
    '/a',
    'a/',
    '',
    'C:/Windows',
    'c%3A/x',
    '%',
    '%E0%A4%A',
  ]) {
    assert.equal(decodePath(rest), null, rest);
    const n = parseNodesPath('/node/' + rest);
    assert.ok(!n || n.kind === 'bad' || (rest === '' && n === null), rest);
    const f = parseNodesPath('/nodes/' + rest);
    assert.ok(!f || f.kind === 'bad', rest);
  }
});

test('control characters never get through, raw or encoded', () => {
  for (const rest of ['a%00b', '%0A', 'x%1F', '%7F', 'ok/%0D%0Aevil', 'tab%09name']) {
    assert.equal(decodePath(rest), null, rest);
    const r = parseNodesPath('/nodes/' + rest);
    assert.equal(r?.kind, 'bad', rest);
    if (r?.kind === 'bad') assert.ok(!/[\u0000-\u001f\u007f]/.test(r.label), rest);
  }
  assert.equal(safeNodePath('a\u0000b'), null);
  assert.equal(safeNodePath('a\nb'), null);
  assert.equal(safeNodePath('x'.repeat(1025)), null);
});

test('other addresses are not note or folder addresses', () => {
  for (const p of ['/node', '/nodesx', '/nodes-x/a', '/brain', '/', '//nodes/a', '/notes/a']) assert.equal(parseNodesPath(p), null, p);
});

test('a missing path is a note when it ends in .md, else a folder', () => {
  assert.ok(looksLikeNote('A/B.md'));
  assert.ok(looksLikeNote('A/B.MD'));
  assert.ok(!looksLikeNote('A/B'));
  assert.ok(!looksLikeNote('A/B.md/C'));
});

test('routes meet the real tree: folders, notes, and what is in neither', () => {
  const notes = new Set(['Work/Plan.md', 'Inbox.md']);
  const folders = new Set(['', 'Work', 'Work/Sub']);
  const find = {
    note: (p: string): string | null => (notes.has(p) ? p : notes.has(p + '.md') ? p + '.md' : null),
    folder: (p: string): boolean => folders.has(p),
  };
  const r = (x: Partial<Route>): Route => ({ page: 'vault', ...x });
  assert.deepEqual(resolveRoute(r({ folder: 'Work/Sub', view: 'structure' }), '', find), { kind: 'folder', path: 'Work/Sub', view: 'structure' });
  assert.deepEqual(resolveRoute(r({ folder: '' }), '', find), { kind: 'folder', path: '', view: 'nodes' });
  assert.deepEqual(resolveRoute(r({ node: 'Work/Plan.md' }), '', find), { kind: 'node', path: 'Work/Plan.md' });
  // A note address that names a folder opens it; a folder address that names a note opens the note.
  assert.deepEqual(resolveRoute(r({ node: 'Work' }), '', find), { kind: 'folder', path: 'Work', view: 'nodes' });
  assert.deepEqual(resolveRoute(r({ folder: 'Inbox' }), '', find), { kind: 'node', path: 'Inbox.md' });
  assert.deepEqual(resolveRoute(r({ node: 'Work/Gone.md' }), '', find), { kind: 'missing', missing: { what: 'note', label: 'Work/Gone.md' } });
  assert.deepEqual(resolveRoute(r({ folder: 'Work/Nope' }), '', find), { kind: 'missing', missing: { what: 'folder', label: 'Work/Nope' } });
  assert.deepEqual(resolveRoute(r({ node: 'Work/Nope' }), '', find), { kind: 'missing', missing: { what: 'folder', label: 'Work/Nope' } });
  assert.deepEqual(resolveRoute(r({ bad: { of: 'node', label: '../x.md' } }), '/node/..%2Fx.md', find), {
    kind: 'missing',
    missing: { what: 'note', label: '../x.md' },
  });
  assert.deepEqual(resolveRoute({ page: 'brain', unknown: true }, '/what', find), { kind: 'missing', missing: { what: 'page', label: '/what' } });
  assert.deepEqual(resolveRoute({ page: 'pinned' }, '/pinned', find), { kind: 'page', page: 'pinned' });
});
