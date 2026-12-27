// Settings, Mnemo, Token use: what Mnemo's requests cost per day and per model, deleted chats
// included.

import { apiGet } from '../api';
import { attr, el, esc, useStyles } from '../dom';
import { shortDay } from '../format';
import { lang, t, tn } from '../i18n';
import * as A from './api';
import { CHART_CSS, jobLabel } from './context';

interface Report {
  days: (A.Spent & { day: string; models?: { model: string; tokens: number }[] })[];
  models: (A.Spent & { model: string })[];
  jobs: (A.Spent & { job: string })[];
  total: A.Spent;
  /** About what Mnemo's tools add to each request. */
  tools: { all: number; on_demand: number };
}

/** Days back, today included; 0 is everything there is. */
const SPANS = [1, 7, 30, 90, 0];
let span = 30;
/** One line per model whoever serves it, or per provider account with its models. */
let by: 'model' | 'provider' = 'model';
/** Models named in the box over a bar. */
const TIP_MODELS = 3;
/** More days than this are drawn as months. */
const DAYS_DRAWN = 92;
let state: A.MnemoState | null = null;
let report: Report | null = null;

const SERIES: { of: (r: A.Spent) => number; label: string; color: string; cache?: boolean }[] = [
  { of: (r) => r.input - r.cached, label: t('Sent'), color: 'var(--dv-1)' },
  { of: (r) => r.output, label: t('Written'), color: 'var(--dv-2)' },
  { of: (r) => r.cached, label: t('Sent, read from cache'), color: 'var(--dv-3)', cache: true },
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
.tu-plot button{border-radius:5px 5px 0 0}
.tu-plot button.on{background:color-mix(in srgb,var(--fg) 8%,transparent)}
.tu-plot:has(.on) button:not(.on) i{opacity:.45}
.tu-plot button i{transition:opacity .12s}
.tu-ax{display:flex;justify-content:space-between;margin-top:-10px;font-size:11.5px;color:var(--muted)}
.tu-key{display:flex;flex-wrap:wrap;gap:6px 16px;font-size:12.5px;color:var(--text-2,var(--fg))}
.tu-key span{display:inline-flex;align-items:center;gap:7px}
.tu-key i{width:9px;height:9px;border-radius:3px;background:var(--c)}
.tu-tip{position:absolute;z-index:5;transform:translateX(-50%);width:max-content;min-width:190px;max-width:min(280px,100%);padding:11px 13px;border-radius:12px;background:var(--surface-1);
  border:1px solid var(--line-strong);box-shadow:0 10px 28px -10px rgba(0,0,0,.45);font-size:12.5px;line-height:1.45;color:var(--text-2,var(--fg));font-variant-numeric:tabular-nums;pointer-events:none}
.tu-tip[hidden]{display:none}
.tu-tip::after{content:"";position:absolute;bottom:-5px;left:clamp(12px,var(--at,50%),calc(100% - 12px));width:8px;height:8px;margin-left:-4px;transform:rotate(45deg);background:inherit;border:solid var(--line-strong);border-width:0 1px 1px 0}
.tu-tip>b{display:block;font-size:13px;font-weight:600;color:var(--fg)}
.tu-tip p{margin:1px 0 0;color:var(--muted)}
.tu-tip p strong{font-weight:600;color:var(--fg)}
.tu-tip ul{list-style:none;margin:8px 0 0;padding:8px 0 0;border-top:1px solid var(--line)}
.tu-tip li{display:flex;align-items:center;gap:8px;min-height:21px}
.tu-tip li i{flex:none;width:9px;height:9px;border-radius:3px;background:var(--c)}
.tu-tip li span{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.tu-tip li em{flex:none;font-style:normal;font-weight:560;color:var(--fg)}
.tu-scroll{overflow-x:auto}
.tu table{width:100%;border-collapse:collapse;font-size:13px}
.tu th{text-align:end;font-weight:500;font-size:12px;color:var(--muted);padding:6px 0 6px 14px;white-space:nowrap}
.tu td{text-align:end;padding:9px 0 9px 14px;border-top:1px solid var(--line);font-variant-numeric:tabular-nums;white-space:nowrap}
.tu :is(th,td):first-child{text-align:start;padding-inline-start:0;white-space:normal;overflow-wrap:anywhere}
.tu-none{margin:0;font-size:13px;color:var(--muted)}
.tu-key b{font-weight:600;font-variant-numeric:tabular-nums;color:var(--fg)}
.tu-by{margin:6px 0 -8px}
.tu tr.sum td{padding-top:14px;font-weight:600;color:var(--fg)}
@media (max-width:760px){.tu-top .mns-tseg{width:100%}.tu-top .mns-tseg button{flex:1 1 auto;padding:0 5px}.tu{padding-inline:16px}.tu :is(th,td){padding-inline-start:9px}}
`;

export function usageCard(): string {
  return `<div class="st-card" id="mnsUse"><div class="st-ch"><h3>${t('Token use')}</h3><p>${t('Everything {mnemo} sent to and got from your providers, chats you deleted included.', { mnemo: A.MNEMO })}</p></div><div class="tu" data-tu></div></div>`;
}

const total = (r: A.Spent): number => r.input + r.output;

function line(r: A.Spent): string {
  return SERIES.map((s) => `${s.label} ${A.fmtTokens(s.of(r))}`).join(' · ');
}

interface Row {
  name: string;
  r: A.Spent;
  /** The line of a whole provider, over its models. */
  sum?: boolean;
}

const add = (rows: A.Spent[]): A.Spent =>
  rows.reduce<A.Spent>((a, r) => ({ requests: a.requests + r.requests, input: a.input + r.input, cached: a.cached + r.cached, told: a.told + r.told, output: a.output + r.output, thinking: a.thinking + r.thinking }), {
    requests: 0,
    input: 0,
    cached: 0,
    told: 0,
    output: 0,
    thinking: 0,
  });

const groupBy = <T>(rows: T[], key: (r: T) => string): [string, T[]][] => {
  const m = new Map<string, T[]>();
  for (const r of rows) m.set(key(r), [...(m.get(key(r)) || []), r]);
  return [...m];
};

/** The models of a report, `provider/model` in it, as the lines of the table. */
function modelRows(models: Report['models']): Row[] {
  const nameOf = (key: string): string => key.split('/').slice(1).join('/') || key;
  const most = (a: Row, b: Row): number => total(b.r) - total(a.r);
  if (by === 'model')
    return groupBy(models, (m) => nameOf(m.model))
      .map(([name, rs]) => ({ name, r: add(rs) }))
      .sort(most);
  return groupBy(models, (m) => m.model.split('/')[0])
    .map(([id, rs]) => ({ head: { name: A.providerLabel(state, id), r: add(rs), sum: true }, rs }))
    .sort((a, b) => most(a.head, b.head))
    .flatMap(({ head, rs }) => [head, ...rs.map((m) => ({ name: nameOf(m.model), r: m })).sort(most)]);
}

/** The bars: a day each, or a month each over a long time. */
interface Column {
  label: string;
  /** The label in full, for the box over the bar. */
  title: string;
  r: A.Spent;
  /** Tokens by the model's name, the largest first. */
  models: [string, number][];
}

function columns(days: Report['days']): Column[] {
  const models = (ds: Report['days']): [string, number][] =>
    groupBy(
      ds.flatMap((d) => d.models || []),
      (m) => m.model.split('/').slice(1).join('/') || m.model,
    )
      .map(([name, ms]): [string, number] => [name, ms.reduce((n, m) => n + m.tokens, 0)])
      .sort((a, b) => b[1] - a[1]);
  if (days.length <= DAYS_DRAWN)
    return days.map((d) => ({
      label: shortDay(d.day),
      title: new Date(`${d.day}T00:00:00`).toLocaleDateString(lang(), { weekday: 'long', day: 'numeric', month: 'long' }),
      r: d,
      models: models([d]),
    }));
  return groupBy(days, (d) => d.day.slice(0, 7)).map(([m, ds]) => {
    const name = (month: 'short' | 'long'): string => new Date(`${m}-01T00:00:00`).toLocaleDateString(lang(), { month, year: 'numeric' });
    return { label: name('short'), title: name('long'), r: add(ds), models: models(ds) };
  });
}

/** What came from the cache, or a dash when no provider said. */
const fromCache = (r: A.Spent): string => (r.told ? A.fmtTokens(r.cached) : '–');

/** The numbers of one bar. */
function tipHTML(c: Column): string {
  const head = `<b>${esc(c.title)}</b>`;
  if (!c.r.requests) return `${head}<p>${t('Nothing sent')}</p>`;
  const more = c.models.length - TIP_MODELS;
  return `${head}<p><strong>${A.fmtTokens(total(c.r))}</strong> ${t('tokens')} · ${tn(c.r.requests, '{n} request', '{n} requests')}</p>
    <ul>${SERIES.map((s) => `<li><i style="--c:${s.color}"></i><span>${s.label}</span><em>${s.cache ? fromCache(c.r) : A.fmtTokens(s.of(c.r))}</em></li>`).join('')}</ul>${
      c.models.length
        ? `<ul class="m">${c.models
            .slice(0, TIP_MODELS)
            .map(([name, n]) => `<li><span>${esc(name)}</span><em>${A.fmtTokens(n)}</em></li>`)
            .join('')}${more > 0 ? `<li><span>${tn(more, '{n} more model', '{n} more models')}</span></li>` : ''}</ul>`
        : ''
    }`;
}

function table(head: string, rows: Row[]): string {
  return `<div class="tu-scroll"><table><thead><tr><th>${esc(head)}</th><th>${t('Requests')}</th><th>${t('Sent')}</th><th>${t('From cache')}</th><th>${t('Written')}</th></tr></thead><tbody>${rows
    .map(({ name, r, sum }) => `<tr${sum ? ' class="sum"' : ''}><td>${esc(name)}</td><td>${r.requests}</td><td>${A.fmtTokens(r.input)}</td><td>${fromCache(r)}</td><td>${A.fmtTokens(r.output)}</td></tr>`)
    .join('')}</tbody></table></div>`;
}

function bodyHTML(r: Report): string {
  const words = (n: number): string => (n === 1 ? t('Today') : n ? tn(n, '{n} day', '{n} days') : t('All time'));
  const seg = `<div class="mns-tseg" role="radiogroup" aria-label="${t('Period')}">${SPANS.map((n) => `<button type="button" role="radio" data-span="${n}" aria-checked="${n === span}">${words(n)}</button>`).join('')}</div>`;
  const top = `<div class="tu-top"><span><b>${A.fmtTokens(total(r.total))}</b><small>${tn(r.total.requests, '{n} request', '{n} requests')}</small></span>${seg}</div>`;
  if (!r.total.requests) return `${top}<p class="tu-none">${t('Nothing in this period.')}</p>`;
  const cols = columns(r.days);
  const most = Math.max(...cols.map((c) => total(c.r)), 1);
  const bars = cols
    .map((c, i) => {
      const parts = SERIES.map((s) => ({ c: s.color, h: (s.of(c.r) / most) * 100 })).filter((p) => p.h > 0);
      return `<button type="button" data-col="${i}" aria-label="${attr(`${c.label}: ${line(c.r)}`)}">${parts.map((p) => `<i style="--c:${p.c};height:${p.h.toFixed(2)}%"></i>`).join('')}</button>`;
    })
    .join('');
  const key = (value = false): string =>
    `<div class="tu-key">${SERIES.map((s) => `<span><i style="--c:${s.color}"></i>${s.label}${value ? ` <b>${s.cache ? fromCache(r.total) : A.fmtTokens(s.of(r.total))}</b>` : ''}</span>`).join('')}</div>`;
  // One day is one bar, which says nothing: its numbers do.
  const plot =
    cols.length < 2
      ? key(true)
      : `<div class="tu-plot">${bars}</div>
    <div class="tu-ax"><span>${esc(cols[0].label)}</span><span>${r.days.length > DAYS_DRAWN ? esc(cols[cols.length - 1].label) : t('Today')}</span></div>
    ${key()}`;
  const how = (v: typeof by, label: string): string => `<button type="button" role="radio" data-by="${v}" aria-checked="${v === by}">${label}</button>`;
  return `${top}
    ${plot}
    <div class="mns-tseg tu-by" role="radiogroup" aria-label="${t('Models')}">${how('model', t('By model'))}${how('provider', t('By provider'))}</div>
    ${table(by === 'model' ? t('Model') : t('Provider'), modelRows(r.models))}
    ${table(t('For'), r.jobs.map((j) => ({ name: jobLabel(j.job), r: j })))}${
      r.models.some((m) => !m.told) ? `<p class="tu-none">${t('A dash under From cache means the provider does not say how much it read from its cache.')}</p>` : ''
    }`;
}

function paint(host: HTMLElement, r: Report): void {
  host.innerHTML = bodyHTML(r);
  const cols = columns(r.days);
  const plot = host.querySelector<HTMLElement>('.tu-plot');
  if (plot) {
    const tip = el('div', 'tu-tip');
    tip.setAttribute('aria-hidden', 'true');
    tip.hidden = true;
    plot.append(tip);
    const hide = (): void => {
      tip.hidden = true;
      plot.querySelector('.on')?.classList.remove('on');
    };
    const show = (b: HTMLElement): void => {
      const c = cols[Number(b.dataset.col)];
      hide();
      b.classList.add('on');
      tip.innerHTML = tipHTML(c);
      tip.hidden = false;
      // Over the top of its bar, and never past the edges of the chart.
      const all = plot.getBoundingClientRect();
      const at = b.getBoundingClientRect();
      const top = b.querySelector('i')?.getBoundingClientRect().top ?? all.bottom;
      const half = tip.offsetWidth / 2;
      const mid = at.left + at.width / 2 - all.left;
      const x = Math.max(half, Math.min(all.width - half, mid));
      tip.style.left = `${x}px`;
      tip.style.bottom = `${all.bottom - top + 10}px`;
      tip.style.setProperty('--at', `${mid - x + half}px`);
    };
    plot.querySelectorAll<HTMLElement>('[data-col]').forEach((b) => {
      b.onpointerenter = (e) => e.pointerType === 'mouse' && show(b);
      b.onfocus = () => show(b);
      b.onclick = () => show(b);
      b.onblur = hide;
    });
    plot.onpointerleave = (e) => e.pointerType === 'mouse' && hide();
  }
  host.querySelectorAll<HTMLElement>('[data-by]').forEach((b) => {
    b.onclick = () => {
      by = b.dataset.by as typeof by;
      paint(host, r);
    };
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
    [report, state] = await Promise.all([apiGet<Report>(`/api/assistant/usage?days=${span || 'all'}`), A.loadState()]);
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
