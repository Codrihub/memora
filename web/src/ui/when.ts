// When something runs by itself: every day, on some weekdays or on a day of the month, at a time
// in the owner's time zone. The words for it, and the field that sets it.

import { attr, esc, useStyles } from '../dom';
import { lang, t } from '../i18n';
import { toast } from '../toast';
import { timePick } from './time-pick';
import { hourCycle, myZone, timeText, zoneSelect, zoneText } from './zone';

export { myZone };

export interface Cadence {
  every: 'day' | 'week' | 'month';
  /** `week`: 1 (Monday) to 7; `month`: one day, 1 to 31. */
  days: number[];
  /** Minutes after midnight. */
  at: number;
  tz: string;
}

/** 2024-01-01 was a Monday. */
const weekday = (n: number, style: 'long' | 'short'): string => new Date(Date.UTC(2024, 0, n)).toLocaleDateString(lang(), { weekday: style, timeZone: 'UTC' });

/** "Every day at 07:00", "Monday, Friday at 07:00", "Day 1 of every month at 07:00". */
export function cadenceWords(c: Cadence): string {
  const time = timeText(c.at);
  const when =
    c.every === 'week' && c.days.length < 7
      ? t('{days} at {time}', { days: c.days.map((d) => weekday(d, c.days.length > 2 ? 'short' : 'long')).join(', '), time })
      : c.every === 'month'
        ? t('Day {day} of every month at {time}', { day: c.days[0], time })
        : t('Every day at {time}', { time });
  return c.tz === myZone() ? when : `${when} (${zoneText(c.tz)})`;
}

/** "Mon, Dec 28, 07:00" for the next run, with the hours as this device writes them. */
export function runTime(ts: number): string {
  return new Date(ts * 1000).toLocaleString(lang(), { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit', hourCycle: hourCycle() });
}

const CSS = `
.wh{display:flex;flex-wrap:wrap;align-items:center;gap:9px 18px}
.wh-row{flex:1 0 100%;display:flex;flex-wrap:wrap;align-items:center;gap:10px}
.wh-seg{display:flex;flex:1 0 100%;gap:2px;padding:3px;border-radius:11px;background:var(--seg-track)}
.wh-seg button{flex:1 1 0;min-width:0;height:34px;padding:0 8px;border:1px solid transparent;border-radius:8px;background:none;font:inherit;font-size:13.5px;font-weight:550;color:var(--muted);cursor:pointer}
.wh-seg button[aria-checked=true]{color:var(--fg);background:var(--seg-thumb);border-color:var(--line-strong)}
.wh-days{flex:1 0 100%;display:grid;grid-template-columns:repeat(7,minmax(0,1fr));gap:6px}
.wh-days button{min-width:0;height:38px;padding:0;overflow:hidden;border:1px solid var(--line-strong);border-radius:10px;background:none;font:inherit;font-size:13px;color:var(--text-2,var(--fg));cursor:pointer}
.wh-days button[aria-pressed=true]{border-color:var(--fg);background:var(--fg);color:var(--surface-0);font-weight:600}
.wh :is(.wh-seg,.wh-days) button:focus-visible{outline:2px solid var(--accent);outline-offset:1px}
.wh [hidden]{display:none!important}
.wh label{display:inline-flex;align-items:center;gap:8px;font-size:13.5px;color:var(--text-2,var(--fg))}
.wh input.ui-input{width:auto;height:40px}
.wh input[type=number].ui-input{width:76px}
.wh-row .ui-sel{flex:1 1 220px;width:auto;height:40px;font-size:13.5px}
.wh-row .ui-sel.tp{flex:0 1 150px}
.zn .ui-sel-v,.zn-t{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.zn .i{flex:none;width:16px;height:16px;color:var(--muted)}
.zn small{flex:none;margin-inline-start:auto;font-size:12.5px;color:var(--muted);font-variant-numeric:tabular-nums}
@media (max-width:760px){.wh input.ui-input{font-size:16px;height:44px}.wh-row .ui-sel,.wh-row .ui-sel.tp{flex:1 0 100%;height:46px;font-size:15px}.wh-seg button{height:40px}.wh-days button{height:42px}}
`;

export function whenHTML(c: Cadence): string {
  useStyles('when-css', CSS);
  const every = (v: Cadence['every'], label: string): string => `<button type="button" role="radio" data-every="${v}" aria-checked="${c.every === v}">${label}</button>`;
  const on = new Set(c.every === 'week' ? c.days : [1]);
  return `<div class="wh" data-when data-tz="${attr(c.tz)}">
    <div class="wh-seg" role="radiogroup" aria-label="${t('How often')}">${every('day', t('Every day'))}${every('week', t('Weekly'))}${every('month', t('Monthly'))}</div>
    <div class="wh-days" data-of="week" role="group" aria-label="${t('Days')}"${c.every === 'week' ? '' : ' hidden'}>${[1, 2, 3, 4, 5, 6, 7]
      .map((d) => `<button type="button" data-day="${d}" aria-pressed="${on.has(d)}" aria-label="${attr(weekday(d, 'long'))}">${esc(weekday(d, 'short'))}</button>`)
      .join('')}</div>
    <div class="wh-row"><label data-of="month"${c.every === 'month' ? '' : ' hidden'}>${t('On day')}<input class="ui-input" type="number" min="1" max="31" inputmode="numeric" data-dom value="${c.every === 'month' ? c.days[0] : 1}"></label>
      <span data-time="${c.at}"></span><span data-zone></span></div></div>`;
}

/** Wire the field in `root`; `read` answers null after telling what is missing. */
export function wireWhen(root: HTMLElement): { read: () => Cadence | null } {
  const box = root.querySelector<HTMLElement>('[data-when]')!;
  const all = <T extends HTMLElement>(sel: string): T[] => Array.from(box.querySelectorAll<T>(sel));
  const every = (): Cadence['every'] => box.querySelector<HTMLElement>('[data-every][aria-checked=true]')!.dataset.every as Cadence['every'];
  all('[data-every]').forEach((b) => {
    b.onclick = () => {
      all('[data-every]').forEach((x) => x.setAttribute('aria-checked', String(x === b)));
      all('[data-of]').forEach((x) => (x.hidden = x.dataset.of !== b.dataset.every));
    };
  });
  all('[data-day]').forEach((b) => (b.onclick = () => b.setAttribute('aria-pressed', String(b.getAttribute('aria-pressed') !== 'true'))));
  const spot = box.querySelector<HTMLElement>('[data-time]')!;
  const time = timePick(Number(spot.dataset.time), t('At'));
  spot.replaceWith(time.el);
  const zone = zoneSelect(box.dataset.tz || 'UTC');
  box.querySelector('[data-zone]')!.replaceWith(zone.el);
  return {
    read: () => {
      const no = (text: string): null => {
        toast(text, 'warn');
        return null;
      };
      const kind = every();
      const days = kind === 'week' ? all('[data-day][aria-pressed=true]').map((b) => Number(b.dataset.day)) : kind === 'month' ? [Number(box.querySelector<HTMLInputElement>('[data-dom]')!.value)] : [];
      if (kind === 'week' && !days.length) return no(t('Pick at least one day'));
      if (kind === 'month' && !(Number.isInteger(days[0]) && days[0] >= 1 && days[0] <= 31)) return no(t('The day is 1 to 31'));
      return { every: kind, days, at: time.value, tz: zone.value };
    },
  };
}
