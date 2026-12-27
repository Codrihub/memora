// From a day to a day: a button that says the period, and under it the usual ones and a month to
// tap the first and the last day in. Days with something in them carry a dot.

import { esc, useStyles } from '../dom';
import { lang, t } from '../i18n';
import { icon } from './icons';
import { openPopOver, type PopOver } from './pop-over';
import { useSelectStyles } from './select';

/** Days as `2026-12-26`, both included; empty is open. */
export interface Period {
  from: string;
  to: string;
}

const CSS = `
.dr .i{flex:none;width:16px;height:16px;color:var(--muted)}
.dr span{font-variant-numeric:tabular-nums}
.dr[aria-expanded=true] .i:last-child{transform:rotate(180deg)}
.dr-pop{width:324px}
.dr-pop.sheet{width:auto}
.dr-b{display:flex;flex-direction:column;gap:12px;padding:14px;overflow-y:auto}
.dr-q{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:6px}
.dr-q button{height:36px;padding:0 8px;border:1px solid var(--line-strong);border-radius:10px;background:none;font:inherit;font-size:13px;color:var(--text-2,var(--fg));cursor:pointer}
.dr-q button[aria-pressed=true]{border-color:var(--fg);background:var(--fg);color:var(--surface-0);font-weight:600}
.dr-m{display:flex;align-items:center;justify-content:space-between;margin-top:2px}
.dr-m b{font-size:14px;font-weight:600;color:var(--fg)}
.dr-m button{display:grid;place-items:center;width:34px;height:34px;padding:0;border:0;border-radius:9px;background:none;color:var(--fg);cursor:pointer}
.dr-m button:hover:not(:disabled){background:var(--hover)}
.dr-m button:disabled{opacity:.3;cursor:default}
.dr-m .i{width:17px;height:17px}
[dir=rtl] .dr-m .i{transform:scaleX(-1)}
.dr-g{display:grid;grid-template-columns:repeat(7,minmax(0,1fr));row-gap:2px}
.dr-g small{padding-bottom:4px;font-size:12px;text-align:center;color:var(--muted)}
.dr-g button{position:relative;height:38px;padding:0;border:0;border-radius:9px;background:none;font:inherit;font-size:13.5px;font-variant-numeric:tabular-nums;color:var(--fg);cursor:pointer}
.dr-g button:not(.end):hover:not(:disabled){background:var(--hover)}
.dr-g button:disabled{color:var(--muted);opacity:.45;cursor:default}
.dr-g button.in{border-radius:0;background:var(--hover)}
.dr-g button.end{border-radius:9px;background:var(--fg);color:var(--surface-0);font-weight:600}
.dr-g button.has::after{content:"";position:absolute;inset-inline:0;bottom:5px;width:4px;height:4px;margin-inline:auto;border-radius:50%;background:var(--accent)}
.dr-b button:focus-visible{outline:2px solid var(--accent);outline-offset:1px}
.dr-b>.btn{justify-content:center}
.dr-pop.sheet .dr-b{padding:16px 16px 18px}
.dr-pop.sheet .dr-q button{height:42px;font-size:14px}
.dr-pop.sheet .dr-g button{height:44px;font-size:15px}
.dr-pop.sheet .dr-b>.btn{height:46px}
`;

const two = (n: number): string => String(n).padStart(2, '0');
/** The local day of a time. */
export const dayOf = (d: Date): string => `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
const dateOf = (day: string): Date => new Date(`${day}T00:00:00`);
const back = (n: number): string => {
  const d = new Date();
  d.setDate(d.getDate() - n);
  return dayOf(d);
};

/** "Dec 1 – Dec 26", "Dec 26", or "All time". */
export function periodText(p: Period): string {
  if (!p.from && !p.to) return t('All time');
  const show = (day: string): string => dateOf(day).toLocaleDateString(lang(), { day: 'numeric', month: 'short' });
  if (p.from === p.to) return p.from === dayOf(new Date()) ? t('Today') : show(p.from);
  return `${p.from ? show(p.from) : '…'} – ${p.to ? show(p.to) : '…'}`;
}

/** The first second of the period and the first after it, in unix seconds. */
export function periodSecs(p: Period): { from?: number; to?: number } {
  const end = p.to ? dateOf(p.to) : null;
  end?.setDate(end.getDate() + 1);
  return { from: p.from ? dateOf(p.from).getTime() / 1000 : undefined, to: end ? end.getTime() / 1000 : undefined };
}

export function dateRange(start: Period, cfg: { label: string; has: () => Set<string>; onChange: (p: Period) => void }): HTMLButtonElement {
  useSelectStyles();
  useStyles('date-range-css', CSS);
  let now = { ...start };
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'ui-sel dr';
  btn.setAttribute('aria-haspopup', 'dialog');
  btn.setAttribute('aria-expanded', 'false');
  const show = (): void => {
    btn.innerHTML = `${icon('calendar')}<span>${esc(periodText(now))}</span>${icon('chev-down')}`;
    btn.setAttribute('aria-label', `${cfg.label}: ${periodText(now)}`);
  };
  show();
  let shown: PopOver | null = null;

  const open = (): void => {
    const today = dayOf(new Date());
    const usual: [string, Period][] = [
      [t('All time'), { from: '', to: '' }],
      [t('Today'), { from: today, to: today }],
      [t('Last 7 days'), { from: back(6), to: today }],
      [t('Last 30 days'), { from: back(29), to: today }],
    ];
    const month = dateOf(now.to || today);
    month.setDate(1);
    /** The first day is tapped; the next tap is the last one. */
    let half = false;
    shown = openPopOver(btn, { title: cfg.label, label: cfg.label, className: 'dr-pop', html: '<div class="dr-b"></div>', onClose: () => (shown = null) });
    const body = shown.pop.querySelector<HTMLElement>('.dr-b')!;
    const set = (p: Period): void => {
      now = p;
      show();
      cfg.onChange(p);
      paint();
    };
    const paint = (): void => {
      const has = cfg.has();
      const lead = (month.getDay() + 6) % 7;
      const days = new Date(month.getFullYear(), month.getMonth() + 1, 0).getDate();
      const week = Array.from({ length: 7 }, (_, i) => new Date(Date.UTC(2024, 0, 1 + i)).toLocaleDateString(lang(), { weekday: 'narrow', timeZone: 'UTC' }));
      const cells = Array.from({ length: days }, (_, i) => {
        const day = dayOf(new Date(month.getFullYear(), month.getMonth(), i + 1));
        const end = day === now.from || day === now.to;
        const inside = !end && !!now.from && !!now.to && day > now.from && day < now.to;
        const cls = [end ? 'end' : inside ? 'in' : '', has.has(day) ? 'has' : ''].filter(Boolean).join(' ');
        return `<button type="button" data-day="${day}" class="${cls}" aria-pressed="${end || inside}" aria-label="${esc(dateOf(day).toLocaleDateString(lang(), { dateStyle: 'long' }))}"${i ? '' : ` style="grid-column:${lead + 1}"`}${day > today ? ' disabled' : ''}>${i + 1}</button>`;
      }).join('');
      const next = new Date(month.getFullYear(), month.getMonth() + 1, 1);
      body.innerHTML = `<div class="dr-q">${usual.map(([name, p], i) => `<button type="button" data-usual="${i}" aria-pressed="${p.from === now.from && p.to === now.to}">${name}</button>`).join('')}</div>
        <div class="dr-m"><button type="button" data-step="-1" aria-label="${t('Previous month')}">${icon('chev-left')}</button><b>${esc(month.toLocaleDateString(lang(), { month: 'long', year: 'numeric' }))}</b><button type="button" data-step="1" aria-label="${t('Next month')}"${dayOf(next) > today ? ' disabled' : ''}>${icon('chev-right')}</button></div>
        <div class="dr-g">${week.map((w) => `<small aria-hidden="true">${esc(w)}</small>`).join('')}${cells}</div>
        <button type="button" class="btn" data-x>${t('Done')}</button>`;
    };
    body.onclick = (e) => {
      const b = (e.target as HTMLElement).closest<HTMLElement>('button');
      if (!b) return;
      if (b.dataset.usual) {
        half = false;
        set(usual[Number(b.dataset.usual)][1]);
      }
      if (b.dataset.step) {
        month.setMonth(month.getMonth() + Number(b.dataset.step));
        paint();
        shown?.place();
      }
      const day = b.dataset.day;
      if (!day) return;
      if (!half) set({ from: day, to: day });
      else set(day < now.from ? { from: day, to: now.from } : { from: now.from, to: day });
      half = !half;
    };
    paint();
    shown.place();
  };
  btn.onclick = () => (shown ? shown.close() : open());
  return btn;
}
