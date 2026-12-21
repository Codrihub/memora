// The property chips of a board card, one look wherever a card shows: on the board, in a note that
// embeds the board, in Mnemo's chat preview and on the Boards page. A chip is small and flat with a
// monochrome icon; colour only carries data (how close a due date is, a tag's colour, a finished
// checklist). Builders return HTML strings so a board with hundreds of cards draws in one pass.

import { attr, esc, useStyles } from '../dom';
import { t } from '../i18n';
import { nearWord, type DueInfo, type Progress } from './board-model';

const svg = (d: string): string =>
  `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${d}</svg>`;

export const CHIP_IC = {
  cal: svg('<rect x="3.5" y="5" width="17" height="15" rx="2.5"/><path d="M3.5 10h17M8 3v4M16 3v4"/>'),
  clock: svg('<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>'),
  steps: svg('<rect x="3.5" y="3.5" width="17" height="17" rx="3"/><path d="m8 12.5 3 3 5-6"/>'),
  user: svg('<circle cx="12" cy="8.5" r="3.6"/><path d="M5 20a7 7 0 0 1 14 0"/>'),
  notes: svg('<path d="M5 7h14M5 12h14M5 17h9"/>'),
};

/** A day as a short date in the reader's language (the year only when it is not this year). */
export function shortDate(day: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(day);
  if (!m) return day;
  const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  if (isNaN(d.getTime())) return day;
  const same = d.getFullYear() === new Date().getFullYear();
  try {
    return d.toLocaleDateString(document.documentElement.lang || undefined, same ? { day: 'numeric', month: 'short' } : { day: 'numeric', month: 'short', year: 'numeric' });
  } catch {
    return day;
  }
}

/** "Today", "Tomorrow", "Yesterday", or the short date. */
export function dueWord(info: DueInfo): string {
  const w = nearWord(info);
  return w === 'today' ? t('Today') : w === 'tomorrow' ? t('Tomorrow') : w === 'yesterday' ? t('Yesterday') : shortDate(info.day);
}

/** The due date chip. A done card's date is plain (nothing is late once it is done); `rule` is the
 *  board's own date colour for this date, when it sets one. */
export function dueChipHTML(info: DueInfo, done: boolean, rule?: { color?: string; background?: string } | null): string {
  const state = done ? 'past' : info.state;
  const label = dueWord(info);
  const tip = done ? t('Due {date}', { date: info.day }) : info.state === 'late' ? t('Overdue since {date}', { date: info.day }) : t('Due {date}', { date: info.day });
  const style = !done && rule ? [rule.color ? `color:${rule.color}` : '', rule.background ? `background:${rule.background}` : ''].filter(Boolean).join(';') : '';
  return `<time class="kbp kbp-due ${state}" datetime="${attr(info.day)}" title="${attr(tip)}"${style ? ` style="${attr(style)}"` : ''}>${CHIP_IC.cal}<span>${esc(label)}</span></time>`;
}

export function timeChipHTML(time: string): string {
  return `<span class="kbp kbp-time" title="${attr(t('Time'))}">${CHIP_IC.clock}<span>${esc(time)}</span></span>`;
}

/** Checklist progress, `2/5`; green once every step is done. */
export function stepsChipHTML(p: Progress): string {
  if (!p.total) return '';
  return `<span class="kbp kbp-steps${p.done === p.total ? ' full' : ''}" title="${attr(t('{done} of {total} done', { done: p.done, total: p.total }))}">${CHIP_IC.steps}<span>${p.done}/${p.total}</span></span>`;
}

/** A tag; a button (opens the tag) on a board, plain text elsewhere. */
export function tagChipHTML(tag: string, color: string, button = true): string {
  const inner = `<i aria-hidden="true"></i><span>${esc(tag)}</span>`;
  return button
    ? `<button type="button" class="kbp kbp-tag" data-act="tag" data-tag="${attr(tag)}" style="--tc:${attr(color)}" title="${attr(t('Notes tagged #{tag}', { tag }))}">${inner}</button>`
    : `<span class="kbp kbp-tag" style="--tc:${attr(color)}">${inner}</span>`;
}

/** The agent or person a card mentions (`@name`). */
export function whoChipHTML(name: string): string {
  return `<span class="kbp kbp-who" title="${attr(t('Mentions {name}', { name: '@' + name }))}">${CHIP_IC.user}<span>@${esc(name)}</span></span>`;
}

export const BOARD_CHIP_CSS = `
.kbp{display:inline-flex;align-items:center;gap:4px;height:22px;max-width:100%;min-width:0;box-sizing:border-box;padding:0 7px;border:0;border-radius:6px;
  font:inherit;font-size:11.5px;font-weight:550;line-height:1;white-space:nowrap;color:var(--text-2);background:color-mix(in srgb,var(--fg) 6%,transparent);
  font-variant-numeric:tabular-nums;vertical-align:middle;text-decoration:none}
.kbp>span{min-width:0;overflow:hidden;text-overflow:ellipsis}
.kbp svg{flex:none;width:12px;height:12px}
button.kbp{cursor:pointer}
button.kbp:hover{background:color-mix(in srgb,var(--fg) 10%,transparent);color:var(--fg)}
button.kbp:focus-visible{outline:2px solid var(--accent);outline-offset:1px}
.kbp-due.late{color:var(--danger);background:color-mix(in srgb,var(--danger) 12%,transparent)}
.kbp-due.today{color:color-mix(in srgb,var(--warn) 82%,var(--fg));background:color-mix(in srgb,var(--warn) 16%,transparent)}
.kbp-due.soon{color:var(--fg)}
.kbp-due.past{color:var(--muted);background:none;padding-inline:2px}
.kbp-steps.full{color:var(--ok);background:color-mix(in srgb,var(--ok) 12%,transparent)}
.kbp-tag{max-width:18ch;background:none;box-shadow:inset 0 0 0 1px var(--line);border-radius:99px;padding-inline:7px 8px}
.kbp-tag>i{flex:none;width:6px;height:6px;border-radius:50%;background:var(--tc,var(--accent))}
.kbp-who{color:color-mix(in srgb,var(--accent) 78%,var(--fg));background:var(--accent-soft);border-radius:99px;max-width:18ch}
@media (hover:none){.kbp{height:24px}}
`;

export function useBoardChips(): void {
  useStyles('kbp-css', BOARD_CHIP_CSS);
}
