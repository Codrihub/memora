// What the AIs did, told in sittings: a stretch of work by one AI without a long pause.
// DOM-free, so it can be tested; what an action means is passed in by the caller.

import type { ActivityItem } from '../control/feed';

/** How an action counts: it changed notes, only looked, or did not work. */
export type Weight = 'change' | 'look' | 'problem';

export interface Sitting {
  /** Names the sitting while it grows: its AI and its first action. */
  id: string;
  who: string;
  /** The key id, when the log has it (two keys may share a name). */
  kid: string | null;
  /** Newest first, as in the log. */
  items: ActivityItem[];
  from: number;
  to: number;
  running: boolean;
  /** Notes it changed, latest first, under the path each has now. */
  changed: string[];
  /** Notes it opened and did not change. */
  read: string[];
  problems: number;
}

/** A longer pause than this starts a new sitting. */
export const PAUSE = 15 * 60;

export const dayStart = (ts: number): number => {
  const d = new Date(ts * 1000);
  d.setHours(0, 0, 0, 0);
  return d.getTime() / 1000;
};

/** The start of the day `n` days before (or after) the one `day` starts. */
export function shiftDay(day: number, n: number): number {
  const d = new Date(day * 1000);
  d.setDate(d.getDate() + n);
  return d.getTime() / 1000;
}

const kidOf = (it: ActivityItem): string | null => (typeof it.raw.actor_id === 'string' && it.raw.actor_id ? it.raw.actor_id : null);

/** Sittings of `rows` (newest first), the latest one first. A sitting never crosses midnight. */
export function sittingsOf(rows: ActivityItem[], weigh: (it: ActivityItem) => Weight): Sitting[] {
  const out: Sitting[] = [];
  const last = new Map<string, Sitting>();
  for (const it of rows) {
    const kid = kidOf(it);
    const key = kid || 'name:' + it.actor;
    let s = last.get(key);
    if (!s || s.from - it.ts > PAUSE || dayStart(it.ts) !== dayStart(s.from)) {
      s = { id: '', who: it.actor, kid, items: [], from: it.ts, to: it.ts, running: false, changed: [], read: [], problems: 0 };
      last.set(key, s);
      out.push(s);
    }
    s.items.push(it);
    s.from = Math.min(s.from, it.ts);
    s.to = Math.max(s.to, it.ts);
    if (it.running) s.running = true;
    const w = weigh(it);
    if (w === 'problem') s.problems++;
    // A move carries both paths: the note is known by the one it has now.
    else if (w === 'change') {
      const p = it.paths[it.paths.length - 1];
      if (p && !s.changed.includes(p)) s.changed.push(p);
    } else if (it.action === 'read_memory' && it.paths[0] && !s.read.includes(it.paths[0])) s.read.push(it.paths[0]);
  }
  for (const s of out) {
    s.id = `${s.kid || s.who}@${Math.round(s.from)}`;
    s.read = s.read.filter((p) => !s.changed.includes(p));
  }
  return out.sort((a, b) => b.to - a.to);
}

/** Whether a sitting changed anything (a change may name no note, as with a pin). */
export const didChange = (s: Sitting, weigh: (it: ActivityItem) => Weight): boolean => s.items.some((x) => weigh(x) === 'change');

/** Where a sitting lies on its day, 0 to 1 from midnight to midnight. */
export function placeOf(s: Pick<Sitting, 'from' | 'to'>, day = dayStart(s.from)): { left: number; width: number } {
  const len = shiftDay(day, 1) - day;
  const left = Math.max(0, Math.min(1, (s.from - day) / len));
  return { left, width: Math.max(0, Math.min(1 - left, (s.to - s.from) / len)) };
}

/** The days a window covers, oldest first, at most `max` of the latest ones. */
export function daysOf(since: number, until: number, max: number): number[] {
  const out: number[] = [];
  for (let d = dayStart(until); d + 86_400 > since && out.length < max; d = shiftDay(d, -1)) {
    if (shiftDay(d, 1) <= since) break;
    out.unshift(d);
  }
  return out;
}
