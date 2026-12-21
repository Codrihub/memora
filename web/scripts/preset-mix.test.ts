// Tests for combining ready-made tool lists.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dropMix, isAllMix, mixLabel, mixOf, mixPerms, samePerms, toggleMix, type ToolPreset } from '../src/control/preset-mix.ts';

// The shape of `GET /api/keys/presets`: Notes holds all of Reader and Boards, Boards adds card tools.
const DEFS: ToolPreset[] = [
  { name: 'reader', tools: ['read_memory', 'search_memory', 'kanban_get_board'], scopes: ['mcp', 'read'] },
  { name: 'notes', tools: ['read_memory', 'search_memory', 'kanban_get_board', 'save_memory', 'kanban_move_card'], scopes: ['mcp', 'read', 'write'] },
  { name: 'kanban', tools: ['read_memory', 'kanban_get_board', 'kanban_move_card', 'list_pins'], scopes: ['mcp', 'read', 'write'] },
  { name: 'full', tools: null, scopes: ['mcp', 'read', 'write'] },
];

test('one list gives exactly its own tools and scopes', () => {
  assert.deepEqual(mixPerms(DEFS, ['reader']), { scopes: ['mcp', 'read'], tools: ['kanban_get_board', 'read_memory', 'search_memory'] });
  assert.equal(mixPerms(DEFS, []), null);
  assert.equal(mixPerms(DEFS, ['full']), null, 'only the combinable lists count');
});

test('lists together give the union of tools and of scopes', () => {
  assert.deepEqual(mixPerms(DEFS, ['reader', 'kanban']), {
    scopes: ['mcp', 'read', 'write'],
    tools: ['kanban_get_board', 'kanban_move_card', 'list_pins', 'read_memory', 'search_memory'],
  });
  // Order of choosing does not matter.
  assert.deepEqual(mixPerms(DEFS, ['kanban', 'reader']), mixPerms(DEFS, ['reader', 'kanban']));
  const rn = mixPerms(DEFS, ['reader', 'notes'])!;
  assert.deepEqual(rn.scopes, ['mcp', 'read', 'write']);
  assert.deepEqual(rn.tools, [...DEFS[1].tools!].sort());
});

test('all three is every tool, new ones included', () => {
  assert.ok(isAllMix(DEFS, ['kanban', 'reader', 'notes']));
  assert.ok(!isAllMix(DEFS, ['reader', 'notes']));
  assert.deepEqual(mixPerms(DEFS, ['reader', 'notes', 'kanban']), { scopes: ['mcp', 'read', 'write'], tools: '*' });
  // A list the server does not offer cannot be part of "all".
  assert.ok(!isAllMix(DEFS.filter((d) => d.name !== 'kanban'), ['reader', 'notes', 'kanban']));
});

test('click toggles, right click only takes off', () => {
  let c = toggleMix([], 'notes');
  assert.deepEqual(c, ['notes']);
  c = toggleMix(c, 'reader');
  assert.deepEqual(c, ['reader', 'notes'], 'kept in the usual order');
  c = toggleMix(c, 'notes');
  assert.deepEqual(c, ['reader']);
  assert.deepEqual(dropMix(c, 'kanban'), ['reader'], 'taking off one that is off changes nothing');
  assert.deepEqual(dropMix(c, 'reader'), []);
});

test('permissions are traced back to the smallest combination', () => {
  assert.deepEqual(mixOf(DEFS, mixPerms(DEFS, ['reader', 'notes'])!), ['notes']);
  assert.deepEqual(mixOf(DEFS, mixPerms(DEFS, ['reader', 'kanban'])!), ['reader', 'kanban']);
  assert.deepEqual(mixOf(DEFS, { scopes: ['mcp', 'read'], tools: ['read_memory'] }), []);
  // Tools this server does not have are left out of the comparison.
  const has = (n: string): boolean => n !== 'search_memory';
  assert.deepEqual(mixOf(DEFS, { scopes: ['read', 'mcp'], tools: ['kanban_get_board', 'read_memory'] }, has), ['reader']);
  assert.ok(samePerms({ scopes: ['mcp'], tools: '*' }, { scopes: ['mcp'], tools: '*' }));
  assert.ok(!samePerms({ scopes: ['mcp'], tools: '*' }, { scopes: ['mcp'], tools: ['read_memory'] }));
});

test('label reads in the usual order', () => {
  const names: Record<string, string> = { reader: 'Reader', notes: 'Notes', kanban: 'Boards' };
  assert.equal(mixLabel(['kanban', 'reader'], (n) => names[n]), 'Reader + Boards');
});
