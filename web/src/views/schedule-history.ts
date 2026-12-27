// Every run of every schedule, newest first, under the day it ran: the History tab of Schedules.
// A line opens that run in the log of its schedule.

import { workingHTML } from '../assistant/mascot';
import { attr, esc, useStyles } from '../dom';
import { t } from '../i18n';
import { ts } from '../i18n/server';
import * as A from '../assistant/api';
import { dateRange, type Period } from '../ui/date-range';
import { icon } from '../ui/icons';
import { createSelect } from '../ui/select';
import { clock, dayText, localDay, useLogStyles } from './schedule-log';

export interface PastRun {
  id: number;
  at: number;
  status: 'running' | 'done' | 'failed' | 'stopped';
  error: string;
  tokens: number;
}

interface Row {
  run: PastRun;
  id: string;
  name: string;
}

/** What the history is narrowed to, kept while the app is open. */
let only = '';
let period: Period = { from: '', to: '' };

const CSS = `
.sh-bar{display:flex;flex-wrap:wrap;align-items:center;justify-content:flex-end;gap:10px;margin:0 0 6px}
.sh-bar .dr{font-size:13.5px}
.sh .sl-d{margin:22px 0 10px}
.sh .sl-d:first-child{margin-top:8px}
.sh-r{position:relative;display:grid;grid-template-columns:76px minmax(0,1fr) 110px 100px 16px;align-items:center;gap:4px 16px;min-height:54px;padding:10px 16px}
.sh-r:hover{background:var(--hover)}
.sh-r a{min-width:0;text-decoration:none;color:var(--fg)}
.sh-r a::after{content:"";position:absolute;inset:0}
.sh-r a:focus-visible{outline:none}
.sh-r:has(a:focus-visible){outline:2px solid var(--accent);outline-offset:-2px}
.sh-r b{display:block;font-size:14.5px;font-weight:560;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.sh-r a small{display:block;margin-top:2px;font-size:13px;line-height:1.45;color:var(--muted);overflow-wrap:anywhere}
.sh-r :is(time,.sh-s,.sh-k){font-size:13px;color:var(--muted);font-variant-numeric:tabular-nums}
.sh-s{display:inline-flex;align-items:center;gap:7px}
.sh-s.bad{color:var(--warn,#d97706)}
.sh-s .mn-spin{flex:none}
.sh-k{text-align:end}
.sh-r .i{width:16px;height:16px;color:var(--muted)}
[dir=rtl] .sh-r .i{transform:scaleX(-1)}
@container (max-width:620px){
  .sh-r{grid-template-columns:auto auto minmax(0,1fr) 16px;gap:4px 12px;padding:13px 14px}
  .sh-r a{grid-area:1/1/2/4}.sh-r time{grid-area:2/1}.sh-s{grid-area:2/2}.sh-k{grid-area:2/3;text-align:start}.sh-r .i{grid-area:1/4/3/5}
}
`;

function rowHTML({ run: r, id, name }: Row, href: (id: string) => string): string {
  const words = { running: t('Running now'), done: t('Finished'), failed: t('Failed'), stopped: t('Stopped') }[r.status];
  return `<li class="sh-r"><time>${esc(clock(r.at))}</time><a href="${attr(href(id))}" data-of="${attr(id)}" data-id="${r.id}"><b dir="auto">${esc(name)}</b>${r.error ? `<small>${esc(ts(r.error))}</small>` : ''}</a><span class="sh-s${
    r.status === 'failed' || r.status === 'stopped' ? ' bad' : ''
  }">${r.status === 'running' ? workingHTML() : ''}${words}</span><span class="sh-k">${r.tokens ? t('{n} tokens', { n: A.fmtTokens(r.tokens) }) : ''}</span>${icon('chev-right')}</li>`;
}

/** Fill `box`; `open` shows one run of a schedule. */
export function showHistory(box: HTMLElement, schedules: { id: string; name: string; runs: PastRun[] }[], keeps: string, href: (id: string) => string, open: (id: string, run: number) => void): void {
  useLogStyles();
  useStyles('schedule-history-css', CSS);
  if (!schedules.some((s) => s.id === only)) only = '';
  const all: Row[] = schedules.flatMap((s) => s.runs.map((run) => ({ run, id: s.id, name: s.name }))).sort((a, b) => b.run.at - a.run.at || b.run.id - a.run.id);
  if (!all.length) {
    box.innerHTML = `<p class="ml-none">${t('Nothing yet')}</p>`;
    return;
  }
  box.innerHTML = `<div class="sh-bar"></div><div class="sh"></div><p class="sc-keep">${esc(keeps)}</p>`;
  const bar = box.firstElementChild as HTMLElement;
  const list = box.querySelector<HTMLElement>('.sh')!;
  const paint = (): void => {
    const rows = all.filter((r) => {
      const day = localDay(r.run.at);
      return (!only || r.id === only) && (!period.from || day >= period.from) && (!period.to || day <= period.to);
    });
    const days = new Map<string, Row[]>();
    for (const r of rows) days.set(localDay(r.run.at), [...(days.get(localDay(r.run.at)) || []), r]);
    list.innerHTML = [...days].map(([day, of]) => `<h3 class="sl-d">${esc(dayText(day))}</h3><ul class="ml">${of.map((r) => rowHTML(r, href)).join('')}</ul>`).join('') || `<p class="ml-none">${t('Nothing in this period.')}</p>`;
  };
  if (schedules.length > 1)
    bar.append(
      createSelect({
        options: [{ value: '', label: t('All schedules') }, ...schedules.map((s) => ({ value: s.id, label: s.name }))],
        value: only,
        label: t('Schedules'),
        searchable: schedules.length > 8,
        minWidth: 180,
        onChange: (v) => {
          only = v;
          paint();
        },
      }).el,
    );
  bar.append(
    dateRange(period, {
      label: t('Period'),
      has: () => new Set(all.map((r) => localDay(r.run.at))),
      onChange: (p) => {
        period = p;
        paint();
      },
    }),
  );
  list.onclick = (e) => {
    const a = (e.target as HTMLElement).closest<HTMLElement>('a[data-of]');
    if (!a || e.metaKey || e.ctrlKey || e.shiftKey) return;
    e.preventDefault();
    open(a.dataset.of!, Number(a.dataset.id));
  };
  paint();
}
