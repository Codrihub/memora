// Time zones: the one of this device, a fixed offset from UTC, or a city. Times are shown the way
// this device writes them (07:00 or 7:00 AM), whatever the language of the app.

import { esc } from '../dom';
import { lang, t } from '../i18n';
import { icon } from './icons';
import { createSelect, type Select, type SelectOption } from './select';

export function myZone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
}

/** Minutes east of UTC in `UTC+07:00`; null for a named zone. */
function fixed(tz: string): number | null {
  const m = /^UTC(?:([+-])(\d{2}):(\d{2}))?$/.exec(tz);
  if (!m) return null;
  return m[1] ? (m[1] === '-' ? -1 : 1) * (Number(m[2]) * 60 + Number(m[3])) : 0;
}

/** Minutes `tz` is ahead of UTC now (its summer time included). */
export function offsetOf(tz: string, at = Date.now()): number {
  const f = fixed(tz);
  if (f !== null) return f;
  try {
    const parts = new Intl.DateTimeFormat('en-US', { timeZone: tz, timeZoneName: 'longOffset' }).formatToParts(at);
    const m = /GMT([+-])(\d{2}):(\d{2})/.exec(parts.find((p) => p.type === 'timeZoneName')?.value || '');
    return m ? (m[1] === '-' ? -1 : 1) * (Number(m[2]) * 60 + Number(m[3])) : 0;
  } catch {
    return 0;
  }
}

const two = (n: number): string => String(n).padStart(2, '0');

/** 420 as `UTC+07:00`, the way it is stored. */
export function offsetZone(min: number): string {
  const m = Math.abs(min);
  return min ? `UTC${min < 0 ? '-' : '+'}${two(Math.floor(m / 60))}:${two(m % 60)}` : 'UTC';
}

/** 420 as "UTC+7", 330 as "UTC+5:30". */
export function offsetText(min: number): string {
  const m = Math.abs(min);
  return min ? `UTC${min < 0 ? '-' : '+'}${Math.floor(m / 60)}${m % 60 ? ':' + two(m % 60) : ''}` : 'UTC';
}

export function zoneText(tz: string): string {
  const f = fixed(tz);
  return f === null ? tz.replace(/_/g, ' ') : offsetText(f);
}

/** 24 hours, or AM and PM, as this device is set. */
export function hourCycle(): Intl.DateTimeFormatOptions['hourCycle'] {
  const how = new Intl.DateTimeFormat(undefined, { hour: 'numeric' }).resolvedOptions() as Intl.DateTimeFormatOptions;
  return how.hourCycle;
}

/** Minutes after midnight as a time of day. */
export function timeText(min: number): string {
  return new Date(Date.UTC(2024, 0, 1, 0, min)).toLocaleTimeString(lang(), { hour: '2-digit', minute: '2-digit', hourCycle: hourCycle(), timeZone: 'UTC' });
}

const nowIn = (offset: number): string => timeText(Math.floor(Date.now() / 60_000) + offset);

/** Every offset a place on earth has, in minutes. */
const OFFSETS = [...Array.from({ length: 27 }, (_, i) => (i - 12) * 60), -570, -210, 210, 270, 330, 345, 390, 525, 570, 630, 765].sort((a, b) => a - b);

function options(value: string): SelectOption[] {
  const mine = myZone();
  const out: SelectOption[] = [{ value: mine, label: zoneText(mine), hint: `${offsetText(offsetOf(mine))} · ${nowIn(offsetOf(mine))}`, group: t('This device') }];
  for (const o of OFFSETS) out.push({ value: offsetZone(o), label: offsetText(o), hint: nowIn(o), group: t('UTC offset') });
  const known = (Intl as { supportedValuesOf?: (of: string) => string[] }).supportedValuesOf;
  const names = new Set<string>(known ? known('timeZone') : []);
  if (fixed(value) === null) names.add(value);
  names.delete(mine);
  const cities = [...names]
    .filter((n) => n.includes('/'))
    .map((n) => {
      const o = offsetOf(n);
      const at = n.indexOf('/');
      return { value: n, label: n.slice(at + 1).replace(/_/g, ' '), hint: `${n.slice(0, at)} · ${offsetText(o)} · ${nowIn(o)}`, group: t('Cities') };
    });
  return out.concat(cities.sort((a, b) => a.label.localeCompare(b.label)));
}

/** The field that picks a zone; its button also says what time it is there now. */
export function zoneSelect(value: string): Select {
  const one = (tz: string): SelectOption => ({ value: tz, label: zoneText(tz) });
  const now = (tz: string): string => [fixed(tz) === null ? offsetText(offsetOf(tz)) : '', nowIn(offsetOf(tz))].filter(Boolean).join(' · ');
  const sel = createSelect({
    options: [one(value)],
    value,
    label: t('Time zone'),
    searchable: true,
    minWidth: 260,
    className: 'zn',
    render: (o) => `<span class="zn-t">${esc(zoneText(o?.value || value))}</span><small>${esc(now(o?.value || value))}</small>${icon('chev-down')}`,
  });
  // Four hundred cities, each with its time: only once somebody opens the list.
  let full = false;
  const fill = (): void => {
    if (!full) sel.setOptions(options(sel.value), sel.value);
    full = true;
  };
  sel.el.addEventListener('pointerdown', fill, true);
  sel.el.addEventListener('keydown', fill, true);
  const tick = setInterval(() => {
    if (!sel.el.isConnected) return clearInterval(tick);
    const small = sel.el.querySelector('small');
    if (small) small.textContent = now(sel.value);
  }, 15_000);
  return sel;
}
