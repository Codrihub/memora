// Tests for where a Mnemo chat was started (a normal chat, or from a note, board or folder).
// Run: node scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { originIcon, originOf } from '../src/assistant/origin.ts';

const boards = (p: string): boolean => p.startsWith('Boards/');

test('a normal chat has no origin', () => {
  assert.equal(originOf(null, 'global'), null);
  assert.equal(originOf(undefined, 'global'), null);
  assert.equal(originOf('', 'global'), null);
  assert.equal(originIcon(null), 'chat');
});

test('the stored origin names the note, board or folder', () => {
  assert.deepEqual(originOf('note:Work/Plan.md', 'global'), { kind: 'note', path: 'Work/Plan.md', name: 'Plan' });
  assert.deepEqual(originOf('board:Boards/Sprint.md', 'global'), { kind: 'board', path: 'Boards/Sprint.md', name: 'Sprint' });
  assert.deepEqual(originOf('folder:Work/Meetings', 'global'), { kind: 'folder', path: 'Work/Meetings', name: 'Meetings' });
  assert.equal(originIcon(originOf('board:Boards/Sprint.md', 'global')), 'kanban');
  assert.equal(originIcon(originOf('folder:Work', 'global')), 'folder');
});

test('older chats and @mnemo requests take it from their scope', () => {
  assert.deepEqual(originOf(null, 'note:Ideas.md'), { kind: 'note', path: 'Ideas.md', name: 'Ideas' });
  assert.equal(originOf(null, 'note:Boards/Q1.md', boards)?.kind, 'board');
  assert.equal(originOf(null, 'folder:Work')?.name, 'Work');
});

test('anything else is a normal chat', () => {
  assert.equal(originOf('page:x', 'global'), null);
  assert.equal(originOf('note:', 'global'), null);
  assert.equal(originOf('nonsense', 'global'), null);
});
