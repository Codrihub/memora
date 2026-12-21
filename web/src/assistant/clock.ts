// How long a reply has been at work. The server stamps every event of a running reply with
// `run_ms` (its time since the reply began) and opens each stream with how long the reply has
// been going, so a view that comes back to a reply (another chat, another page, a reload)
// counts from the reply's real start, not from the moment it came back.

/** Where a reply began on this page's clock (`performance.now()`): the server said it had
 *  been running `elapsed` ms when that was heard at `now`. */
export function runStart(now: number, elapsed: unknown): number {
  return typeof elapsed === 'number' && Number.isFinite(elapsed) && elapsed > 0 ? now - elapsed : now;
}

/** When an event happened on this page's clock: the reply's start plus the event's `run_ms`;
 *  `now` when either is unknown. Never later than `now`. */
export function eventTime(start: number | null, runMs: unknown, now: number): number {
  if (start === null || typeof runMs !== 'number' || !Number.isFinite(runMs) || runMs < 0) return now;
  return Math.min(now, start + runMs);
}

/** The time a stored reply took, from its answers' `took_ms` (the time since its reply
 *  began): the last of each reply, added up when one turn holds several (sent on after a
 *  steer). 0 when none is known (chats from before it was kept). */
export function turnTook(values: unknown[]): number {
  let total = 0;
  let run = 0;
  for (const v of values) {
    if (typeof v !== 'number' || !Number.isFinite(v) || v < 0) continue;
    // A smaller time than the last one: a new reply began.
    if (v < run) total += run;
    run = v;
  }
  return Math.round(total + run);
}

/** A running time in a few characters: 7s, then 2m 05s. */
export function fmtSecs(ms: number): string {
  const n = Math.max(0, Math.floor(ms / 1000));
  return n < 60 ? `${n}s` : `${Math.floor(n / 60)}m ${String(n % 60).padStart(2, '0')}s`;
}
