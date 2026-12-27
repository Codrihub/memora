// The journal on Activity: who worked when on a day, what each sitting changed, and the changed
// text in a panel. The Activity page shows a lane per AI; an agent's own page a lane per day.

import { attr, esc, useStyles } from '../dom';
import { canUndo, actRowHTML, runUndo, useActivityStyles, wireActRows } from '../control/activity';
import { agentColor, avatarHTML } from '../control/agents';
import type { ActivityItem } from '../control/feed';
import { burstPredicate, isSystem, kindOf, plainText, predicate, problemOf, titleOf, type Kind } from '../control/sentence';
import { clock, closeDrawer, ICO, openDrawer } from '../control/ui';
import { hooks } from '../hooks';
import { lang, t, tn } from '../i18n';
import { skBlock } from '../ui/skeleton';
import { askRestoreVersion, fetchDiff, fetchVersion, loadHistory } from '../vault/history';
import { diffCounts, parseDiff, versionMs, type Version } from '../vault/history-model';
import { dayStart, daysOf, didChange, placeOf, shiftDay, sittingsOf, type Sitting, type Weight } from './journal-model';

const CSS = `
.jn-say{margin:0;font-size:15px;line-height:1.5;color:var(--text-2)}
.jn-say b{font-weight:600;color:var(--fg)}
.jn-say button{padding:0;border:0;background:none;font:inherit;font-weight:600;color:var(--danger);cursor:pointer;text-underline-offset:3px}
.jn-say button:hover{text-decoration:underline}
.jn-card{container:jnc/inline-size;min-width:0;background:var(--surface-1);border:1px solid var(--line);border-radius:var(--r14)}
.jn-days{display:flex;gap:8px;align-items:stretch;height:104px;padding:16px 20px 14px;border-bottom:1px solid var(--line)}
.jn-day{flex:1 1 0;min-width:0;display:flex;flex-direction:column;gap:7px;padding:0;border:0;border-radius:6px;background:none;color:var(--muted);font:inherit;font-size:12px;line-height:1.3;text-align:center;cursor:pointer}
.jn-day>i{flex:1;display:flex;align-items:flex-end}
.jn-day>i>u{display:block;width:100%;max-width:52px;margin:0 auto;min-height:3px;border-radius:5px;background:color-mix(in srgb,var(--fg) 13%,transparent);transition:background .15s}
.jn-day:hover>i>u{background:color-mix(in srgb,var(--fg) 24%,transparent)}
.jn-day[aria-pressed=true]{color:var(--fg);font-weight:600}
.jn-day[aria-pressed=true]>i>u{background:var(--primary)}
.jn-day:focus-visible{outline:2px solid var(--accent);outline-offset:3px}
.jn-day>span{white-space:nowrap;overflow:hidden}
.jn-days.many{gap:3px}
.jn-days.many .jn-day:not([aria-pressed=true]):not(.tick)>span{visibility:hidden}
.jn-days.many .jn-day>span{overflow:visible;display:flex;justify-content:center}
.jn-days.many .jn-day:first-child>span{justify-content:flex-start}
.jn-days.many .jn-day:last-child>span{justify-content:flex-end}
.jn-tight{display:none}
.jn-lanes{--who:148px;padding:12px 20px 14px}
.jn-ax,.jn-lg{margin-inline-start:var(--who);font-size:11.5px;color:var(--muted);font-variant-numeric:tabular-nums}
.jn-ax{position:relative;height:18px;direction:ltr}
[dir=rtl] .jn-ax{margin:0 var(--who) 0 0}
[dir=rtl] .jn-s>.go .cc-i{transform:scaleX(-1)}
.jn-ax span{position:absolute;transform:translateX(-50%)}
.jn-ax span:first-child{transform:none}.jn-ax span:last-child{transform:translateX(-100%)}
.jn-ln{display:flex;align-items:center;min-height:42px;border-top:1px solid var(--line)}
.jn-who{display:flex;align-items:center;gap:10px;flex:none;width:var(--who);min-width:0;padding:0;padding-inline-end:10px;border:0;background:none;color:var(--fg);font:inherit;font-size:13.5px;font-weight:550;text-align:start}
button.jn-who{cursor:pointer}
button.jn-who:hover b{text-decoration:underline;text-underline-offset:3px}
button.jn-who:focus-visible{outline:2px solid var(--accent);outline-offset:-2px;border-radius:8px}
.jn-who b{font-weight:inherit;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.jn-ln.on .jn-who{font-weight:650}
.jn-tk{position:relative;flex:1;min-width:0;align-self:stretch;direction:ltr;background:linear-gradient(90deg,transparent calc(100% - 1px),var(--line) 0) 0 0/12.5% 100%}
.jn-bk{position:absolute;top:0;bottom:0;padding:0;border:0;background:none;cursor:pointer;min-width:9px}
.jn-bk::before{content:"";position:absolute;inset:9px 0;border-radius:5px;background:var(--ag);transition:filter .15s}
.jn-bk.look::before{opacity:.32}
.jn-bk:hover::before{filter:brightness(1.12);box-shadow:0 0 0 3px color-mix(in srgb,var(--ag) 24%,transparent)}
.jn-bk:focus-visible{outline:0}.jn-bk:focus-visible::before{outline:2px solid var(--accent);outline-offset:2px}
.jn-now{position:absolute;top:0;bottom:0;width:1.5px;background:var(--fg);opacity:.45;pointer-events:none}
.jn-lg{display:flex;flex-wrap:wrap;gap:4px 18px;padding-top:10px;border-top:0;font-size:12px}
.jn-lg span{display:inline-flex;align-items:center;gap:7px}
.jn-lg i{width:10px;height:10px;border-radius:3px;background:var(--muted)}
.jn-lg i.look{opacity:.35}
.jn-days:last-child{border-bottom:0}
.days .jn-ln:not(.on) .jn-who{color:var(--text-2)}
.jn-grid{display:grid;grid-template-columns:minmax(0,1fr) 348px;gap:20px 32px;align-items:start}
.jn-side{display:flex;flex-direction:column;gap:20px;min-width:0}
.jn-h{display:flex;align-items:baseline;gap:10px;margin:8px 0 4px}
.jn-h h2{margin:0;font-size:16px;font-weight:620;letter-spacing:-.01em}
.jn-h span{font-size:13px;color:var(--muted)}
.jn-s{display:grid;grid-template-columns:36px minmax(0,1fr) 16px;gap:14px;width:100%;padding:16px 10px;margin-inline:-10px;width:calc(100% + 20px);border:0;border-radius:12px;background:none;color:var(--fg);font:inherit;text-align:start;cursor:pointer;position:relative;transition:background .12s}
.jn-s+.jn-s::before{content:"";position:absolute;top:0;left:10px;right:10px;border-top:1px solid var(--line)}
.jn-s:hover{background:var(--hover)}
.jn-s:hover::before,.jn-s:hover+.jn-s::before{border-color:transparent}
.jn-s:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.jn-s>.go{align-self:center;color:var(--text-3)}
.jn-s:hover>.go{color:var(--fg)}
.jn-s>.go .cc-i{width:16px;height:16px}
.jn-m{min-width:0;display:block}
.jn-l1{display:flex;flex-wrap:wrap;align-items:baseline;gap:2px 9px}
.jn-l1 b{font-size:14.5px;font-weight:620}
.jn-l1 time{font-size:12.5px;color:var(--muted);font-variant-numeric:tabular-nums}
.jn-run{display:inline-flex;align-items:center;gap:6px;font-size:12.5px;color:var(--fg)}
.jn-run::before{content:"";width:6px;height:6px;border-radius:50%;background:var(--ok);box-shadow:0 0 0 3px var(--ok-soft)}
.jn-p{display:block;margin-top:1px;font-size:14px;line-height:1.5;color:var(--text-2);overflow-wrap:anywhere}
.jn-l1>.jn-p{margin:0;font-size:14.5px;font-weight:580;color:var(--fg)}
.jn-c{display:flex;flex-wrap:wrap;gap:6px;margin-top:9px}
.jn-c>span{display:inline-flex;align-items:center;gap:6px;max-width:100%;height:27px;padding:0 10px 0 8px;border-radius:8px;background:color-mix(in srgb,var(--fg) 6%,transparent);font-size:12.5px;font-weight:520;color:var(--fg)}
.jn-c>span>em{font-style:normal;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.jn-c .cc-i{width:13px;height:13px;flex:none;color:var(--muted)}
.jn-r{display:block;margin-top:7px;font-size:12.5px;color:var(--muted)}
.jn-r .bad{color:var(--danger);font-weight:550}
.jn-t{width:44px;font-size:13px;line-height:22px;color:var(--muted);font-variant-numeric:tabular-nums}
.jn-s.day{grid-template-columns:44px minmax(0,1fr) 16px}
.jn-empty{padding:28px 0;font-size:14px;color:var(--muted)}
.jn-more{margin-top:10px}

.cc-drawer.jn-d{width:min(560px,100vw)}
.jn-d .cc-drawer-h h3{white-space:normal}
.jn-ch{padding:16px 0;border-top:1px solid var(--line)}
.jn-ch:first-child{padding-top:0;border-top:0}
.jn-chh{display:flex;align-items:center;gap:10px;min-width:0;min-height:32px}
.jn-chh>button:first-child{display:flex;align-items:center;gap:9px;flex:1;min-width:0;padding:4px 0;border:0;background:none;color:var(--fg);font:inherit;font-size:14.5px;font-weight:600;text-align:start;cursor:pointer}
.jn-chh>button:first-child span{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.jn-chh>button:first-child:hover span{text-decoration:underline;text-underline-offset:3px}
.jn-chh .cc-i{width:15px;height:15px;flex:none;color:var(--muted)}
.jn-pm{display:inline-flex;gap:7px;font-size:13px;font-weight:580;font-variant-numeric:tabular-nums}
.jn-pm .a{color:var(--ok)}.jn-pm .d{color:var(--danger)}
.jn-lns{display:grid;gap:3px;margin-top:8px;font-size:13.5px;line-height:1.55}
.jn-lns p{margin:0;padding:6px 12px;border-radius:8px;white-space:pre-wrap;overflow-wrap:anywhere}
.jn-lns .add{background:color-mix(in srgb,var(--ok) 12%,transparent)}
.jn-lns .del{background:color-mix(in srgb,var(--danger) 10%,transparent);color:var(--muted);text-decoration:line-through;text-decoration-color:color-mix(in srgb,var(--danger) 55%,transparent)}
.jn-lns :is(ins,del){text-decoration:inherit}
.jn-lns .gap{height:1px;padding:0;margin:5px 0;background:var(--line)}
.jn-note{margin:7px 0 0;font-size:13px;line-height:1.5;color:var(--muted)}
.jn-acts{display:flex;flex-wrap:wrap;gap:6px;margin-top:10px}
.jn-d h4{margin:22px 0 8px;font-size:13.5px;font-weight:600}
.jn-reads{display:flex;flex-wrap:wrap;gap:6px}
.jn-reads button{max-width:100%;height:30px;padding:0 11px;border:1px solid var(--line);border-radius:8px;background:none;color:var(--fg);font:inherit;font-size:12.5px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;cursor:pointer}
.jn-reads button:hover{background:var(--hover)}
.jn-steps{margin-top:20px;border-top:1px solid var(--line)}
.jn-steps summary{display:flex;align-items:center;gap:8px;padding:14px 0 10px;font-size:13.5px;font-weight:600;cursor:pointer;list-style:none}
.jn-steps summary::-webkit-details-marker{display:none}
.jn-steps summary::after{content:"";width:7px;height:7px;margin-inline:auto 6px;border:solid var(--muted);border-width:0 1.6px 1.6px 0;transform:rotate(45deg);transition:transform .2s}
.jn-steps[open] summary::after{transform:rotate(225deg)}
.jn-steps summary span{font-weight:400;color:var(--muted)}

/* The cards under the journal: two columns that end together, the agents beside the two shorter cards. */
.jn-grid.stack{grid-template-columns:minmax(0,1fr)}
.jn-grid.stack>.jn-side{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));align-items:stretch}
.jn-grid.stack .ax-agents{grid-row:span 2}
.jn-grid.stack :is(.ax-probs,.at-probs){grid-column:1/-1}
.jn-grid.stack.thin>.jn-side{display:flex;gap:16px}
@container jnc (max-width:620px){
  .jn-days{height:88px;gap:6px;padding:14px 14px 12px}
  .jn-lanes{--who:44px;padding:10px 14px 12px}
  .jn-lanes.days{--who:52px}
  .jn-wide{display:none}
  .jn-tight{display:inline}
  .jn-who{padding:0}
  .jn-who .ag-av~b{display:none}
  .jn-who.d{font-size:12.5px}
  .jn-ax span:nth-child(even){display:none}
  .jn-tk{background-size:25% 100%}
}
@media (prefers-reduced-motion:reduce){.jn-steps summary::after{transition:none}}
`;

/** Sittings before Show more. */
const PAGE = 12;
/** Days in the strip, and lanes of an agent's own page. */
const STRIP = 30;
const OWN_DAYS = 8;
/** Changed notes whose text is fetched when a sitting opens, and lines shown of each at first. */
const NOTES = 12;
const LINES = 14;

const CHEV = '<svg class="cc-i" viewBox="0 0 24 24" aria-hidden="true"><path d="m9 6 6 6-6 6"/></svg>';
const CHANGES: readonly Kind[] = ['created', 'edited', 'moved', 'trashed', 'deleted', 'restored', 'pinned'];

function weigh(it: ActivityItem): Weight {
  if (problemOf(it)) return 'problem';
  return CHANGES.includes(kindOf(it)) ? 'change' : 'look';
}

/** Rows of an AI; a person's own calls through a tool are not. */
const byAI = (x: ActivityItem): boolean => !isSystem(x) && (x.raw.actor_kind ? x.raw.actor_kind === 'agent' : x.source === 'agent');
const upper = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);
const date = (day: number, o: Intl.DateTimeFormatOptions): string => new Date(day * 1000).toLocaleDateString(`${lang()}-u-ca-gregory-nu-latn`, o);

function dayName(day: number): string {
  const today = dayStart(Date.now() / 1000);
  if (day === today) return t('Today');
  if (day === shiftDay(today, -1)) return t('Yesterday');
  return date(day, { weekday: 'long', day: 'numeric', month: 'long' });
}

/** The weekday of a bar or lane, or the date once a week has passed; today says so where its word fits. */
function dayLabel(day: number): string {
  const today = dayStart(Date.now() / 1000);
  const short = esc(date(day, day < shiftDay(today, -7) ? { day: 'numeric', month: 'short' } : { weekday: 'short' }));
  return day === today ? `<span class="jn-wide">${esc(t('Today'))}</span><span class="jn-tight">${short}</span>` : short;
}

const span = (s: Sitting): string => (clock(s.from) === clock(s.to) ? clock(s.from) : `${clock(s.from)} – ${clock(s.to)}`);

/** What a sitting did, one phrase per kind of action: "edited 3 notes in Projects, moved 1 note". */
function phrases(s: Sitting, of: Weight): string {
  const kinds = new Map<string, ActivityItem[]>();
  for (const x of s.items) {
    if (weigh(x) !== of) continue;
    const k = kindOf(x) + (kindOf(x) === 'read' && x.action !== 'read_memory' ? ':browse' : '');
    (kinds.get(k) || kinds.set(k, []).get(k)!).push(x);
  }
  return [...kinds.values()]
    .sort((a, b) => b.length - a.length)
    .slice(0, 3)
    .map((items) => plainText(burstPredicate({ items, it: items[0], kind: kindOf(items[0]), span: 0 })))
    .join(', ');
}

/** The sitting in one line: its changes, else what it looked at, else what it tried. */
function lineOf(s: Sitting): string {
  const tried = s.items.find((x) => weigh(x) === 'problem');
  return upper(phrases(s, 'change') || phrases(s, 'look') || (tried ? plainText(predicate(tried)) : ''));
}

export interface JournalData {
  /** The page's rows in its range, newest first. */
  rows: ActivityItem[];
  since: number;
  until: number;
  /** A lane per AI on the chosen day, or per day of one AI. */
  by: 'agent' | 'day';
}

/** The journal of one page: its chosen day and the sittings on screen. */
export class Journal {
  private day = 0;
  private shown = PAGE;
  private all: Sitting[] = [];

  constructor(
    private readonly lanes: HTMLElement,
    private readonly list: HTMLElement,
    private readonly redraw: () => void,
  ) {
    useStyles('journal-css', CSS);
    useActivityStyles();
    const click = (e: Event): void => {
      const el = (e.target as HTMLElement).closest<HTMLElement>('[data-day],[data-sit],[data-more]');
      if (!el) return;
      if (el.dataset.sit) {
        const s = this.all.find((x) => x.id === el.dataset.sit);
        if (s) openSitting(s, this.redraw);
      } else if (el.dataset.day) {
        this.day = Number(el.dataset.day);
        this.shown = PAGE;
        this.redraw();
      } else {
        this.shown += PAGE;
        this.redraw();
      }
    };
    lanes.addEventListener('click', click);
    list.addEventListener('click', click);
  }

  skeleton(): void {
    this.lanes.innerHTML = `<div class="jn-lanes">${skBlock('100%', 150)}</div>`;
    this.list.innerHTML = `<div class="jn-empty">${skBlock('100%', 220)}</div>`;
  }

  /** The AIs and notes of the whole range, for the sentence above it. */
  paint(d: JournalData): { ais: number; notes: number } {
    const now = Date.now() / 1000;
    const until = Math.min(Number.isFinite(d.until) ? d.until - 1 : now, now);
    this.all = sittingsOf(d.rows.filter(byAI), weigh);
    const days = daysOf(d.since, until, STRIP);
    // The chosen day while the range holds it, else the latest one with something on it.
    if (!days.includes(this.day)) this.day = this.all.length ? dayStart(this.all[0].from) : days[days.length - 1];
    const here = this.all.filter((s) => dayStart(s.from) === this.day);
    // Rows that come in live must not take the keyboard away from the bar or sitting it is on.
    const at = document.activeElement as HTMLElement | null;
    const box = at && [this.lanes, this.list].find((x) => x.contains(at));
    const some = this.all.length > 0;
    this.lanes.hidden = !some;
    // An agent's own page needs the bars only for the days its lanes leave out.
    const strip = d.by === 'agent' || days.length > OWN_DAYS ? this.strip(days) : '';
    this.lanes.innerHTML = some ? strip + (d.by === 'agent' ? this.agentLanes(here) : this.dayLanes(days)) : '';
    this.list.innerHTML = this.listHTML(here, d.by);
    if (box) {
      const { day, sit } = at.dataset;
      const same = [...box.querySelectorAll<HTMLElement>('[data-day],[data-sit]')].find((x) => (day ? x.dataset.day === day : !!sit && x.dataset.sit === sit));
      same?.focus({ preventScroll: true });
    }
    const changed = this.all.filter((s) => didChange(s, weigh));
    return { ais: new Set(changed.map((s) => s.kid || s.who)).size, notes: new Set(changed.flatMap((s) => s.changed)).size };
  }

  private strip(days: number[]): string {
    if (days.length < 2) return '';
    const n = days.map((day) => new Set(this.all.filter((s) => dayStart(s.from) === day).flatMap((s) => s.changed)).size);
    const max = Math.max(1, ...n);
    const many = days.length > 10;
    return `<div class="jn-days${many ? ' many' : ''}" role="group" aria-label="${attr(t('Time'))}">${days
      .map((day, i) => {
        const label = many ? esc(date(day, { day: 'numeric', month: 'short' })) : dayLabel(day);
        const said = `${dayName(day)}: ${tn(n[i], '{n} note changed', '{n} notes changed')}`;
        // On a long strip a few dates stand for the rest, clear of the chosen one.
        const tick = many && (days.length - 1 - i) % 7 === 0 && Math.abs(i - days.indexOf(this.day)) > 4;
        return `<button type="button" class="jn-day${tick ? ' tick' : ''}" data-day="${day}" aria-pressed="${day === this.day}" aria-label="${attr(said)}" title="${attr(said)}"><i><u style="height:${Math.round(
          (n[i] / max) * 100,
        )}%"></u></i><span>${label}</span></button>`;
      })
      .join('')}</div>`;
  }

  private agentLanes(here: Sitting[]): string {
    const lanes = new Map<string, Sitting[]>();
    for (const s of here) (lanes.get(s.kid || s.who) || lanes.set(s.kid || s.who, []).get(s.kid || s.who)!).push(s);
    const rows = [...lanes.values()].map((ss) => {
      const { who, kid } = ss[0];
      const label = `${avatarHTML(who, 28, ss.some((s) => s.running) ? 'live' : '', kid)}<b>${esc(who)}</b>`;
      const lead = kid ? `<button type="button" class="jn-who" data-kid="${attr(kid)}" title="${attr(t("Open {name}'s page", { name: who }))}">${label}</button>` : `<span class="jn-who">${label}</span>`;
      return this.lane(lead, ss, this.day);
    });
    return this.frame(rows, '');
  }

  private dayLanes(days: number[]): string {
    // The latest days, or those around the chosen one when it is older.
    const end = Math.max(OWN_DAYS, Math.min(days.length, days.length - days.indexOf(this.day) <= OWN_DAYS ? days.length : days.indexOf(this.day) + OWN_DAYS / 2));
    const rows = days
      .slice(Math.max(0, end - OWN_DAYS), end)
      .reverse()
      .map((day) =>
        this.lane(
          `<button type="button" class="jn-who d" data-day="${day}" aria-pressed="${day === this.day}" title="${attr(dayName(day))}"><b>${dayLabel(day)}</b></button>`,
          this.all.filter((s) => dayStart(s.from) === day),
          day,
        ),
      );
    return this.frame(rows, ' days');
  }

  private lane(lead: string, ss: Sitting[], day: number): string {
    const now = Date.now() / 1000;
    const today = dayStart(now) === day;
    return `<div class="jn-ln${day === this.day && lead.includes('data-day') ? ' on' : ''}">${lead}<div class="jn-tk">${ss
      .map((s) => {
        const p = placeOf(s, day);
        const change = didChange(s, weigh);
        const said = `${s.who}, ${span(s)}: ${lineOf(s)}`;
        return `<button type="button" class="jn-bk${change ? '' : ' look'}" data-sit="${attr(s.id)}" style="left:min(${(p.left * 100).toFixed(2)}%,calc(100% - 9px));width:${(p.width * 100).toFixed(2)}%;--ag:${agentColor(s.who, s.kid)}" aria-label="${attr(
          said,
        )}" title="${attr(said)}"></button>`;
      })
      .join('')}${today ? `<i class="jn-now" style="left:${(placeOf({ from: now, to: now }, day).left * 100).toFixed(2)}%"></i>` : ''}</div></div>`;
  }

  private frame(rows: string[], cls: string): string {
    if (!rows.length) return '';
    const hours = [0, 3, 6, 9, 12, 15, 18, 21, 24];
    return `<div class="jn-lanes${cls}"><div class="jn-ax" aria-hidden="true">${hours.map((h) => `<span style="left:${(h / 24) * 100}%">${String(h).padStart(2, '0')}</span>`).join('')}</div>${rows.join('')}
      <div class="jn-lg"><span><i></i>${t('changed notes')}</span><span><i class="look"></i>${t('only looked')}</span></div></div>`;
  }

  private listHTML(here: Sitting[], by: JournalData['by']): string {
    if (!this.all.length) return `<p class="jn-empty">${t('Nothing in this range')}</p>`;
    const notes = new Set(here.flatMap((s) => s.changed)).size;
    const head = `<div class="jn-h"><h2>${esc(dayName(this.day))}</h2>${notes ? `<span>${tn(notes, '{n} note changed', '{n} notes changed')}</span>` : ''}</div>`;
    if (!here.length) return `${head}<p class="jn-empty">${t('Nothing happened on this day.')}</p>`;
    const left = here.length - this.shown;
    return `${head}${here
      .slice(0, this.shown)
      .map((s) => sittingHTML(s, by))
      .join('')}${left > 0 ? `<button type="button" class="btn ghost jn-more" data-more>${t('Show {n} more', { n: left })}</button>` : ''}`;
  }
}

function sittingHTML(s: Sitting, by: JournalData['by']): string {
  const change = phrases(s, 'change');
  const look = phrases(s, 'look');
  const main = lineOf(s);
  const asked = s.items.map((x) => x.raw.for).find((f): f is string => typeof f === 'string' && !!f);
  const rest = [
    s.problems ? `<span class="bad">${tn(s.problems, '{n} problem', '{n} problems')}</span>` : '',
    change && look ? esc(upper(look)) : '',
    asked ? esc(upper(t('for {name}', { name: asked }))) : '',
  ].filter(Boolean);
  const shown = s.changed.slice(0, 3);
  const chips = shown.length
    ? `<span class="jn-c">${shown.map((p) => `<span>${ICO.note}<em>${esc(titleOf(p))}</em></span>`).join('')}${s.changed.length > 3 ? `<span><em>+${s.changed.length - 3}</em></span>` : ''}</span>`
    : '';
  const run = s.running ? `<span class="jn-run">${t('Working now')}</span>` : '';
  const said = `<span class="jn-p">${esc(main)}</span>`;
  return `<button type="button" class="jn-s${by === 'day' ? ' day' : ''}" data-sit="${attr(s.id)}">${
    by === 'day' ? `<span class="jn-t">${clock(s.from)}</span>` : avatarHTML(s.who, 36, s.running ? 'live' : '', s.kid)
  }<span class="jn-m">${by === 'day' ? `<span class="jn-l1">${said}${run}</span>` : `<span class="jn-l1"><b>${esc(s.who)}</b><time>${span(s)}</time>${run}</span>${said}`}${chips}${
    rest.length ? `<span class="jn-r">${rest.join(' · ')}</span>` : ''
  }</span><span class="go">${CHEV}</span></button>`;
}

// ---- the panel: the text a sitting changed ----

interface Change {
  /** Lines of the diff, or of a note that is new. */
  lines: { kind: string; text: string }[];
  fresh: boolean;
  /** The version before the sitting, to go back to. */
  before: Version | null;
  /** The note changed again after the sitting. */
  later: boolean;
}

/** What `s` changed in the note at `path`, from the note's history; null when the history has nothing of it. */
async function changeOf(path: string, s: Sitting): Promise<Change | null> {
  const r = await loadHistory(path);
  if ('off' in r) throw new Error(t('Version history is off'));
  if ('error' in r) throw new Error(r.error);
  const vs = r.list.versions;
  // A save is written a moment after its call.
  const near = vs.filter((v) => !v.owner && versionMs(v) / 1000 >= s.from - 5 && versionMs(v) / 1000 <= s.to + 60);
  const own = near.filter((v) => v.author === s.who);
  const mine = own.length ? own : near;
  if (!mine.length) return null;
  const last = mine[0];
  const first = mine[mine.length - 1];
  const before = vs.find((v) => v.version === first.version - 1) || null;
  const later = last.version < last.total;
  if (!before) {
    const text = (await fetchVersion(path, last.rev)).content;
    return { lines: text.trimEnd().split('\n').map((x) => ({ kind: 'add', text: x })), fresh: true, before, later };
  }
  return { lines: parseDiff(await fetchDiff(path, before.rev, last.rev)), fresh: false, before, later };
}

function linesHTML(lines: Change['lines'], max: number): { html: string; left: number } {
  // Unchanged lines only say where a change sits: a thin rule does that with less to read.
  const out: string[] = [];
  let n = 0;
  let left = 0;
  let gap = false;
  for (const l of lines) {
    if (l.kind !== 'add' && l.kind !== 'del') {
      gap = out.length > 0;
      continue;
    }
    if (!l.text.trim()) continue;
    if (n >= max) {
      left++;
      continue;
    }
    if (gap) out.push('<div class="gap"></div>');
    gap = false;
    const tag = l.kind === 'add' ? 'ins' : 'del';
    out.push(`<p class="${l.kind}"><${tag}>${esc(l.text)}</${tag}></p>`);
    n++;
  }
  return { html: out.join(''), left };
}

function openSitting(s: Sitting, redraw: () => void): void {
  const main = lineOf(s);
  const notes = s.changed.slice(0, NOTES);
  const steps = s.items.slice(0, 200);
  const d = openDrawer({
    title: main,
    sub: `${s.who}, ${dayName(dayStart(s.from))}, ${span(s)}`,
    lead: avatarHTML(s.who, 40, s.running ? 'live' : '', s.kid),
    body: `${
      notes.length
        ? notes
            .map(
              (p, i) => `<section class="jn-ch" data-i="${i}"><div class="jn-chh"><button type="button" data-note="${attr(p)}" title="${attr(p)}">${ICO.note}<span>${esc(titleOf(p))}</span></button><span class="jn-pm"></span></div>
          <div data-b>${skBlock('100%', 44)}</div></section>`,
            )
            .join('')
        : `<p class="jn-note">${t('No note was changed.')}</p>`
    }${s.changed.length > notes.length ? `<p class="jn-note">+${s.changed.length - notes.length}</p>` : ''}
      ${s.read.length ? `<h4>${t('Read along the way')}</h4><div class="jn-reads">${s.read.slice(0, 24).map((p) => `<button type="button" data-note="${attr(p)}" title="${attr(p)}">${esc(titleOf(p))}</button>`).join('')}</div>` : ''}
      <details class="jn-steps"${notes.length ? '' : ' open'}><summary>${t('Every step')} <span>${s.items.length}</span></summary><div data-steps>${steps.map((x) => actRowHTML(x, { undo: canUndo(x) })).join('')}</div></details>`,
  });
  d.classList.add('jn-d');
  d.addEventListener('click', (e) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>('[data-note]');
    if (!el || el.closest('[data-steps]')) return;
    closeDrawer();
    hooks.openNote(el.dataset.note!);
  });
  wireActRows(d.querySelector<HTMLElement>('[data-steps]')!, (id) => s.items.find((x) => x.id === id), undefined, { onUndo: (it) => void runUndo(it).then(redraw) });
  notes.forEach((p, i) => void fill(d.querySelector<HTMLElement>(`.jn-ch[data-i="${i}"]`)!, p, s));
}

async function fill(sec: HTMLElement, path: string, s: Sitting): Promise<void> {
  const box = sec.querySelector<HTMLElement>('[data-b]')!;
  const say = (text: string): void => {
    box.innerHTML = `<p class="jn-note">${esc(text)}</p>`;
  };
  let c: Change | null;
  try {
    c = await changeOf(path, s);
  } catch (e) {
    return say(t('Its text cannot be compared: {error}', { error: (e as Error).message }));
  }
  if (!c) return say(t('Its text did not change, or it has moved since.'));
  const { add, del } = diffCounts(c.lines as Parameters<typeof diffCounts>[0]);
  sec.querySelector('.jn-pm')!.innerHTML = `${add ? `<span class="a">+${add}</span>` : ''}${del ? `<span class="d">−${del}</span>` : ''}`;
  const { before } = c;
  const draw = (max: number): void => {
    const l = linesHTML(c.lines, max);
    const notes = [c.fresh ? t('New note') + '.' : '', c.later ? t('It changed again after this.') : ''].filter(Boolean).join(' ');
    box.innerHTML = `${l.html ? `<div class="jn-lns">${l.html}</div>` : `<p class="jn-note">${t('Its text did not change, or it has moved since.')}</p>`}${notes ? `<p class="jn-note">${esc(notes)}</p>` : ''}
      <div class="jn-acts">${l.left ? `<button type="button" class="btn sm ghost" data-all>${t('Show {n} more', { n: l.left })}</button>` : ''}${
        before && l.html ? `<button type="button" class="btn sm" data-back>${t('Go back to before this')}</button>` : ''
      }</div>`;
    box.querySelector<HTMLElement>('[data-all]')?.addEventListener('click', () => draw(Infinity));
    box.querySelector<HTMLElement>('[data-back]')?.addEventListener('click', () => {
      closeDrawer();
      askRestoreVersion(path, before!, () => hooks.refreshVault());
    });
  };
  draw(LINES);
}

/** Below these widths of the journal and its cards, in px: cards under it, and in one column. */
const BESIDE = 900;
const PAIRED = 640;

/** Put the cards beside the journal only where both fill their column: not on a narrow page, and not
 *  while the journal is much shorter than the cards, which would leave a hole under it. */
export function settleCards(root: HTMLElement): void {
  const grid = root.querySelector<HTMLElement>('.jn-grid');
  const [main, side] = grid ? (Array.from(grid.children) as HTMLElement[]) : [];
  if (!grid || !main || !side) return;
  let width = 0;
  let frame = 0;
  const fit = (): void => {
    frame = 0;
    const w = grid.clientWidth;
    if (!w) return;
    width = w;
    grid.classList.toggle('thin', w < PAIRED);
    grid.classList.toggle('stack', w < BESIDE);
    if (w >= BESIDE) grid.classList.toggle('stack', main.offsetHeight < side.offsetHeight * 0.6);
  };
  const size = new ResizeObserver(() => {
    if (!grid.isConnected) {
      size.disconnect();
      drawn.disconnect();
    } else if (grid.clientWidth !== width) fit();
  });
  // Drawn again: measured again, but never while the reader has an entry open.
  const drawn = new MutationObserver(() => {
    if (!frame && !main.querySelector('[aria-expanded=true],details[open]')) frame = requestAnimationFrame(fit);
  });
  fit();
  size.observe(grid);
  drawn.observe(grid, { childList: true, subtree: true });
}
