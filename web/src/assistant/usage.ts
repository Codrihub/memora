// Settings, Mnemo, Token use: what Mnemo's requests cost per day and per model, deleted chats
// included.

import { apiGet } from '../api';
import { attr, esc, useStyles } from '../dom';
import { shortDay } from '../format';
import { t, tn } from '../i18n';
import * as A from './api';
import { CHART_CSS, jobLabel } from './context';

interface Report {
  days: (A.Spent & { day: string })[];
  models: (A.Spent & { model: string })[];
  jobs: (A.Spent & { job: string })[];
  total: A.Spent;
  /** About what Mnemo's tools add to each request. */
  tools: { all: number; on_demand: number };
}

const SPANS = [7, 30, 90];
let span = 30;
let report: Report | null = null;

const SERIES: { of: (r: A.Spent) => number; label: string; color: string }[] = [
  { of: (r) => r.input - r.cached, label: t('Sent'), color: 'var(--dv-1)' },
  { of: (r) => r.output, label: t('Written'), color: 'var(--dv-2)' },
  { of: (r) => r.cached, label: t('Sent, read from cache'), color: 'var(--dv-3)' },
];

const CSS = `
.tu{padding:4px 24px 22px;display:flex;flex-direction:column;gap:16px}
.tu-top{display:flex;align-items:center;justify-content:space-between;gap:12px;flex-wrap:wrap}
.tu-top b{font-size:22px;font-weight:650;letter-spacing:-.01em}
.tu-top small{display:block;font-size:12.5px;color:var(--muted)}
.tu-plot{position:relative;display:flex;align-items:flex-end;gap:2px;height:132px;border-bottom:1px solid var(--line-strong)}
.tu-plot button{all:unset;flex:1;min-width:0;height:100%;display:flex;flex-direction:column;justify-content:flex-end;gap:2px;cursor:default}
.tu-plot button i{display:block;width:100%;max-width:26px;margin-inline:auto;background:var(--c)}
.tu-plot button i:first-child{border-radius:4px 4px 0 0}
.tu-plot button:is(:hover,:focus-visible){background:color-mix(in srgb,var(--fg) 6%,transparent)}
.tu-ax{display:flex;justify-content:space-between;margin-top:-10px;font-size:11.5px;color:var(--muted)}
.tu-key{display:flex;flex-wrap:wrap;gap:6px 16px;font-size:12.5px;color:var(--text-2,var(--fg))}
.tu-key span{display:inline-flex;align-items:center;gap:7px}
.tu-key i{width:9px;height:9px;border-radius:3px;background:var(--c)}
.tu-tip{min-height:18px;font-size:12.5px;color:var(--muted);font-variant-numeric:tabular-nums}
.tu-scroll{overflow-x:auto}
.tu table{width:100%;border-collapse:collapse;font-size:13px}
.tu th{text-align:end;font-weight:500;font-size:12px;color:var(--muted);padding:6px 0 6px 14px;white-space:nowrap}
.tu td{text-align:end;padding:9px 0 9px 14px;border-top:1px solid var(--line);font-variant-numeric:tabular-nums;white-space:nowrap}
.tu :is(th,td):first-child{text-align:start;padding-inline-start:0;white-space:normal;overflow-wrap:anywhere}
.tu-none{margin:0;font-size:13px;color:var(--muted)}
@media (max-width:760px){.tu{padding-inline:16px}.tu :is(th,td){padding-inline-start:9px}}
`;

export function usageCard(): string {
  return `<div class="st-card" id="mnsUse"><div class="st-ch"><h3>${t('Token use')}</h3><p>${t('Everything {mnemo} sent to and got from your providers, chats you deleted included.', { mnemo: A.MNEMO })}</p></div><div class="tu" data-tu></div></div>`;
}

const total = (r: A.Spent): number => r.input + r.output;

function line(r: A.Spent): string {
  return SERIES.map((s) => `${s.label} ${A.fmtTokens(s.of(r))}`).join(' · ');
}

function table(head: string, rows: { name: string; r: A.Spent }[]): string {
  return `<div class="tu-scroll"><table><thead><tr><th>${esc(head)}</th><th>${t('Requests')}</th><th>${t('Sent')}</th><th>${t('From cache')}</th><th>${t('Written')}</th></tr></thead><tbody>${rows
    .map(({ name, r }) => `<tr><td>${esc(name)}</td><td>${r.requests}</td><td>${A.fmtTokens(r.input)}</td><td>${A.fmtTokens(r.cached)}</td><td>${A.fmtTokens(r.output)}</td></tr>`)
    .join('')}</tbody></table></div>`;
}

function bodyHTML(r: Report): string {
  const seg = `<div class="mns-tseg" role="radiogroup" aria-label="${t('Period')}">${SPANS.map(
    (n) => `<button type="button" role="radio" data-span="${n}" aria-checked="${n === span}">${tn(n, '{n} day', '{n} days')}</button>`,
  ).join('')}</div>`;
  const top = `<div class="tu-top"><span><b>${A.fmtTokens(total(r.total))}</b><small>${tn(r.total.requests, '{n} request', '{n} requests')}</small></span>${seg}</div>`;
  if (!r.total.requests) return `${top}<p class="tu-none">${t('Nothing in this period.')}</p>`;
  const most = Math.max(...r.days.map(total), 1);
  const bars = r.days
    .map((d) => {
      const parts = SERIES.map((s) => ({ c: s.color, h: (s.of(d) / most) * 100 })).filter((p) => p.h > 0);
      return `<button type="button" data-day="${attr(d.day)}" aria-label="${attr(`${shortDay(d.day)}: ${line(d)}`)}">${parts.map((p) => `<i style="--c:${p.c};height:${p.h.toFixed(2)}%"></i>`).join('')}</button>`;
    })
    .join('');
  return `${top}
    <div class="tu-plot">${bars}</div>
    <div class="tu-ax"><span>${esc(shortDay(r.days[0].day))}</span><span>${t('Today')}</span></div>
    <div class="tu-key">${SERIES.map((s) => `<span><i style="--c:${s.color}"></i>${s.label}</span>`).join('')}</div>
    <div class="tu-tip" aria-live="polite">${t('Point at a day to see its numbers.')}</div>
    ${table(t('Model'), r.models.map((m) => ({ name: m.model.split('/').slice(1).join('/') || m.model, r: m })))}
    ${table(t('For'), r.jobs.map((j) => ({ name: jobLabel(j.job), r: j })))}`;
}

function paint(host: HTMLElement, r: Report): void {
  host.innerHTML = bodyHTML(r);
  const tip = host.querySelector<HTMLElement>('.tu-tip');
  host.querySelectorAll<HTMLElement>('[data-day]').forEach((b) => {
    const show = (): void => {
      const d = r.days.find((x) => x.day === b.dataset.day);
      if (d && tip) tip.textContent = `${shortDay(d.day)}: ${line(d)}`;
    };
    b.onpointerenter = show;
    b.onfocus = show;
    b.onclick = show;
  });
  host.querySelectorAll<HTMLElement>('[data-span]').forEach((b) => {
    b.onclick = () => {
      span = Number(b.dataset.span);
      void load(host);
    };
  });
}

async function load(host: HTMLElement): Promise<Report | null> {
  try {
    report = await apiGet<Report>(`/api/assistant/usage?days=${span}`);
    paint(host, report);
  } catch (e) {
    host.innerHTML = `<p class="tu-none">${esc((e as Error).message)}</p>`;
  }
  return report;
}

/** Fill the card, and tell what the tools cost once it is known. */
export function wireUsage(box: HTMLElement, tools: (cost: Report['tools']) => void): void {
  useStyles('dv-css', CHART_CSS);
  useStyles('tu-css', CSS);
  const host = box.querySelector<HTMLElement>('[data-tu]');
  if (!host) return;
  if (report) {
    paint(host, report);
    tools(report.tools);
    return;
  }
  void load(host).then((r) => r && tools(r.tools));
}

/** Read the numbers again the next time the card shows. */
export const forgetUsage = (): void => {
  report = null;
};
