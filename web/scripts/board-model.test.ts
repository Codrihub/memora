// Tests for the board's card facts (due state, progress, filter, mentions, neighbours, Boards page
// counts) and for the card panel's text model with mentions: a card nobody changed is written back
// byte for byte, and only what was edited changes.
// Run: node scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  cardDue,
  cardMatches,
  checklistProgress,
  daysBetween,
  dueInfo,
  dueSoonCount,
  filterActive,
  filterCount,
  mentionsIn,
  nearWord,
  neighbour,
  NO_FILTER,
  progress,
  type CardLike,
} from '../src/views/board-model.ts';
import { parseCard, toggleStep, writeCard } from '../src/views/card-text.ts';

const TODAY = '2026-03-10';

test('due dates stand against today', () => {
  assert.equal(daysBetween('2026-03-10', '2026-03-12'), 2);
  assert.equal(daysBetween('2026-03-10', '2026-02-28'), -10);
  // Across a DST change and a year end, whole days still.
  assert.equal(daysBetween('2026-03-28', '2026-03-30'), 2);
  assert.equal(daysBetween('2026-12-31', '2027-01-01'), 1);
  assert.equal(dueInfo('2026-03-09', TODAY)?.state, 'late');
  assert.equal(dueInfo('2026-03-10', TODAY)?.state, 'today');
  assert.equal(dueInfo('2026-03-13', TODAY)?.state, 'soon');
  assert.equal(dueInfo('2026-03-14', TODAY)?.state, 'later');
  assert.equal(dueInfo('2026-03-14T09:00', TODAY)?.day, '2026-03-14');
  assert.equal(dueInfo('', TODAY), null);
  assert.equal(dueInfo('soon', TODAY), null);
  assert.equal(nearWord(dueInfo('2026-03-09', TODAY)), 'yesterday');
  assert.equal(nearWord(dueInfo('2026-03-10', TODAY)), 'today');
  assert.equal(nearWord(dueInfo('2026-03-11', TODAY)), 'tomorrow');
  assert.equal(nearWord(dueInfo('2026-03-12', TODAY)), null);
});

test('a card due day: its fields first, else its earliest date', () => {
  assert.equal(cardDue({ dates: ['2026-04-02', '2026-03-01'] }), '2026-03-01');
  assert.equal(cardDue({ dates: ['02/04/2026'], fields: { date: '2026-04-02' } }), '2026-04-02');
  assert.equal(cardDue({ dates: ['not a date'] }), '');
  assert.equal(cardDue({ dates: [] }), '');
});

test('progress and checklist progress', () => {
  assert.deepEqual(progress(2, 5), { done: 2, total: 5, pct: 40 });
  assert.deepEqual(progress(0, 0), { done: 0, total: 0, pct: 0 });
  assert.deepEqual(progress(7, 5), { done: 5, total: 5, pct: 100 });
  assert.deepEqual(checklistProgress([{ done: true }, { done: false }, { done: true }]), { done: 2, total: 3, pct: 67 });
  assert.deepEqual(checklistProgress(null), { done: 0, total: 0, pct: 0 });
});

const card = (o: Partial<CardLike>): CardLike => ({ text: '', checked: false, tags: [], dates: [], ...o });

test('the board filter', () => {
  const a = card({ text: 'Fix login #bug @{2026-03-08}', tags: ['bug'], dates: ['2026-03-08'] });
  const b = card({ text: 'Write docs #Docs', tags: ['Docs'], checked: true });
  const c = card({ text: 'Plan sprint @{2026-03-15}', dates: ['2026-03-15'] });
  const d = card({ text: 'Ship today @{2026-03-10}', dates: ['2026-03-10'], checked: true });
  const all = [a, b, c, d];
  const pick = (f: Partial<typeof NO_FILTER>): CardLike[] => all.filter((x) => cardMatches(x, { ...NO_FILTER, ...f }, TODAY));
  assert.deepEqual(pick({}), all);
  assert.deepEqual(pick({ done: 'open' }), [a, c]);
  assert.deepEqual(pick({ done: 'done' }), [b, d]);
  assert.deepEqual(pick({ tags: ['docs'] }), [b]);
  assert.deepEqual(pick({ tags: ['bug', 'docs'] }), [a, b]);
  assert.deepEqual(pick({ due: 'late' }), [a]);
  assert.deepEqual(pick({ due: 'today' }), [d]);
  assert.deepEqual(pick({ due: 'week' }), [c, d]);
  assert.deepEqual(pick({ due: 'none' }), [b]);
  assert.deepEqual(pick({ q: 'LOGIN' }), [a]);
  assert.deepEqual(pick({ q: '#docs' }), [b]);
  assert.deepEqual(pick({ q: 'plan sprint' }), [c]);
  assert.deepEqual(pick({ q: 'sprint plan' }), [c]);
  assert.deepEqual(pick({ q: 'nothing here' }), []);
  assert.deepEqual(pick({ q: 'ship', done: 'open' }), []);
  assert.equal(filterActive(NO_FILTER), false);
  assert.equal(filterActive({ ...NO_FILTER, q: '  ' }), false);
  assert.equal(filterActive({ ...NO_FILTER, q: 'x' }), true);
  assert.equal(filterCount({ ...NO_FILTER, q: 'x' }), 0);
  assert.equal(filterCount({ q: '', tags: ['a', 'b'], due: 'late', done: 'open' }), 3);
});

test('mentions in a card', () => {
  assert.deepEqual(mentionsIn('Ask @mnemo and @ana.k to check, then @mnemo again.'), ['mnemo', 'ana.k']);
  assert.deepEqual(mentionsIn('Mail a@b.example on @{2026-01-01} @@{10:30}'), []);
  assert.deepEqual(mentionsIn('`@code` and [[@note]] are not mentions'), []);
});

test('next and previous card', () => {
  const ids = ['a', 'b', 'c'];
  assert.equal(neighbour(ids, 'b', 1), 'c');
  assert.equal(neighbour(ids, 'b', -1), 'a');
  assert.equal(neighbour(ids, 'c', 1), null);
  assert.equal(neighbour(ids, 'a', -1), null);
  assert.equal(neighbour(ids, 'x', 1), null);
});

test('cards due soon on the Boards page', () => {
  assert.equal(dueSoonCount(['2026-03-09', '2026-03-10', '2026-03-13', '2026-03-14', 'x'], TODAY), 2);
  assert.equal(dueSoonCount(undefined, TODAY), 0);
});

const same = (text: string, settings = {}): void => {
  const p = parseCard(text, settings);
  assert.equal(writeCard(p, { ...p.fields }, settings), text, JSON.stringify(text));
  // The panel always sends every list, mentions included: still nothing changes.
  assert.equal(writeCard(p, { ...p.fields, mentions: [...(p.fields.mentions || [])] }, settings), text, JSON.stringify(text));
};

test('a card with mentions nobody changed comes back byte for byte', () => {
  for (const s of [
    'Review the draft @mnemo #writing @{2026-01-12}',
    'Ask @ana.k about [[Atlas]] first',
    'Mail a@b.example, not a mention',
    'Pair with @bob. Then ship @@{09:30} @{2026-02-02}',
    'Title line\nNotes for @mnemo\n- [ ] step one\n- [x] step two',
    'Coloured card @bob ^ab12cd',
  ])
    same(s);
});

test('mentions are a field: kept in place, removed or added at the end of the first line', () => {
  const p = parseCard('Review the draft @mnemo #writing');
  assert.equal(p.fields.text, 'Review the draft');
  assert.deepEqual(p.fields.mentions, ['mnemo']);
  assert.equal(parseCard('No one here').fields.mentions, undefined);
  assert.equal(writeCard(p, { ...p.fields, mentions: [] }), 'Review the draft #writing');
  assert.equal(writeCard(p, { ...p.fields, mentions: ['mnemo', 'ana'] }), 'Review the draft @mnemo #writing @ana');
  assert.equal(writeCard(p, { ...p.fields, text: 'Review the whole draft' }), 'Review the whole draft @mnemo #writing');
  // Left out of an edit, the mentions stay.
  const { mentions: _m, ...rest } = p.fields;
  assert.equal(writeCard(p, { ...rest, tags: [] }), 'Review the draft @mnemo');
  // A date written with the trigger is never a mention.
  assert.equal(parseCard('Ship @{2026-01-01}').fields.mentions, undefined);
});

test('title and notes split and join back unchanged', () => {
  for (const s of ['Title\nfirst note line\n\nsecond paragraph', '[[Only a link]]\nnotes', 'One line']) {
    const p = parseCard(s);
    const nl = p.fields.text.indexOf('\n');
    const head = nl < 0 ? p.fields.text : p.fields.text.slice(0, nl);
    const notes = nl < 0 ? '' : p.fields.text.slice(nl + 1);
    const text = notes.trim() ? `${head}\n${notes}` : head;
    assert.equal(text, p.fields.text);
    assert.equal(writeCard(p, { ...p.fields, text }), s);
  }
});

test('ticking a step changes one character', () => {
  assert.equal(toggleStep('Card\n- [ ] one\n- [ ] two', 1, true), 'Card\n- [ ] one\n- [x] two');
  assert.equal(toggleStep('Card', 0, true), null);
});
