// The small facts a board shows about its cards, worked out without the page: how a due date stands
// against today, checklist progress, whether a card passes the board's filter, who a card mentions,
// the next or previous card, and the counts of the Boards page. Pure (no DOM, no translations), so it
// runs under `node --test` (web/scripts/board-model.test.ts).

import { mend, plain } from '../sift';
import { dayOf, todayISO } from './due';

/** How close a due date is: past, today, within the next few days, or later. */
export type DueState = 'late' | 'today' | 'soon' | 'later';

export interface DueInfo {
  /** The day, `YYYY-MM-DD`. */
  day: string;
  state: DueState;
  /** Whole days from today (negative: overdue). */
  days: number;
}

/** Days from `from` to `to`, both `YYYY-MM-DD` (calendar days, so no time zone or DST shifts). */
export function daysBetween(from: string, to: string): number {
  const ms = (s: string): number => Date.UTC(Number(s.slice(0, 4)), Number(s.slice(5, 7)) - 1, Number(s.slice(8, 10)));
  return Math.round((ms(to) - ms(from)) / 86_400_000);
}

/** A due date against today: late, today, soon (within `soonDays`) or later. Null for no date. */
export function dueInfo(day: string | null | undefined, today: string = todayISO(), soonDays = 3): DueInfo | null {
  const d = day ? dayOf(day) : null;
  if (!d) return null;
  const days = daysBetween(today, d);
  const state: DueState = days < 0 ? 'late' : days === 0 ? 'today' : days <= soonDays ? 'soon' : 'later';
  return { day: d, state, days };
}

/** A word for a date near today ('yesterday', 'today', 'tomorrow'), or null for any other day. */
export function nearWord(info: DueInfo | null): 'yesterday' | 'today' | 'tomorrow' | null {
  if (!info) return null;
  return info.days === -1 ? 'yesterday' : info.days === 0 ? 'today' : info.days === 1 ? 'tomorrow' : null;
}

/** The fields of a card this module reads (a board card from /api/kanban fits). */
export interface CardLike {
  text: string;
  checked: boolean;
  tags: string[];
  dates: string[];
  checklist?: { done: boolean }[] | null;
  /** The server's parse of the card with the board's own date format (date as `YYYY-MM-DD`). */
  fields?: { date?: string | null } | null;
}

/** A card's due day: the date in its fields, else its earliest `YYYY-MM-DD` date. '' for none. */
export function cardDue(c: Pick<CardLike, 'dates' | 'fields'>): string {
  const f = c.fields?.date ? dayOf(c.fields.date) : null;
  if (f) return f;
  return (
    (c.dates || [])
      .map((d) => dayOf(d))
      .filter((d): d is string => !!d)
      .sort()[0] || ''
  );
}

export interface Progress {
  done: number;
  total: number;
  /** 0 to 100, rounded. */
  pct: number;
}

export function progress(done: number, total: number): Progress {
  const t = Math.max(0, total);
  const d = Math.max(0, Math.min(done, t));
  return { done: d, total: t, pct: t ? Math.round((d / t) * 100) : 0 };
}

/** Steps ticked of all steps. */
export function checklistProgress(steps: { done: boolean }[] | null | undefined): Progress {
  const list = steps || [];
  return progress(list.filter((s) => s.done).length, list.length);
}

// ── the board filter ────────────────────────────────────────────────────────────────────────────

export type DueFilter = 'any' | 'late' | 'today' | 'week' | 'none';
export type DoneFilter = 'all' | 'open' | 'done';

export interface CardFilter {
  /** Words to find in the card's text or tags. */
  q: string;
  /** Cards with any of these tags (none: every card). */
  tags: string[];
  due: DueFilter;
  done: DoneFilter;
}

export const NO_FILTER: CardFilter = { q: '', tags: [], due: 'any', done: 'all' };

/** How many choices of the filter menu are on (the search box not counted). */
export function filterCount(f: CardFilter): number {
  return (f.tags.length ? 1 : 0) + (f.due !== 'any' ? 1 : 0) + (f.done !== 'all' ? 1 : 0);
}

/** Whether the filter hides anything at all. */
export function filterActive(f: CardFilter): boolean {
  return !!f.q.trim() || filterCount(f) > 0;
}

/** Whether a card passes the filter. Every word of the search must be in the card's text or tags. */
export function cardMatches(c: CardLike, f: CardFilter, today: string = todayISO()): boolean {
  if (f.done === 'open' && c.checked) return false;
  if (f.done === 'done' && !c.checked) return false;
  if (f.tags.length) {
    const have = new Set(c.tags.map((x) => x.toLowerCase()));
    if (!f.tags.some((x) => have.has(x.toLowerCase()))) return false;
  }
  if (f.due !== 'any') {
    const info = dueInfo(cardDue(c), today);
    if (f.due === 'none') {
      if (info) return false;
    } else if (!info) return false;
    else if (f.due === 'late' && (info.state !== 'late' || c.checked)) return false;
    else if (f.due === 'today' && info.days !== 0) return false;
    else if (f.due === 'week' && (info.days < 0 || info.days > 7)) return false;
  }
  const words = plain(f.q).split(' ').filter(Boolean);
  const hay = words.length ? cardText(c) : '';
  return words.every((w) => hay.includes(w));
}

const cardText = (c: CardLike): string => plain(c.text + ' ' + c.tags.map((x) => '#' + x).join(' '));

/** The filter as it is meant: when no card has the words, those that are spelled close. */
export function meantFilter(f: CardFilter, cards: CardLike[]): CardFilter {
  const words = plain(f.q).split(' ').filter(Boolean);
  if (!words.length) return f;
  const texts = cards.map(cardText);
  return texts.some((x) => words.every((w) => x.includes(w))) ? f : { ...f, q: mend(f.q, texts).join(' ') };
}

// ── mentions, neighbours, board counts ──────────────────────────────────────────────────────────

/** `@name` mentions in a card's text (not inside code, links, e-mail addresses or `@{date}`), each once. */
export function mentionsIn(text: string): string[] {
  const plain = text.replace(/`[^`\n]*`/g, ' ').replace(/\[\[[^\]\n]*\]\]/g, ' ');
  const out: string[] = [];
  const re = /(^|\s)@([\p{L}\p{N}_](?:[\p{L}\p{N}_.-]*[\p{L}\p{N}_])?)/gu;
  for (let m = re.exec(plain); m; m = re.exec(plain)) if (!out.includes(m[2])) out.push(m[2]);
  return out;
}

/** The card after (`dir` 1) or before (-1) `id` in `ids`, or null at either end. */
export function neighbour(ids: string[], id: string, dir: 1 | -1): string | null {
  const i = ids.indexOf(id);
  if (i < 0) return null;
  return ids[i + dir] ?? null;
}

/** Open cards due today or in the next `days` days (overdue ones are counted on their own). */
export function dueSoonCount(due: string[] | null | undefined, today: string = todayISO(), days = 3): number {
  let n = 0;
  for (const d of due || []) {
    const info = dueInfo(d, today, days);
    if (info && (info.state === 'today' || info.state === 'soon')) n++;
  }
  return n;
}
