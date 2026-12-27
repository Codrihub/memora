// What a schedule did: one log for all its runs, newest first, in the bubbles of any chat with
// Mnemo but one way. It is apart from the owner's chats, and nothing can be written in it.

import { apiGet } from '../api';
import { closeDrawer, openDrawer } from '../control/ui';
import { attr, esc, useStyles } from '../dom';
import { lang, t } from '../i18n';
import { ts } from '../i18n/server';
import { icon } from '../ui/icons';
import { dateRange, dayOf, periodSecs, type Period } from '../ui/date-range';
import { hourCycle } from '../ui/zone';
import * as A from '../assistant/api';
import { artifactsOf, ChatView } from '../assistant/chat';
import { openUsed, usedIn } from '../assistant/used';

interface Run {
  id: number;
  at: number;
  status: 'running' | 'done' | 'failed' | 'stopped';
  error: string;
  tokens: number;
  session: A.Session | null;
  messages: A.Message[];
}

interface Log {
  runs: Run[];
  more: boolean;
}

const kept = new Map<string, Log>();
/** The period on screen, per schedule. */
const periods = new Map<string, Period>();
const ALL: Period = { from: '', to: '' };
/** The bubbles of each run, drawn once. */
const views = new Map<number, { view: ChatView; of: string }>();

/** The run the owner asked to see: `run` 0 is just the log. */
let wanted: { id: string; run: number } | null = null;
export function seekRun(id: string, run = 0): void {
  wanted = { id, run };
}

export const useLogStyles = (): void => useStyles('schedule-log-css', CSS);

const CSS = `
.sl{display:flex;flex-direction:column;gap:22px}
.sl-top,.sl article,.sl-now{scroll-margin-top:20px}
.sl-d{display:flex;align-items:center;gap:14px;margin:10px 0 0;font-size:13px;font-weight:600;color:var(--fg)}
.sl-d:first-child{margin-top:0}
.sl-d::before,.sl-d::after{content:"";flex:1;height:1px;background:var(--line-strong)}
.sl article+article{padding-top:22px;border-top:1px dashed var(--line-strong)}
.sl-h{display:flex;flex-wrap:wrap;align-items:center;gap:4px 10px;min-height:32px;margin:0 0 12px}
.sl-h b{font-size:14px;font-weight:600;color:var(--fg)}
.sl-h small{font-size:12.5px;color:var(--muted)}
.sl-a{display:flex;gap:4px;margin-inline-start:auto}
.sl-b{display:inline-flex;align-items:center;gap:7px;height:32px;padding:0 10px;border:0;border-radius:9px;background:none;color:var(--text-2,var(--fg));font:inherit;font-size:13px;font-weight:500;font-variant-numeric:tabular-nums;cursor:pointer}
.sl-b:hover{background:var(--hover);color:var(--fg)}
.sl-b:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.sl-b .i{width:16px;height:16px;color:var(--muted)}
.sl-tok{display:flex;flex-direction:column;gap:14px;font-size:13px}
@media (pointer:coarse){.sl-b{height:40px}}
.sl-now{margin:12px 0 0;border:1px solid var(--line-strong);border-radius:14px;background:var(--surface-1);overflow:hidden}
.sl-now>header{display:flex;flex-wrap:wrap;align-items:center;gap:4px 14px;min-height:52px;padding:8px 10px 8px 18px;border-bottom:1px solid var(--line)}
.sl-now>header>b{font-size:14.5px;font-weight:650;color:var(--fg)}
.sl-now .mn-live{flex:0 1 auto;margin:0}
.sl-now .mn-chat.one-way .mn-log.mn-log{box-sizing:border-box;min-height:120px;max-height:min(56vh,540px);padding:16px 18px;overflow-y:auto;overscroll-behavior:contain}
.sl-now .mn-turn .mn-tb{padding:0;border:0;background:none;box-shadow:none}
@media (max-width:760px){.sl-now>header{display:grid;grid-template-columns:minmax(0,1fr) auto;gap:0 8px;padding:8px 8px 8px 16px}.sl-now .mn-live{grid-row:2;margin-inline-start:-6px}.sl-now .sl-a{grid-column:2;grid-row:1/3}.sl-now .mn-chat.one-way .mn-log.mn-log{padding:14px 16px}}
.sl-e{display:flex;gap:9px;margin:0;font-size:13.5px;line-height:1.5}
.sl-e .i{flex:none;width:17px;height:17px;margin-top:1px;color:var(--warn,#d97706)}
.sl-more{align-self:center}
.sl-top{display:flex;align-items:center;justify-content:space-between;gap:12px;margin:32px 0 16px}
.sl-top h2{margin:0;font-size:17px;font-weight:600;letter-spacing:-.01em;color:var(--fg)}
.sl-top .dr{flex:none;font-size:13.5px}
`;

function bubbles(r: Run): ChatView | null {
  if (!r.session) return null;
  const of = `${r.status}:${r.messages.length}`;
  let had = views.get(r.id);
  if (had?.of !== of) {
    const view = had?.view || new ChatView({ oneWay: true, scope: () => 'global' });
    view.showRun(r.session, r.messages, false);
    had = { view, of };
    views.set(r.id, had);
  }
  return had.view;
}

export const localDay = (secs: number): string => dayOf(new Date(secs * 1000));

/** "Today", "Yesterday" or "Friday, December 25": the line over the runs of a day. */
export function dayText(day: string): string {
  const now = new Date();
  if (day === dayOf(now)) return t('Today');
  now.setDate(now.getDate() - 1);
  if (day === dayOf(now)) return t('Yesterday');
  const d = new Date(`${day}T00:00:00`);
  return d.toLocaleDateString(lang(), { weekday: 'long', day: 'numeric', month: 'long', ...(d.getFullYear() === now.getFullYear() ? {} : { year: 'numeric' }) });
}

function runEl(r: Run, limit: number): HTMLElement {
  const words = { running: t('Running now'), done: t('Finished'), failed: t('Failed'), stopped: t('Stopped') }[r.status];
  const box = document.createElement('article');
  box.dataset.run = String(r.id);
  box.innerHTML = `<header class="sl-h"><b>${esc(clock(r.at))}</b><small>${esc(words)}</small>${r.session ? WAYS(artifactsOf(r.messages).length, r.tokens) : ''}</header>`;
  const view = bubbles(r);
  if (view) {
    box.append(view.el);
    wireWays(box, view, r.session!.id, `${dayText(localDay(r.at))} ${clock(r.at)}`, limit);
  }
  // A run that ended before the model was asked has no bubble to say why.
  if (r.error && !r.messages.some((m) => m.role === 'assistant')) box.insertAdjacentHTML('beforeend', `<p class="sl-e">${icon('alert')}<span>${esc(ts(r.error))}</span></p>`);
  return box;
}

/** The two ways into a run: what it used, and where its tokens went. */
const WAYS = (used: number, tokens: number): string =>
  `<span class="sl-a"><button type="button" class="sl-b" data-used aria-label="${attr(t('In this run'))}" title="${attr(t('In this run'))}">${icon('sidebar')}${used || ''}</button><button type="button" class="sl-b" data-tokens title="${attr(t('Token details'))}">${icon('gauge')}<span>${tokens ? t('{n} tokens', { n: A.fmtTokens(tokens) }) : t('Token details')}</span></button></span>`;

/** Wire them: each opens beside the page, and follows a run that is still going. */
function wireWays(box: HTMLElement, view: ChatView, chat: string, sub: string, limit: number): void {
  const open = (title: string, cls: string, html: (r: Awaited<ReturnType<typeof A.getSession>>) => string): void => {
    openDrawer({
      title,
      sub,
      body: `<div class="${cls}"><p>${t('Loading…')}</p></div>`,
      onOpen: (d) => {
        const body = d.querySelector<HTMLElement>(`.${cls}`)!;
        body.onclick = (e) => {
          const at = e.target as HTMLElement;
          const set = at.closest<HTMLButtonElement>('[data-cx]');
          if (set) void view.memoryAction(set, closeDrawer);
          else openUsed(at, view, closeDrawer);
        };
        const read = async (): Promise<void> => {
          try {
            const r = await A.getSession(chat);
            if (!body.isConnected) return;
            const now = html(r);
            if (body.dataset.of !== now) body.innerHTML = now;
            body.dataset.of = now;
            if (r.running) window.setTimeout(() => body.isConnected && void read(), 4000);
          } catch (e) {
            body.innerHTML = `<p>${esc((e as Error).message)}</p>`;
          }
        };
        void read();
      },
    });
  };
  box.querySelector<HTMLElement>('[data-used]')!.onclick = () =>
    open(t('In this run'), 'sl-used', (r) => usedIn(view, artifactsOf(r.messages)).html || `<p class="mnp-art-none">${t('This run used no notes, folders or images.')}</p>`);
  box.querySelector<HTMLElement>('[data-tokens]')!.onclick = () =>
    open(t('Token details'), 'sl-tok', (r) => view.runTokens(r.context, t('Every run starts afresh and stops once it has used {n} tokens.', { n: A.fmtTokens(limit || r.context?.window || 0) })));
}

export const clock = (secs: number): string => new Date(secs * 1000).toLocaleTimeString(lang(), { hour: '2-digit', minute: '2-digit', hourCycle: hourCycle() });

/** The run going on now, in a place of its own: what Mnemo does and writes, as it happens. */
export function showNow(box: HTMLElement, run: { id: number; at: number; session_id: string }, limit: number): void {
  useLogStyles();
  const had = views.get(run.id);
  const view = had?.view || new ChatView({ oneWay: true, scope: () => 'global' });
  views.set(run.id, { view, of: 'now' });
  box.innerHTML = `<section class="sl-now" data-run="${run.id}" aria-label="${attr(t('Running now'))}"><header><b>${t('Running now')}</b>${WAYS(0, 0)}</header></section>`;
  const now = box.firstElementChild as HTMLElement;
  now.querySelector('b')!.after(view.status);
  now.append(view.el);
  wireWays(now, view, run.session_id, clock(run.at), limit);
  // Its chat is there a moment after the run began; the page is told again when it is.
  if (!view.working)
    void A.getSession(run.session_id).then(
      (r) => r.running && !view.working && view.showRun(r.session, [], true),
      () => undefined,
    );
}

/** Fill `box` with the log of schedule `id`, whose runs were `at`; call it again when something
 *  ran. Its heading holds the period to show. */
export function showLog(box: HTMLElement, id: string, at: number[], keeps: string, limit: number): void {
  useLogStyles();
  if (wanted?.id === id) periods.delete(id);
  const period = (): Period => periods.get(id) || ALL;
  /** The log of the period on screen. */
  const key = (): string => `${id} ${period().from} ${period().to}`;
  const url = (before?: number): string => {
    const q = new URLSearchParams();
    const { from, to } = periodSecs(period());
    if (from) q.set('from', String(from));
    if (to) q.set('to', String(to));
    if (before) q.set('before', String(before));
    return `/api/assistant/schedules/${encodeURIComponent(id)}/log?${q}`;
  };
  box.innerHTML = `<div class="sl-top"><h2>${t('What it did')}</h2></div><div></div>`;
  const list = box.lastElementChild as HTMLElement;
  if (at.length)
    box.firstElementChild!.append(
      dateRange(period(), {
        label: t('Period'),
        has: () => new Set(at.map(localDay)),
        onChange: (p) => {
          periods.set(id, p);
          paint();
          void load();
        },
      }),
    );
  const paint = (): void => {
    const got = kept.get(key());
    if (!got) return;
    // The one going on now has a place of its own above.
    const log = { ...got, runs: got.runs.filter((r) => r.status !== 'running') };
    if (!log.runs.length) {
      list.innerHTML = `<p class="ml-none">${at.length ? t('Nothing in this period.') : t('It has not run yet.')}</p>`;
      return;
    }
    const rows = document.createElement('div');
    rows.className = 'sl';
    let day = '';
    for (const r of log.runs) {
      const d = localDay(r.at);
      if (d !== day) {
        const line = document.createElement('h3');
        line.className = 'sl-d';
        line.textContent = dayText(d);
        rows.append(line);
        day = d;
      }
      rows.append(runEl(r, limit));
    }
    if (log.more) {
      const more = document.createElement('button');
      more.type = 'button';
      more.className = 'btn sm sl-more';
      more.textContent = t('Earlier');
      more.onclick = async () => {
        more.disabled = true;
        const k = key();
        try {
          const next = await apiGet<Log>(url(log.runs[log.runs.length - 1].id));
          kept.set(k, { runs: [...got.runs, ...next.runs], more: next.more });
          paint();
        } catch {
          more.disabled = false;
        }
      };
      rows.append(more);
    }
    const note = document.createElement('p');
    note.className = 'sc-keep';
    note.textContent = keeps;
    list.replaceChildren(rows, note);
  };
  const load = async (): Promise<void> => {
    const k = key();
    try {
      const fresh = await apiGet<Log>(url());
      const old = kept.get(k);
      // Older pages the owner opened stay under the fresh one.
      const last = fresh.runs[fresh.runs.length - 1]?.id;
      const below = old && last ? old.runs.filter((r) => r.id < last) : [];
      kept.set(k, { runs: [...fresh.runs, ...below], more: below.length ? old!.more : fresh.more });
      if (box.isConnected && k === key()) paint();
    } catch (e) {
      if (box.isConnected && !kept.has(k)) list.innerHTML = `<p class="ml-none">${esc((e as Error).message)}</p>`;
    }
  };
  /** Bring what was asked for on screen, reading older runs until it is there. */
  const seek = async (): Promise<void> => {
    const w = wanted;
    if (!w || w.id !== id) return;
    const at = (): HTMLElement | null => (w.run ? list.querySelector<HTMLElement>(`[data-run="${w.run}"]`) || document.querySelector<HTMLElement>('.sl-now[data-run="' + w.run + '"]') : (box.firstElementChild as HTMLElement));
    for (let older = list.querySelector<HTMLButtonElement>('.sl-more'); !at() && older; older = list.querySelector<HTMLButtonElement>('.sl-more')) await (older.onclick as unknown as () => Promise<void>)();
    if (!box.isConnected || wanted !== w) return;
    at()?.scrollIntoView({ block: 'start' });
    // The page may be drawn once more as its list comes in; then it is let go.
    window.setTimeout(() => wanted === w && (wanted = null), 1500);
  };
  paint();
  void seek();
  void load().then(seek);
}
