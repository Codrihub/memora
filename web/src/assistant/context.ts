// Where a chat's tokens go: the memory of the model part by part, and what the chat has cost so
// far. Opened from the ring in the composer.

import { attr, el, esc, useStyles } from '../dom';
import { fmtTs } from '../format';
import { t, tn } from '../i18n';
import { toast } from '../toast';
import { icon } from '../ui/icons';
import { createSelect } from '../ui/select';
import * as A from './api';

/** The parts of a request, in the order they are sent and drawn, and where each comes from. */
const PARTS: { key: keyof A.ContextParts; label: string; from: string; color: string }[] = [
  { key: 'provider', label: t('Added by the provider'), from: t('It puts this in front of every request, whatever you ask.'), color: 'var(--dv-0)' },
  { key: 'instructions', label: t('Instructions'), from: t('How {mnemo} works in Memora.', { mnemo: A.MNEMO }), color: 'var(--dv-1)' },
  { key: 'tools', label: t('Tools'), from: t('What each one does. The rarer ones open when needed.'), color: 'var(--dv-2)' },
  { key: 'added', label: t('Added by Memora'), from: t('Notes about you, the time, and a summary of older messages.'), color: 'var(--dv-7)' },
  { key: 'messages', label: t('Your messages and attachments'), from: '', color: 'var(--dv-3)' },
  { key: 'answers', label: t('Answers'), from: t('What it wrote, and how it called its tools.'), color: 'var(--dv-4)' },
  { key: 'results', label: t('Tool results'), from: t('The notes, boards and lists it read.'), color: 'var(--dv-5)' },
  { key: 'pictures', label: t('Pictures'), from: '', color: 'var(--dv-6)' },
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
:root{--dv-0:#8d8d86;--dv-7:#8f7bea;--dv-1:#338ced;--dv-2:#e76624;--dv-3:#00a888;--dv-4:#d28e05;--dv-5:#e24d8b;--dv-6:#0aac23}
:root[data-theme=light]{--dv-0:#86868c;--dv-7:#7c5fe0;--dv-1:#257de0;--dv-2:#f47230;--dv-3:#00b894;--dv-4:#f2a600;--dv-5:#ee7fac;--dv-6:#008a17}
`;

const CSS = `
.cx-bar{flex:none;position:relative;display:flex;gap:2px;height:12px;border-radius:4px;background:color-mix(in srgb,var(--fg) 8%,transparent)}
.cx-bar i{flex:none;min-width:2px;background:var(--c)}
.cx-bar i:first-child{border-radius:4px 0 0 4px}
.cx-bar u{position:absolute;top:-3px;bottom:-3px;left:var(--at);width:2px;border-radius:2px;background:var(--fg)}
.cx-rows em{display:block;margin-top:1px;font-style:normal;font-size:12px;line-height:1.4;color:var(--muted)}
.cx-rows{display:grid;grid-template-columns:auto 1fr auto auto;gap:9px 10px;align-items:baseline;font-size:12.5px;line-height:1.35}
.cx-rows i{width:9px;height:9px;border-radius:3px;background:var(--c,transparent)}
.cx-rows i.free{box-shadow:inset 0 0 0 1px var(--line-strong)}
.cx-rows b{font-weight:560;text-align:end;font-variant-numeric:tabular-nums}
.cx-rows small{min-width:32px;text-align:end;font-size:12px;color:var(--muted);font-variant-numeric:tabular-nums}
.cx-rows .sub{color:var(--muted);padding-inline-start:12px}
.cx-rows .two{grid-column:1/3}
:is(.cx-sec .cx-rows,.cx-cost) b{grid-column:3/5}
.cx-cost .sum{padding-top:10px;border-top:1px solid var(--line)}.cx-cost b.sum{margin-inline-start:-10px}
.cx-sec{display:flex;flex-direction:column;gap:9px;padding-top:12px;border-top:1px solid var(--line)}
.cx-sec h4{margin:0;font-size:12.5px;font-weight:650;display:flex;justify-content:space-between;gap:10px}
.cx-sec h4 span{font-weight:450;color:var(--muted)}
.cx-pick{display:flex;align-items:center;justify-content:space-between;gap:12px;min-height:34px;font-size:13px;color:var(--fg)}
.ui-sel.cx-sel{height:34px;padding:0 10px;gap:6px;border-radius:9px;font-size:13px;font-weight:550}
.ui-sel-pop.cx-pop{z-index:131}.cx-pop:not(.sheet) .ui-sel-o{padding-block:7px}body:has(>.cx-pop)>.ui-sel-scrim{z-index:130}
.cx-sel .i{width:13px;height:13px;color:var(--muted)}
@media (pointer:coarse){.ui-sel.cx-sel{height:42px;font-size:14px}}
.cx-limit{all:unset;display:inline-flex;align-items:center;gap:5px;font-weight:600;color:var(--accent);cursor:pointer}
.cx-limit:focus-visible{outline:2px solid var(--accent);outline-offset:2px;border-radius:4px}
.cx-limit .i{width:13px;height:13px}
`;

const pctText = (n: number, of: number): string => {
  const p = of ? (n / of) * 100 : 0;
  return p > 0 && p < 1 ? '<1%' : `${Math.round(p)}%`;
};

/** Where the owner can have a chat compacted, in percent of the model's window. */
const POINTS = [75, 50, 25];

/** What the chat is measured against: the point the owner picked, else the whole window. */
export const roomOf = (c: A.ChatContext): number => (c.compact_pct ? Math.min(c.compact_at, c.window) : c.window);

/** "Compact at: Auto": when the older messages are folded, for every chat. */
export function compactPick(window: number, pct: number | null | undefined, done: () => void): HTMLElement {
  useStyles('cx-css', CSS);
  const row = el('div', 'cx-pick', `<span>${t('Compact at')}</span>`);
  const sel = createSelect({
    label: t('Compact at'),
    className: 'cx-sel',
    popClass: 'cx-pop',
    align: 'end',
    minWidth: 220,
    value: String(pct || 0),
    options: [
      { value: '0', label: t('Auto'), hint: t('{mnemo} decides: when the memory is nearly full', { mnemo: A.MNEMO }) },
      ...POINTS.map((p) => ({ value: String(p), label: `${p}%`, hint: t('Near {n} tokens', { n: A.fmtTokens(Math.round((window * p) / 100)) }) })),
    ],
    render: (o) => `<span>${esc(o?.label || t('Auto'))}</span>${icon('chev-down')}`,
    onChange: (v) => void A.savePrefs({ compact_pct: Number(v) || null }).then(done, (e: Error) => toast(e.message, 'err')),
  });
  row.append(sel.el);
  return row;
}

/** How full the memory is, as one plain bar, while its parts are not known. */
export function fillHTML(used: number, window: number, compactAt: number): string {
  useStyles('dv-css', CHART_CSS);
  useStyles('cx-css', CSS);
  const share = (n: number): string => (window ? Math.min(100, (n / window) * 100) : 0).toFixed(1);
  return `<div class="cx-bar" aria-hidden="true">${used ? `<i style="--c:var(--accent);width:${share(used)}%"></i>` : ''}${window ? `<u style="--at:${share(compactAt)}%" title="${attr(t('Compacts here'))}"></u>` : ''}</div>`;
}

const partsOf = (c: A.ChatContext): { label: string; from: string; color: string; n: number }[] => PARTS.map((p) => ({ ...p, n: c.parts?.[p.key] ?? 0 })).filter((p) => p.n > 0);

/** What the chat holds now, as one bar in the colours of its parts. */
export function partsBarHTML(c: A.ChatContext): string {
  const parts = partsOf(c);
  const room = roomOf(c);
  if (!parts.length) return fillHTML(c.used, room, c.compact_at);
  useStyles('dv-css', CHART_CSS);
  useStyles('cx-css', CSS);
  const at = room ? Math.min(100, (c.compact_at / room) * 100) : 100;
  return `<div class="cx-bar" role="img" aria-label="${attr(parts.map((p) => `${p.label} ${A.fmtTokens(p.n)}`).join(', '))}">${parts
    .map((p) => `<i style="--c:${p.color};width:${Math.min(100, (p.n / room) * 100).toFixed(2)}%" title="${attr(`${p.label}: ${A.fmtTokens(p.n)}`)}"></i>`)
    .join('')}<u style="--at:${at.toFixed(1)}%" title="${attr(t('Compacts here'))}"></u></div>`;
}

/** What each colour of the bar stands for, and how much of the memory it takes. */
export function partsHTML(c: A.ChatContext): string {
  const parts = partsOf(c);
  const room = roomOf(c);
  const kept = c.compact_pct ? 0 : c.reserved_output;
  const free = Math.max(0, room - c.used - kept);
  const row = (color: string, label: string, n: number, from = ''): string =>
    `<i class="${color ? '' : 'free'}"${color ? ` style="--c:${color}"` : ''}></i><span>${esc(label)}${from ? `<em>${esc(from)}</em>` : ''}</span><b>${A.fmtTokens(n)}</b><small>${pctText(n, room)}</small>`;
  return `<div class="cx-rows">${parts.map((p) => row(p.color, p.label, p.n, p.from)).join('')}${kept ? row('', t('Kept free for the reply'), kept) : ''}${row('', t('Free'), free)}</div>`;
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
  return { requests: sum('requests'), input: sum('input'), cached: sum('cached'), told: sum('told'), output: sum('output'), thinking: sum('thinking') };
}

/** Everything the chat has sent and received, added up over its requests. */
export function spentHTML(c: A.ChatContext, title = t('This chat so far')): string {
  const all = addUp(c.spent ?? []);
  if (!all.requests) return '';
  const row = (label: string, n: number, sub = false): string => `<span class="two${sub ? ' sub' : ''}">${esc(label)}</span><b>${A.fmtTokens(n)}</b>`;
  // Answers are what it is about; the rest is named when there is any.
  const others = [...new Set((c.spent ?? []).map((r) => r.job))].filter((j) => j !== 'chat').map((j) => ({ j, s: addUp((c.spent ?? []).filter((r) => r.job === j)) }));
  return `<div class="cx-sec"><h4>${title}<span>${tn(all.requests, '{n} request', '{n} requests')}</span></h4>
    <div class="cx-rows">${row(t('Sent'), all.input)}${all.cached ? row(t('of it from the provider’s cache'), all.cached, true) : ''}${row(t('Written'), all.output)}${
      all.thinking ? row(t('of it thinking'), all.thinking, true) : ''
    }${others.map((o) => row(jobLabel(o.j), o.s.input + o.s.output, true)).join('')}</div><p>${t('Every request sends the whole memory again, so this adds up faster than the chat grows.')}</p></div>`;
}

/** What one reply took. `held` and `room` are the chat's memory after it (0: not known). */
export interface ReplyCost {
  model: string;
  input: number;
  output: number;
  requests: number;
  held: number;
  room: number;
  /** When it came in (unix time). */
  at?: number;
}

export const noCost = (): ReplyCost => ({ model: '', input: 0, output: 0, requests: 0, held: 0, room: 0 });

const heldText = (c: ReplyCost): string => (c.room ? t('{used} of {win}', { used: A.fmtTokens(c.held), win: A.fmtTokens(c.room) }) : A.fmtTokens(c.held));

/** "Context 32k of 1M · Used 555k · 24 requests": what the chat holds and what the reply took are
 *  easily taken for one another, so each is named. */
export function costLineHTML(c: ReplyCost): string {
  const all = c.input + c.output;
  // Each part whole, and in few letters for a narrow chat.
  const part = (long: string, short = long): string => `<span><span class="lo">${esc(long)}</span><span class="sh" aria-hidden="true">${esc(short)}</span></span>`;
  return [
    c.held ? part(`${t('Context')} ${heldText(c)}`, `${t('Context')} ${A.fmtTokens(c.held)}${c.room ? `/${A.fmtTokens(c.room)}` : ''}`) : '',
    all ? part(`${t('Used')} ${A.fmtTokens(all)}`) : '',
    (all || c.held) && c.requests ? part(tn(c.requests, '{n} request', '{n} requests'), t('{n} req', { n: c.requests })) : '',
  ].join('');
}

/** The same numbers in full; `subs` is what the reply's sub-agents took. */
export function replyCostHTML(c: ReplyCost, subs: number): string {
  useStyles('cx-css', CSS);
  const row = (label: string, n: string, cls = '', from = ''): string => `<span class="two ${cls}">${esc(label)}${from ? `<em>${esc(from)}</em>` : ''}</span><b class="${cls === 'sum' ? cls : ''}">${esc(n)}</b>`;
  const all = c.input + c.output;
  return `<div class="mn-cx-h"><b>${t('This reply')}</b></div><div class="cx-rows cx-cost">${c.held ? row(t('Context'), heldText(c), '', t('What the chat held after this reply')) : ''}${
    all
      ? row(t('Used'), A.fmtTokens(all), c.held ? 'sum' : '', c.requests > 1 ? t('Every request sends the whole memory again, so this adds up faster than the chat grows.') : '') +
        row(t('Sent'), A.fmtTokens(c.input), 'sub') +
        row(t('Written'), A.fmtTokens(c.output), 'sub')
      : ''
  }${c.requests ? row(t('Requests'), String(c.requests), all ? 'sub' : '') : ''}${subs ? row(t('Sub-agents, on their own'), A.fmtTokens(subs)) : ''}${c.model ? row(t('Model'), A.modelLabel(A.mnemoState(), c.model)) : ''}${c.at ? row(t('Time'), fmtTs(c.at)) : ''}</div>`;
}

/** The window and where its size comes from; a guess offers to set the real one. */
export function windowHTML(c: A.ChatContext): string {
  const from = c.window_from;
  const guess = from === 'guess' || from === 'default';
  return `<p class="cx-from">${t('Limit: {n}, {source}.', { n: A.fmtTokens(c.window), source: esc(sourceWords(from)) })}${
    guess ? ` <button type="button" class="cx-limit" data-cx="limit">${icon('edit')}<span>${t('Set the limit')}</span></button>` : ''
  }</p>`;
}
