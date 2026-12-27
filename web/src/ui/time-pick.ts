// A time of day: a button like the other choices, and under it (from below on phones) the hours and
// the minutes in sight, with the exact time to type over them. AM and PM as this device is set.

import { esc, useStyles } from '../dom';
import { lang, t } from '../i18n';
import { icon } from './icons';
import { openPopOver, type PopOver } from './pop-over';
import { hourCycle, timeText } from './zone';

const CSS = `
.tp .i{flex:none;width:16px;height:16px;color:var(--muted)}
.tp span{flex:1;min-width:0;text-align:start;font-variant-numeric:tabular-nums}
.tp[aria-expanded=true] .i:last-child{transform:rotate(180deg)}
.tp-pop{width:308px}
.tp-pop.sheet{width:auto}
.tp-b{display:flex;flex-direction:column;gap:10px;padding:14px;overflow-y:auto}
.tp-top{display:flex;align-items:center;justify-content:center;gap:8px;margin-bottom:2px}
.tp-top input{width:64px;height:52px;padding:0;border:1px solid var(--line-strong);border-radius:12px;background:var(--field-bg,var(--surface-0));color:var(--fg);font:inherit;font-size:26px;font-weight:600;letter-spacing:-.01em;text-align:center;font-variant-numeric:tabular-nums}
.tp-top input:focus{outline:none;border-color:var(--accent-line);box-shadow:0 0 0 3px var(--accent-soft)}
.tp-top>b{font-size:24px;font-weight:600;color:var(--muted)}
.tp-ap{display:flex;gap:2px;margin-inline-start:6px;padding:3px;border-radius:12px;background:var(--seg-track)}
.tp-ap button{height:46px;min-width:46px;padding:0 8px;border:1px solid transparent;border-radius:9px;background:none;font:inherit;font-size:13.5px;font-weight:600;color:var(--muted);cursor:pointer}
.tp-ap button[aria-checked=true]{color:var(--fg);background:var(--seg-thumb);border-color:var(--line-strong)}
.tp-b small{margin-top:2px;font-size:12px;font-weight:550;color:var(--muted)}
.tp-g{display:grid;grid-template-columns:repeat(6,minmax(0,1fr));gap:4px}
.tp-g button{height:34px;padding:0;border:0;border-radius:9px;background:none;font:inherit;font-size:13.5px;font-variant-numeric:tabular-nums;color:var(--fg);cursor:pointer}
.tp-g button:hover{background:var(--hover)}
.tp-g button[aria-checked=true]{background:var(--fg);color:var(--surface-0);font-weight:600}
.tp-b button:focus-visible{outline:2px solid var(--accent);outline-offset:1px}
.tp-b>.btn{margin-top:4px;justify-content:center}
.tp-pop.sheet .tp-b{padding:16px 16px 18px;gap:12px}
.tp-pop.sheet .tp-g button{height:44px;font-size:15px}
.tp-pop.sheet .tp-b>.btn{height:46px}
`;

const two = (n: number): string => String(n).padStart(2, '0');

/** What this language calls the first (0) or second half of the day. */
function half(pm: number): string {
  const parts = new Intl.DateTimeFormat(lang(), { hour: 'numeric', hour12: true, timeZone: 'UTC' }).formatToParts(Date.UTC(2024, 0, 1, pm ? 15 : 9));
  return parts.find((p) => p.type === 'dayPeriod')?.value || (pm ? 'PM' : 'AM');
}

export interface TimePick {
  el: HTMLButtonElement;
  /** Minutes after midnight. */
  readonly value: number;
}

export function timePick(start: number, label: string): TimePick {
  useStyles('time-pick-css', CSS);
  let at = start;
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'ui-sel tp';
  btn.setAttribute('aria-haspopup', 'dialog');
  btn.setAttribute('aria-expanded', 'false');
  const show = (): void => {
    btn.innerHTML = `${icon('clock')}<span>${esc(timeText(at))}</span>${icon('chev-down')}`;
    btn.setAttribute('aria-label', `${label} ${timeText(at)}`);
  };
  show();

  let shown: PopOver | null = null;

  const open = (): void => {
    const twelve = /^h1[12]$/.test(hourCycle() || '');
    const hours = twelve ? [12, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11] : Array.from({ length: 24 }, (_, h) => h);
    const chip = (kind: 'h' | 'm', n: number): string => `<button type="button" role="radio" data-${kind}="${n}">${two(n)}</button>`;
    const html = `<div class="tp-b"><div class="tp-top" dir="ltr"><input type="text" inputmode="numeric" maxlength="2" data-hh aria-label="${t('Hour')}"><b aria-hidden="true">:</b><input type="text" inputmode="numeric" maxlength="2" data-mm aria-label="${t('Minute')}">${
      twelve ? `<div class="tp-ap" role="radiogroup">${[0, 1].map((p) => `<button type="button" role="radio" data-p="${p}">${esc(half(p))}</button>`).join('')}</div>` : ''
    }</div>
      <small>${t('Hour')}</small><div class="tp-g" role="radiogroup" aria-label="${t('Hour')}">${hours.map((h) => chip('h', h)).join('')}</div>
      <small>${t('Minute')}</small><div class="tp-g" role="radiogroup" aria-label="${t('Minute')}">${Array.from({ length: 12 }, (_, i) => chip('m', i * 5)).join('')}</div>
      <button type="button" class="btn" data-x>${t('Done')}</button></div>`;
    shown = openPopOver(btn, { title: t('Time'), label, className: 'tp-pop', html, onClose: () => (shown = null) });
    const { pop, sheet } = shown;
    const hh = pop.querySelector<HTMLInputElement>('[data-hh]')!;
    const mm = pop.querySelector<HTMLInputElement>('[data-mm]')!;
    const hour = (): number => Math.floor(at / 60);
    /** The hour as it is written here. */
    const written = (): number => (twelve ? hour() % 12 || 12 : hour());
    const set = (h: number, m: number): void => {
      at = ((h + 24) % 24) * 60 + ((m + 60) % 60);
      show();
    };
    /** Hour `n` as written, in the same half of the day. */
    const pick = (n: number): void => set(twelve && n <= 12 ? (n % 12) + (hour() >= 12 ? 12 : 0) : n, at % 60);
    const paint = (): void => {
      if (document.activeElement !== hh) hh.value = two(written());
      if (document.activeElement !== mm) mm.value = two(at % 60);
      const mark = (sel: string, on: (b: HTMLElement) => boolean): void =>
        pop.querySelectorAll<HTMLElement>(sel).forEach((b) => b.setAttribute('aria-checked', String(on(b))));
      mark('[data-h]', (b) => Number(b.dataset.h) === written());
      mark('[data-m]', (b) => Number(b.dataset.m) === at % 60);
      mark('[data-p]', (b) => Number(b.dataset.p) === Number(hour() >= 12));
    };
    const typed = (field: HTMLInputElement, max: number, use: (n: number) => void, step: (by: number) => void): void => {
      field.onfocus = () => field.select();
      field.oninput = () => {
        field.value = field.value.replace(/\D/g, '');
        const n = Number(field.value);
        if (!field.value || n > max) return;
        use(n);
        paint();
        if (field === hh && (field.value.length === 2 || n * 10 > max)) mm.focus();
      };
      field.onblur = paint;
      field.onkeydown = (e) => {
        const by = e.key === 'ArrowUp' ? 1 : e.key === 'ArrowDown' ? -1 : 0;
        if (!by) return;
        e.preventDefault();
        step(by);
        paint();
        field.value = two(field === hh ? written() : at % 60);
        field.select();
      };
    };
    typed(hh, 23, pick, (by) => set(hour() + by, at % 60));
    typed(mm, 59, (n) => set(hour(), n), (by) => set(hour(), (at % 60) + by));
    pop.onclick = (e) => {
      const b = (e.target as HTMLElement).closest<HTMLElement>('button');
      if (!b) return;
      if (b.dataset.h) pick(Number(b.dataset.h));
      if (b.dataset.m) set(hour(), Number(b.dataset.m));
      if (b.dataset.p) set((hour() % 12) + Number(b.dataset.p) * 12, at % 60);
      paint();
    };
    paint();
    if (!sheet) hh.focus();
  };
  btn.onclick = () => (shown ? shown.close() : open());
  return {
    el: btn,
    get value() {
      return at;
    },
  };
}
