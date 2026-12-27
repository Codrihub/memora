// Where a chat's tokens go: the memory of the model part by part, and what the chat has cost so
// far. Opened from the ring in the composer.

import { attr, esc, useStyles } from '../dom';
import { t, tn } from '../i18n';
import { icon } from '../ui/icons';
import * as A from './api';

/** The parts of a request, in the order they are sent and drawn. */
const PARTS: { key: keyof A.ContextParts; label: string; color: string }[] = [
  { key: 'instructions', label: t('Instructions'), color: 'var(--dv-1)' },
  { key: 'tools', label: t('Tools'), color: 'var(--dv-2)' },
  { key: 'messages', label: t('Your messages and attachments'), color: 'var(--dv-3)' },
  { key: 'answers', label: t('Answers'), color: 'var(--dv-4)' },
  { key: 'results', label: t('Tool results'), color: 'var(--dv-5)' },
  { key: 'pictures', label: t('Pictures'), color: 'var(--dv-6)' },
];

/** Where the size of a model's window comes from, in a few words. */
export function sourceWords(from: A.LimitSource | undefined): string {
  switch (from) {
    case 'you':
      return t('set by you');
    case 'provider':
      return t('from the provider');
    case 'refused':
      return t('learned from the provider');
    case 'twin':
      return t('from the same model elsewhere');
    case 'known':
      return t('from its maker’s documentation');
    case 'default':
    case 'guess':
      return t('a guess');
    default:
      return '';
  }
}

export const CHART_CSS = `
:root{--dv-1:#338ced;--dv-2:#e76624;--dv-3:#00a888;--dv-4:#d28e05;--dv-5:#e24d8b;--dv-6:#0aac23}
:root[data-theme=light]{--dv-1:#257de0;--dv-2:#f47230;--dv-3:#00b894;--dv-4:#f2a600;--dv-5:#ee7fac;--dv-6:#008a17}
`;

const CSS = `
.cx-bar{position:relative;display:flex;gap:2px;height:10px;border-radius:4px;background:color-mix(in srgb,var(--fg) 8%,transparent)}
.cx-bar i{flex:none;min-width:2px;background:var(--c)}
.cx-bar i:first-child{border-radius:4px 0 0 4px}
.cx-bar u{position:absolute;top:-3px;bottom:-3px;left:var(--at);width:2px;border-radius:2px;background:var(--fg)}
.cx-rows{display:grid;grid-template-columns:auto 1fr auto auto;gap:7px 10px;align-items:center;font-size:12.5px;line-height:1.35}
.cx-rows i{width:9px;height:9px;border-radius:3px;background:var(--c,transparent)}
.cx-rows i.free{box-shadow:inset 0 0 0 1px var(--line-strong)}
.cx-rows b{font-weight:560;text-align:end;font-variant-numeric:tabular-nums}
.cx-rows small{min-width:32px;text-align:end;font-size:12px;color:var(--muted);font-variant-numeric:tabular-nums}
.cx-rows .sub{color:var(--muted);padding-inline-start:12px}
.cx-rows .two{grid-column:1/3}
.cx-sec .cx-rows b{grid-column:3/5}
.cx-sec{display:flex;flex-direction:column;gap:9px;padding-top:12px;border-top:1px solid var(--line)}
.cx-sec h4{margin:0;font-size:12.5px;font-weight:650;display:flex;justify-content:space-between;gap:10px}
.cx-sec h4 span{font-weight:450;color:var(--muted)}
.cx-limit{all:unset;display:inline-flex;align-items:center;gap:5px;font-weight:600;color:var(--accent);cursor:pointer}
.cx-limit:focus-visible{outline:2px solid var(--accent);outline-offset:2px;border-radius:4px}
.cx-limit .i{width:13px;height:13px}
`;

const pctText = (n: number, of: number): string => {
  const p = of ? (n / of) * 100 : 0;
  return p > 0 && p < 1 ? '<1%' : `${Math.round(p)}%`;
};

/** What the chat holds now: a bar of its parts and one row for each. */
export function memoryHTML(c: A.ChatContext): string {
  useStyles('dv-css', CHART_CSS);
  useStyles('cx-css', CSS);
  const parts = PARTS.map((p) => ({ ...p, n: c.parts?.[p.key] ?? 0 })).filter((p) => p.n > 0);
  const free = Math.max(0, c.window - c.used - c.reserved_output);
  const row = (color: string, label: string, n: number): string =>
    `<i class="${color ? '' : 'free'}"${color ? ` style="--c:${color}"` : ''}></i><span>${esc(label)}</span><b>${A.fmtTokens(n)}</b><small>${pctText(n, c.window)}</small>`;
  const at = c.window ? Math.min(100, (c.compact_at / c.window) * 100) : 100;
  return `<div class="cx-bar" role="img" aria-label="${attr(parts.map((p) => `${p.label} ${A.fmtTokens(p.n)}`).join(', '))}">${parts
    .map((p) => `<i style="--c:${p.color};width:${Math.min(100, (p.n / c.window) * 100).toFixed(2)}%" title="${attr(`${p.label}: ${A.fmtTokens(p.n)}`)}"></i>`)
    .join('')}<u style="--at:${at.toFixed(1)}%" title="${attr(t('Compacts here'))}"></u></div>
    <div class="cx-rows">${parts.map((p) => row(p.color, p.label, p.n)).join('')}${row('', t('Kept free for the reply'), c.reserved_output)}${row('', t('Free'), free)}</div>`;
}

const JOBS: Record<string, () => string> = {
  chat: () => t('Answers'),
  sub: () => t('Sub-agents'),
  summary: () => t('Summaries'),
  title: () => t('Chat titles'),
  vision: () => t('Reading pictures'),
  other: () => t('Suggestions'),
};
export const jobLabel = (job: string): string => (JOBS[job] ?? JOBS.other)();

export function addUp(rows: A.Spent[]): A.Spent {
  const sum = (f: keyof A.Spent): number => rows.reduce((n, r) => n + r[f], 0);
  return { requests: sum('requests'), input: sum('input'), cached: sum('cached'), output: sum('output'), thinking: sum('thinking') };
}

/** Everything the chat has sent and received, added up over its requests. */
export function spentHTML(c: A.ChatContext): string {
  const all = addUp(c.spent ?? []);
  if (!all.requests) return '';
  const row = (label: string, n: number, sub = false): string => `<span class="two${sub ? ' sub' : ''}">${esc(label)}</span><b>${A.fmtTokens(n)}</b>`;
  const subs = addUp((c.spent ?? []).filter((r) => r.job === 'sub'));
  return `<div class="cx-sec"><h4>${t('This chat so far')}<span>${tn(all.requests, '{n} request', '{n} requests')}</span></h4>
    <div class="cx-rows">${row(t('Sent'), all.input)}${all.cached ? row(t('of it from the provider’s cache'), all.cached, true) : ''}${row(t('Written'), all.output)}${
      all.thinking ? row(t('of it thinking'), all.thinking, true) : ''
    }${subs.requests ? row(t('Sub-agents'), subs.input + subs.output) : ''}</div></div>`;
}

/** The window and where its size comes from; a guess offers to set the real one. */
export function windowHTML(c: A.ChatContext): string {
  const from = c.window_from;
  const guess = from === 'guess' || from === 'default';
  return `<p class="cx-from">${t('Limit: {n}, {source}.', { n: A.fmtTokens(c.window), source: esc(sourceWords(from)) })}${
    guess ? ` <button type="button" class="cx-limit" data-cx="limit">${icon('edit')}<span>${t('Set the limit')}</span></button>` : ''
  }</p>`;
}
