// The card panel: open, add or edit a card with fields instead of raw text. A side panel on desktops
// (a full sheet on tablets and phones, the app's Modal) with the card's title large on top, then its
// properties as label and value rows you click to change (Status: the lane and done; Due; Time; Tags;
// Linked notes; Assignee, the `@name` it mentions; Color), then its checklist and its notes. Every
// change is written back into the card's own text in the board format (card-text.ts), so text nobody
// touched comes back byte for byte. Every list opens in the panel's own flow, so nothing floats under
// the keyboard or out of the sheet. Enter in the title saves, Esc closes, J and K (or Alt with the
// up and down arrows) open the next or previous card, saving this one first.

import { attr, esc, useStyles } from '../dom';
import { t, tn } from '../i18n';
import { Modal } from '../modal';
import { allNotes, isBoard, noteTitle } from '../state';
import { finder, localFind, noteRowHtml, type FindResult } from '../find';
import { CHIP_ICONS, useChips } from '../ui/chips';
import { colorPickHTML, wireColorPick } from '../ui/color-pick';
import { icon } from '../ui/icons';
import { parseCard, writeCard, type CardFields, type CardSettings } from './card-text';
import { vaultTagCounts } from './tags';

/** What the panel hands back to save. */
export interface CardResult {
  text: string;
  checked: boolean;
  lane: number;
  color: string;
}

export interface CardFormOpts {
  /** The card's text and done state ('' and false for a new card; a new card may start with text). */
  text: string;
  checked: boolean;
  /** The card's own colour ('' for none). */
  color: string;
  lane: number;
  lanes: { index: number; title: string }[];
  settings: CardSettings;
  /** Tags already on the board, offered with the vault's. */
  boardTags: string[];
  /** Names already mentioned on the board, offered as assignees. */
  people?: string[];
  isNew: boolean;
  /** The board the card is on: never offered as a linked note. */
  self?: string;
  /** Where the card is among the cards on screen, for "3 of 12". */
  place?: { n: number; total: number };
  save(r: CardResult): void;
  /** Open the next (1) or previous (-1) card, saving this one first when `r` is given. False when
   *  there is none that way. */
  step?(dir: 1 | -1, r: CardResult | null): boolean;
  archive?(): void;
  remove?(): void;
}

const CSS = `
.modal:has(.cf){overflow-x:hidden}
.modal-body:has(>.cf){min-width:0;overflow-x:hidden;padding-top:16px}
@media (min-width:761px){.modal.side:has(>.modal-body>.cf){width:min(540px,100vw)}}
@media (min-width:761px) and (max-width:1023px){.modal.side:has(>.modal-body>.cf){width:100vw;border-radius:0;border-inline-start:0}}
@media (max-width:760px){:root:not(.kb-open) .modal:has(>.modal-body>.cf){max-height:calc(100dvh - 12px)}}
.cf{display:flex;flex-direction:column;gap:20px;min-width:0;max-width:100%}
.cf *{box-sizing:border-box}
/* No icon in the panel can grow past its row, whatever its own class says. */
:where(.cf) svg{width:18px;height:18px;flex:none}
.cf-add .ch-ic{width:16px;height:16px;color:var(--muted)}
.cf-title{display:block;width:100%;min-height:40px;resize:none;overflow:hidden;font:inherit;font-size:21px;font-weight:650;line-height:1.35;letter-spacing:-.01em;
  padding:6px 8px;margin:0 -8px;width:calc(100% + 16px);border:1px solid transparent;border-radius:10px;background:none;color:var(--fg)}
.cf-title::placeholder{color:var(--muted);font-weight:550}
.cf-title:hover{background:var(--hover)}
.cf-title:focus{outline:none;background:var(--surface-1);border-color:var(--accent);box-shadow:0 0 0 3px var(--accent-soft)}
/* Properties: a label on the left, its value on the right; a click on the value changes it. */
.cf-props{display:flex;flex-direction:column;gap:2px;min-width:0}
.cf-row{display:grid;grid-template-columns:128px minmax(0,1fr);align-items:start;gap:4px 10px;min-width:0}
.cf-k{display:flex;align-items:center;gap:8px;min-height:36px;font-size:13px;font-weight:500;color:var(--muted);min-width:0}
.cf-k svg{width:16px;height:16px}
.cf-k>span{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.cf-v{display:flex;flex-direction:column;gap:6px;min-width:0}
.cf-line{display:flex;align-items:center;gap:6px;min-width:0;flex-wrap:wrap}
.cf-sec{display:flex;flex-direction:column;gap:8px;min-width:0}
.cf-sh{display:flex;align-items:center;gap:8px;font-size:12.5px;font-weight:650;letter-spacing:.01em;color:var(--text-2)}
.cf-sec+.cf-sec,.cf-props+.cf-sec{padding-top:16px;border-top:1px solid var(--line)}
.cf-notes{display:block;width:100%;min-height:76px;max-height:44dvh;resize:vertical;font:inherit;font-size:14.5px;line-height:1.55;padding:9px 11px;
  border:1px solid var(--line);border-radius:10px;background:var(--surface-1);color:var(--fg)}
.cf-notes:hover{border-color:var(--line-strong)}
.cf-notes:focus,.cf-in:focus-within,.cf-btn:focus-visible,.cf-opt:focus-visible,.cf-day:focus-visible,.cf-q:focus-visible,.cf-tm:focus-visible,.cf-sw:focus-visible{
  outline:none;border-color:var(--accent);box-shadow:0 0 0 3px var(--accent-soft)}
/* A value that opens a list below it: flat until pointed at. */
.cf-btn{display:flex;align-items:center;gap:8px;width:100%;min-width:0;min-height:36px;padding:0 10px;border:1px solid transparent;border-radius:9px;
  background:none;color:var(--fg);font:inherit;font-size:14px;text-align:start;cursor:pointer}
.cf-btn:hover{background:var(--hover)}
.cf-btn[aria-expanded=true]{border-color:var(--accent);box-shadow:0 0 0 3px var(--accent-soft)}
.cf-btn[aria-disabled=true]{cursor:default;color:var(--muted)}
.cf-btn[aria-disabled=true]:hover{background:none}
.cf-btn>span{flex:1 1 auto;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.cf-btn>span.muted{color:var(--muted)}
.cf-btn .cf-ic{flex:none;width:16px;height:16px;color:var(--muted)}
.cf-chev{flex:none;width:15px;height:15px;color:var(--muted);transition:transform .18s;opacity:0}
.cf-btn:hover .cf-chev,.cf-btn:focus-visible .cf-chev,.cf-btn[aria-expanded=true] .cf-chev{opacity:1}
.cf-btn[aria-expanded=true] .cf-chev{transform:rotate(180deg)}
@media (hover:none){.cf-chev{opacity:1}}
.cf-x{display:grid;place-items:center;flex:none;width:26px;height:26px;padding:0;border:0;border-radius:7px;background:none;color:var(--muted);cursor:pointer}
.cf-x:hover{background:var(--hover);color:var(--fg)}
.cf-x svg{width:13px;height:13px}
.cf-x[hidden]{display:none}
.cf-line>.cf-btn{flex:1 1 160px}
/* Done: a switch beside the lane. */
.cf-sw{display:inline-flex;align-items:center;gap:9px;flex:none;min-height:36px;padding:0 12px 0 8px;border:1px solid transparent;border-radius:9px;
  background:none;color:var(--fg);font:inherit;font-size:14px;cursor:pointer}
.cf-sw:hover{background:var(--hover)}
.cf-sw i{position:relative;width:32px;height:18px;border-radius:9px;background:var(--line-strong);transition:background .18s;flex:none}
.cf-sw i::after{content:"";position:absolute;top:2px;inset-inline-start:2px;width:14px;height:14px;border-radius:50%;background:#fff;box-shadow:0 1px 3px rgba(0,0,0,.25);transition:transform .18s}
.cf-sw[aria-checked=true] i{background:var(--accent)}
.cf-sw[aria-checked=true] i::after{transform:translateX(14px)}
[dir=rtl] .cf-sw[aria-checked=true] i::after{transform:translateX(-14px)}
/* Lists that open in the panel's flow. */
.cf-pop{display:flex;flex-direction:column;gap:2px;padding:4px;border:1px solid var(--line);border-radius:12px;background:var(--panel);
  min-width:0;max-height:260px;overflow-y:auto;overscroll-behavior:contain}
.cf-pop[hidden]{display:none}
.cf-opt{display:flex;align-items:center;gap:10px;width:100%;min-width:0;min-height:40px;padding:6px 10px;border:1px solid transparent;border-radius:9px;
  background:none;color:var(--fg);font:inherit;font-size:14px;text-align:start;cursor:pointer}
.cf-opt:hover,.cf-opt[aria-selected=true]{background:var(--hover)}
.cf-opt .cf-ic,.cf-opt .ch-ic{flex:none;width:17px;height:17px;color:var(--muted)}
.cf-opt .ch-ic{color:#7c3aed}
:root:not([data-theme=light]) .cf-opt .ch-ic{color:#a78bfa}
.cf-opt>i{flex:none;width:8px;height:8px;margin-inline:4px 5px;border-radius:50%;background:var(--oc,var(--muted))}
.cf-ot{flex:1 1 auto;min-width:0;display:flex;flex-direction:column;gap:1px}
.cf-ot b{font-weight:550;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.cf-ot small{font-size:12px;color:var(--muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.cf-n{flex:none;min-width:24px;padding:0 7px;border-radius:10px;background:var(--surface-2,var(--hover));color:var(--muted);font-size:12px;line-height:20px;text-align:center;font-variant-numeric:tabular-nums}
.cf-tick{flex:none;width:17px;height:17px;color:var(--accent)}
.cf-opt.new b{font-weight:500;color:var(--text-2)}
/* Chips and a search box in one value. */
.cf-in{display:flex;flex-wrap:wrap;align-items:center;gap:6px;width:100%;min-width:0;min-height:36px;padding:3px 6px;border:1px solid transparent;
  border-radius:9px;background:none;cursor:text}
.cf-in:hover{background:var(--hover)}
.cf-in input{flex:1 1 110px;min-width:0;height:28px;border:0;background:none;color:var(--fg);font:inherit;font-size:14px;outline:none;padding:0 4px}
.cf-in input::placeholder{color:var(--muted)}
.cf-in .ch{height:28px;max-width:100%;cursor:default;padding-inline-end:3px}
.cf-in .ch .cf-x{width:22px;height:22px}
/* The due date: quick picks and a month. The time: quick picks and any time. */
.cf-cal{display:flex;flex-direction:column;gap:12px;padding:12px;border:1px solid var(--line);border-radius:12px;background:var(--panel);min-width:0}
.cf-cal[hidden]{display:none}
.cf-qs{display:flex;flex-wrap:wrap;gap:6px}
.cf-q{height:32px;padding:0 12px;border:1px solid var(--line-strong);border-radius:99px;background:var(--surface-1);color:var(--fg);font:inherit;font-size:13px;cursor:pointer}
.cf-q:hover{background:var(--hover)}
.cf-q.on{border-color:var(--accent);background:var(--accent-soft);color:var(--fg)}
.cf-mh{display:flex;align-items:center;gap:6px}
.cf-mh b{flex:1;text-align:center;font-size:14px;font-weight:650}
.cf-mh .cf-x{width:36px;height:36px}
.cf-mh .cf-x svg{width:16px;height:16px}
.cf-grid{display:grid;grid-template-columns:repeat(7,minmax(0,1fr));gap:2px;text-align:center}
.cf-wd{font-size:11px;font-weight:600;color:var(--muted);padding:2px 0 4px;text-transform:uppercase}
.cf-day{height:36px;min-width:0;border:1px solid transparent;border-radius:9px;background:none;color:var(--fg);font:inherit;font-size:13.5px;cursor:pointer;
  font-variant-numeric:tabular-nums}
.cf-day:hover{background:var(--hover)}
.cf-day.out{color:var(--text-3,var(--muted));opacity:.6}
.cf-day.today{font-weight:700;color:var(--accent)}
.cf-day.on{background:var(--accent);color:var(--on-accent);font-weight:650}
.cf-ts{display:flex;flex-wrap:wrap;gap:6px;min-width:0}
.cf-tm{flex:none;height:32px;padding:0 11px;border:1px solid var(--line-strong);border-radius:9px;background:var(--surface-1);color:var(--fg);font:inherit;
  font-size:13px;font-variant-numeric:tabular-nums;cursor:pointer}
.cf-tm.on{border-color:var(--accent);background:var(--accent-soft)}
.cf-anytime{display:flex;align-items:center;gap:8px;font-size:13px;color:var(--text-2)}
.cf-anytime input{height:34px;padding:0 8px;border:1px solid var(--line-strong);border-radius:9px;background:var(--surface-1);color:var(--fg);font:inherit;font-size:14px}
.cf-steps{display:flex;flex-direction:column;gap:4px;min-width:0}
.cf-step{display:flex;align-items:center;gap:8px;min-width:0;min-height:40px;padding:2px 4px 2px 8px;border:1px solid var(--line);border-radius:10px;background:var(--surface-1)}
.cf-step input[type=checkbox]{flex:none;width:18px;height:18px;margin:0;cursor:pointer;accent-color:var(--accent)}
.cf-tick{flex:none;display:grid;place-items:center;width:34px;height:36px;margin:-2px -6px -2px -6px;border-radius:8px;cursor:pointer}
.cf-tick:hover{background:var(--hover)}
@media (hover:none){.cf-tick{width:42px;height:40px}}
.cf-step input[type=text]{flex:1 1 auto;min-width:0;height:32px;border:0;background:none;color:var(--fg);font:inherit;font-size:14.5px;outline:none;padding:0 2px}
.cf-step.done input[type=text]{color:var(--muted);text-decoration:line-through}
.cf-step:focus-within{border-color:var(--accent);box-shadow:0 0 0 3px var(--accent-soft)}
.cf-step .cf-x{width:30px;height:30px}
.cf-add{display:flex;align-items:center;gap:8px;min-height:40px;padding:0 12px;border:1.5px dashed var(--line-strong);border-radius:10px;color:var(--muted);cursor:text}
.cf-add input{flex:1;min-width:0;height:36px;border:0;background:none;color:var(--fg);font:inherit;font-size:14.5px;outline:none}
.cf-prog{font-size:12px;color:var(--muted);font-variant-numeric:tabular-nums;font-weight:500}
.cf-bar{flex:1;max-width:120px;height:4px;border-radius:99px;background:color-mix(in srgb,var(--fg) 8%,transparent);overflow:hidden}
.cf-bar i{display:block;height:100%;border-radius:inherit;background:var(--accent);transition:width .2s}
.cf-bar[hidden]{display:none}
.cf-danger{display:flex;gap:8px;flex-wrap:wrap;padding-top:14px;border-top:1px solid var(--line)}
.cf-danger .btn{min-height:40px}
.cf-hint{font-size:12px;color:var(--muted)}
.cf-hint kbd{font-family:var(--mono);font-size:11px;border:1px solid var(--line-strong);border-radius:4px;padding:0 4px}
@media (hover:none){.cf-hint{display:none}}
/* Next and previous card, in the panel's header. */
.cf-nav{display:inline-flex;align-items:center;gap:2px;margin-inline-start:auto;flex:none}
.cf-nav+.modal-x{margin-inline-start:4px}
.cf-nav button{display:grid;place-items:center;width:32px;height:32px;border:0;border-radius:8px;background:none;color:var(--muted);cursor:pointer}
.cf-nav button:hover:not(:disabled){background:var(--hover);color:var(--fg)}
.cf-nav button:disabled{opacity:.35;cursor:default}
.cf-nav button:focus-visible{outline:2px solid var(--accent);outline-offset:1px}
.cf-nav svg{width:17px;height:17px}
.cf-nav small{font-size:12px;color:var(--muted);font-variant-numeric:tabular-nums;padding-inline:4px;white-space:nowrap}
@media (pointer:coarse){.cf-nav button{width:40px;height:40px}}
@media (min-width:761px) and (max-width:1099px) and (pointer:coarse){
  .cf-x,.cf-in .ch .cf-x,.cf-step .cf-x{width:36px;height:36px}
  .cf-in{padding-block:0}
  .cf-in .ch,.cf-in input{height:36px}
}
@media (max-width:420px){.cf-row{grid-template-columns:112px minmax(0,1fr)}.cf-nav small{display:none}}
@media (max-width:760px){
  .cf{gap:18px}
  /* A label that does not fit wraps between words rather than losing its end. */
  .cf-k>span{white-space:normal;overflow-wrap:break-word;line-height:1.3}
  .cf-title{font-size:20px}
  .cf-notes,.cf-btn,.cf-sw,.cf-in input,.cf-opt,.cf-anytime input{font-size:16px}
  .cf-btn,.cf-sw,.cf-in{min-height:44px}
  .cf-day{height:42px;font-size:15px}
  .cf-step input[type=text],.cf-add input,.cf .cpk-hex,.modal .cpk-hex{font-size:16px}
  .cf-q,.cf-tm{height:38px;font-size:14px}
}
@media (prefers-reduced-motion:reduce){.cf-chev,.cf-sw i,.cf-sw i::after,.cf-bar i{transition:none}}
`;

const svg = (d: string, cls = 'cf-ic'): string =>
  `<svg class="${cls}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${d}</svg>`;
const IC = {
  x: svg('<path d="M6 6l12 12M18 6L6 18"/>', ''),
  chev: svg('<path d="M6 9l6 6 6-6"/>', 'cf-chev'),
  cal: svg('<rect x="3.5" y="5" width="17" height="15" rx="2.5"/><path d="M3.5 10h17M8 3v4M16 3v4"/>'),
  clock: svg('<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>'),
  lane: svg('<rect x="3" y="4" width="5" height="16" rx="1.5"/><rect x="10" y="4" width="5" height="11" rx="1.5"/><rect x="17" y="4" width="4" height="7" rx="1.5"/>'),
  tick: svg('<path d="M5 12.5l4.5 4.5L19 7.5"/>', 'cf-tick'),
  prev: svg('<path d="M15 6l-6 6 6 6"/>', ''),
  next: svg('<path d="M9 6l6 6-6 6"/>', ''),
  hash: svg('<path d="M5 9h14M5 15h14M10 4l-2 16M16 4l-2 16"/>'),
  link: svg('<path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1"/><path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"/>'),
  user: svg('<circle cx="12" cy="8.5" r="3.6"/><path d="M5 20a7 7 0 0 1 14 0"/>'),
  dot: svg('<circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="3.5" fill="currentColor"/>'),
  steps: svg('<rect x="3.5" y="3.5" width="17" height="17" rx="3"/><path d="m8 12.5 3 3 5-6"/>'),
  notes: svg('<path d="M5 7h14M5 12h14M5 17h9"/>'),
};

const pad = (n: number): string => String(n).padStart(2, '0');
const iso = (d: Date): string => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const fromIso = (s: string): Date => {
  const [y, m, d] = s.split('-').map(Number);
  return new Date(y, m - 1, d);
};
const lang = (): string => document.documentElement.lang || undefined!;
const NAME_RE = /^[\p{L}\p{N}_](?:[\p{L}\p{N}_.-]*[\p{L}\p{N}_])?$/u;
const TAG_RE = /^[\p{L}\p{N}_][\p{L}\p{N}_/-]*$/u;

/** "Tue, 24 Nov" (with the year when it is not this year). */
function dueLabel(date: string): string {
  if (!date) return '';
  const d = fromIso(date);
  const same = d.getFullYear() === new Date().getFullYear();
  try {
    return d.toLocaleDateString(lang(), same ? { weekday: 'short', day: 'numeric', month: 'short' } : { weekday: 'short', day: 'numeric', month: 'short', year: 'numeric' });
  } catch {
    return date;
  }
}

/** What goes between the brackets for a note: its name, or Folder/Name when the name is not unique. */
function linkText(path: string): string {
  const name = path.split('/').pop()!.replace(/\.md$/i, '');
  const same = allNotes().filter((n) => n.path.split('/').pop()!.replace(/\.md$/i, '').toLowerCase() === name.toLowerCase());
  return same.length > 1 ? path.replace(/\.md$/i, '') : name;
}

function linkPath(target: string): string | null {
  const t0 = target.split('|')[0].split('#')[0].trim().toLowerCase();
  const n = allNotes().find((x) => x.path.toLowerCase() === t0 + '.md' || x.path.replace(/\.md$/i, '').toLowerCase() === t0 || x.path.replace(/\.md$/i, '').split('/').pop()!.toLowerCase() === t0);
  return n ? n.path : null;
}

/** Best matches first: the name starts with the query, then a word starts with it, then it is anywhere. */
function rank(text: string, q: string): number {
  const s = text.toLowerCase();
  if (s.startsWith(q)) return 0;
  if (new RegExp(`[\\s/_-]${q.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`).test(s)) return 1;
  return s.includes(q) ? 2 : -1;
}

type ListKey = 'links' | 'tags' | 'mentions';
type PopKey = 'lanes' | 'due' | 'time';

export function openCardForm(o: CardFormOpts): void {
  useStyles('cf-css', CSS);
  useChips();
  const parsed = parseCard(o.text, o.settings);
  const f: CardFields = { ...parsed.fields, links: [...parsed.fields.links], tags: [...parsed.fields.tags] };
  // The lists of chips the panel edits.
  const vals: Record<ListKey, string[]> = { links: f.links, tags: f.tags, mentions: [...(parsed.fields.mentions || [])] };
  // The title is the first line of the card's own words; the notes are the rest.
  const nl = f.text.indexOf('\n');
  const title0 = nl < 0 ? f.text : f.text.slice(0, nl);
  const notes0 = nl < 0 ? '' : f.text.slice(nl + 1);
  let lane = o.lane;
  let done = o.checked;
  const tagCounts = new Map<string, number>();
  for (const tg of o.boardTags) tagCounts.set(tg, 0);
  void vaultTagCounts()
    .then((m) => {
      for (const [k, n] of m) tagCounts.set(k, n);
    })
    .catch(() => {});

  const row = (key: string, ic: string, label: string, value: string, labelFor = ''): string =>
    `<div class="cf-row" data-row="${key}">${
      labelFor ? `<label class="cf-k" for="${labelFor}" id="cf${key}K">${ic}<span>${esc(label)}</span></label>` : `<span class="cf-k" id="cf${key}K">${ic}<span>${esc(label)}</span></span>`
    }<div class="cf-v">${value}</div></div>`;

  const box = document.createElement('div');
  box.className = 'cf';
  box.innerHTML = `
    <textarea id="cfTitle" class="cf-title" rows="1" dir="auto" maxlength="10000" placeholder="${attr(t('Card title'))}" aria-label="${attr(t('Card title'))}">${esc(title0)}</textarea>
    <div class="cf-props" role="group" aria-label="${attr(t('Properties'))}">
      ${row(
        'Lane',
        IC.lane,
        t('Status'),
        `<div class="cf-line"><button type="button" class="cf-btn" data-open="lanes" aria-haspopup="listbox" aria-expanded="false" aria-labelledby="cfLaneK cfLaneV"><span id="cfLaneV"></span>${IC.chev}</button>
          <button type="button" class="cf-sw" role="switch" aria-checked="${done}" data-done><i aria-hidden="true"></i>${t('Done')}</button></div>
        <div class="cf-pop" role="listbox" aria-labelledby="cfLaneK" data-pop="lanes" hidden></div>`,
      )}
      ${row(
        'Due',
        IC.cal,
        t('Due'),
        `<div class="cf-btn" role="button" tabindex="0" data-open="due" aria-haspopup="dialog" aria-expanded="false" aria-labelledby="cfDueK cfDueV"><span id="cfDueV"></span>
          <button type="button" class="cf-x" data-clear aria-label="${attr(t('Clear the date'))}" title="${attr(t('Clear the date'))}">${IC.x}</button>${IC.chev}</div>
        <div class="cf-cal" data-pop="due" role="group" aria-labelledby="cfDueK" hidden></div>`,
      )}
      ${row(
        'Time',
        IC.clock,
        t('Time'),
        `<div class="cf-btn" role="button" tabindex="0" data-open="time" aria-haspopup="dialog" aria-expanded="false" aria-labelledby="cfTimeK cfTimeV"><span id="cfTimeV"></span>
          <button type="button" class="cf-x" data-clear-time aria-label="${attr(t('Clear the time'))}" title="${attr(t('Clear the time'))}">${IC.x}</button>${IC.chev}</div>
        <div class="cf-cal" data-pop="time" role="group" aria-labelledby="cfTimeK" hidden></div>`,
      )}
      ${row(
        'Tags',
        IC.hash,
        t('Tags'),
        `<div class="cf-in" data-k="tags"><input id="cfTagQ" type="text" autocomplete="off" autocapitalize="off" enterkeyhint="done" placeholder="${attr(
          t('Add a tag…'),
        )}" role="combobox" aria-expanded="false" aria-autocomplete="list"></div><div class="cf-pop" role="listbox" hidden></div>`,
        'cfTagQ',
      )}
      ${row(
        'Links',
        IC.link,
        t('Linked notes'),
        `<div class="cf-in" data-k="links"><input id="cfLinkQ" type="text" autocomplete="off" enterkeyhint="done" placeholder="${attr(
          t('Find a note…'),
        )}" role="combobox" aria-expanded="false" aria-autocomplete="list"></div><div class="cf-pop" role="listbox" hidden></div>`,
        'cfLinkQ',
      )}
      ${row(
        'Who',
        IC.user,
        t('Assignee'),
        `<div class="cf-in" data-k="mentions"><input id="cfWhoQ" type="text" autocomplete="off" autocapitalize="off" enterkeyhint="done" placeholder="${attr(
          t('Add an agent or person…'),
        )}" role="combobox" aria-expanded="false" aria-autocomplete="list"></div><div class="cf-pop" role="listbox" hidden></div>`,
        'cfWhoQ',
      )}
      ${row('Col', IC.dot, t('Color'), `<div role="group" aria-labelledby="cfColK">${colorPickHTML('cfColor', o.color, { none: true })}</div>`)}
    </div>
    <section class="cf-sec" aria-labelledby="cfStepsK"><span class="cf-sh" id="cfStepsK">${IC.steps}${t('Checklist')}<span class="cf-prog"></span><span class="cf-bar" hidden><i></i></span></span>
      <div class="cf-steps" role="list" aria-labelledby="cfStepsK"></div>
      <label class="cf-add">${CHIP_ICONS.plus}<input type="text" id="cfStepNew" autocomplete="off" enterkeyhint="enter" placeholder="${attr(t('Add a step…'))}" aria-label="${attr(t('Add a step'))}"></label></section>
    <section class="cf-sec"><label class="cf-sh" for="cfNotes">${IC.notes}${t('Notes')}</label>
      <textarea id="cfNotes" class="cf-notes" rows="3" dir="auto" maxlength="10000" placeholder="${attr(t('Add notes…'))}">${esc(notes0)}</textarea>
      <span class="cf-hint">${t('{enter} in the title saves · {mod} {enter2} saves from anywhere · {esc} closes', {
        enter: '<kbd>Enter</kbd>',
        mod: `<kbd>${/Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent) ? '⌘' : 'Ctrl'}</kbd>`,
        enter2: '<kbd>Enter</kbd>',
        esc: '<kbd>Esc</kbd>',
      })}</span></section>
    ${
      o.isNew
        ? ''
        : `<div class="cf-danger"><button type="button" class="btn sm ghost" data-arch>${t('Archive')}</button><button type="button" class="btn sm ghost" data-del>${t('Delete')}</button></div>`
    }`;

  const ta = box.querySelector<HTMLTextAreaElement>('#cfTitle')!;
  const notesEl = box.querySelector<HTMLTextAreaElement>('#cfNotes')!;
  const q = <T extends HTMLElement>(sel: string): T => box.querySelector<T>(sel)!;
  const reveal = (n: HTMLElement): void => {
    requestAnimationFrame(() => n.scrollIntoView({ block: 'nearest', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' }));
  };
  // The title grows with what is typed, as a heading does.
  const grow = (): void => {
    ta.style.height = 'auto';
    ta.style.height = ta.scrollHeight + 2 + 'px';
  };
  ta.addEventListener('input', grow);

  // ── one list open at a time: the lanes, the calendar or the times ──
  let openPop: PopKey | null = null;
  const setPop = (which: PopKey | null): void => {
    if (which === 'time' && !f.date) which = null;
    openPop = which;
    for (const k of ['lanes', 'due', 'time'] as const) {
      q<HTMLElement>(`[data-pop=${k}]`).hidden = which !== k;
      q<HTMLElement>(`[data-open=${k}]`).setAttribute('aria-expanded', String(which === k));
    }
    if (which === 'lanes') {
      paintLanes();
      q<HTMLElement>('[data-pop=lanes] [aria-selected=true]')?.focus();
      reveal(q('[data-pop=lanes]'));
    } else if (which === 'due') {
      paintCal();
      reveal(q('[data-pop=due]'));
    } else if (which === 'time') {
      paintTimes();
      reveal(q('[data-pop=time]'));
    }
  };
  box.querySelectorAll<HTMLElement>('[data-open]').forEach((b) => {
    const toggle = (): void => setPop(openPop === b.dataset.open ? null : (b.dataset.open as PopKey));
    b.addEventListener('click', (e) => {
      if ((e.target as HTMLElement).closest('[data-clear],[data-clear-time]')) return;
      toggle();
    });
    b.addEventListener('keydown', (e) => {
      if (e.target !== b) return;
      if (e.key === 'Enter' || e.key === ' ' || e.key === 'ArrowDown') {
        e.preventDefault();
        e.stopPropagation();
        toggle();
      }
    });
  });

  // ── status: the lane, and done ──
  const paintLaneValue = (): void => {
    q<HTMLElement>('#cfLaneV').textContent = o.lanes.find((l) => l.index === lane)?.title || '';
  };
  const paintLanes = (): void => {
    const pop = q<HTMLElement>('[data-pop=lanes]');
    pop.innerHTML = o.lanes
      .map(
        (l) =>
          `<button type="button" class="cf-opt" role="option" aria-selected="${l.index === lane}" data-lane="${l.index}">${IC.lane}<span class="cf-ot"><b dir="auto">${esc(
            l.title,
          )}</b></span>${l.index === lane ? IC.tick : ''}</button>`,
      )
      .join('');
  };
  q<HTMLElement>('[data-pop=lanes]').addEventListener('click', (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('[data-lane]');
    if (!b) return;
    lane = Number(b.dataset.lane);
    paintLaneValue();
    setPop(null);
    q<HTMLElement>('[data-open=lanes]').focus();
  });
  q<HTMLElement>('[data-pop=lanes]').addEventListener('keydown', (e) => {
    const opts = [...q<HTMLElement>('[data-pop=lanes]').querySelectorAll<HTMLElement>('.cf-opt')];
    const i = opts.indexOf(document.activeElement as HTMLElement);
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      opts[(i + (e.key === 'ArrowDown' ? 1 : -1) + opts.length) % opts.length]?.focus();
    }
  });
  paintLaneValue();
  q<HTMLElement>('[data-done]').addEventListener('click', (e) => {
    done = !done;
    (e.currentTarget as HTMLElement).setAttribute('aria-checked', String(done));
  });

  // ── due date and time ──
  let month = fromIso(f.date || iso(new Date()));
  month.setDate(1);
  const paintDue = (): void => {
    const v = q<HTMLElement>('#cfDueV');
    v.textContent = f.date ? dueLabel(f.date) : t('No date');
    v.classList.toggle('muted', !f.date);
    q<HTMLElement>('[data-clear]').hidden = !f.date;
    const tv = q<HTMLElement>('#cfTimeV');
    tv.textContent = f.date ? f.time || t('No time') : t('Set a date first');
    tv.classList.toggle('muted', !f.time);
    q<HTMLElement>('[data-clear-time]').hidden = !f.time;
    q<HTMLElement>('[data-open=time]').setAttribute('aria-disabled', String(!f.date));
  };
  const setDue = (date: string): void => {
    f.date = date;
    if (!date) f.time = '';
    paintDue();
    if (openPop === 'due') paintCal();
  };
  const paintCal = (): void => {
    const cal = q<HTMLElement>('[data-pop=due]');
    const today = new Date();
    const add = (n: number): string => iso(new Date(today.getFullYear(), today.getMonth(), today.getDate() + n));
    const quick = [
      { label: t('Today'), v: add(0) },
      { label: t('Tomorrow'), v: add(1) },
      { label: t('Next week'), v: add(7) },
      { label: t('No date'), v: '' },
    ];
    const first = new Date(month.getFullYear(), month.getMonth(), 1);
    const lead = (first.getDay() + 6) % 7; // Monday first
    const start = new Date(first.getFullYear(), first.getMonth(), 1 - lead);
    const days: string[] = [];
    for (let i = 0; i < 42; i++) {
      const d = new Date(start.getFullYear(), start.getMonth(), start.getDate() + i);
      const v = iso(d);
      const cls = ['cf-day', d.getMonth() !== month.getMonth() ? 'out' : '', v === iso(today) ? 'today' : '', v === f.date ? 'on' : ''].filter(Boolean).join(' ');
      let label = v;
      try {
        label = d.toLocaleDateString(lang(), { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
      } catch {
        /* the ISO date */
      }
      days.push(`<button type="button" class="${cls}" data-day="${v}" aria-label="${attr(label)}" aria-pressed="${v === f.date}" tabindex="${v === (f.date || iso(today)) ? 0 : -1}">${d.getDate()}</button>`);
    }
    let wds = '';
    for (let i = 0; i < 7; i++) {
      const d = new Date(2024, 0, 1 + i); // a Monday
      let w = 'MTWTFSS'[i];
      try {
        w = d.toLocaleDateString(lang(), { weekday: 'narrow' });
      } catch {
        /* first letters */
      }
      wds += `<span class="cf-wd" aria-hidden="true">${esc(w)}</span>`;
    }
    let title = `${month.getFullYear()}-${pad(month.getMonth() + 1)}`;
    try {
      title = month.toLocaleDateString(lang(), { month: 'long', year: 'numeric' });
    } catch {
      /* year-month */
    }
    cal.innerHTML = `<div class="cf-qs">${quick
      .map((x) => `<button type="button" class="cf-q${x.v === f.date ? ' on' : ''}" data-q="${x.v}">${esc(x.label)}</button>`)
      .join('')}</div>
      <div class="cf-mh"><button type="button" class="cf-x" data-m="-1" aria-label="${attr(t('Previous month'))}">${IC.prev}</button><b aria-live="polite">${esc(
        title,
      )}</b><button type="button" class="cf-x" data-m="1" aria-label="${attr(t('Next month'))}">${IC.next}</button></div>
      <div class="cf-grid">${wds}${days.join('')}</div>`;
  };
  const paintTimes = (): void => {
    const pop = q<HTMLElement>('[data-pop=time]');
    const times: string[] = [];
    for (let h = 7; h <= 21; h++) for (const m of [0, 30]) times.push(`${pad(h)}:${pad(m)}`);
    if (f.time && !times.includes(f.time)) {
      times.push(f.time);
      times.sort();
    }
    pop.innerHTML = `<div class="cf-ts" role="group" aria-label="${attr(t('Time'))}"><button type="button" class="cf-tm${f.time ? '' : ' on'}" data-tm="">${t(
      'No time',
    )}</button>${times.map((x) => `<button type="button" class="cf-tm${x === f.time ? ' on' : ''}" data-tm="${x}">${x}</button>`).join('')}</div>
      <label class="cf-anytime">${esc(t('Another time'))}<input type="time" value="${attr(f.time)}" data-anytime></label>`;
    const on = pop.querySelector<HTMLElement>('.cf-tm.on');
    if (on) requestAnimationFrame(() => on.focus({ preventScroll: true }));
  };
  const cal = q<HTMLElement>('[data-pop=due]');
  cal.addEventListener('click', (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('button');
    if (!b) return;
    if (b.dataset.q != null) {
      setDue(b.dataset.q);
      if (!b.dataset.q) setPop(null);
    } else if (b.dataset.m) {
      month = new Date(month.getFullYear(), month.getMonth() + Number(b.dataset.m), 1);
      paintCal();
      cal.querySelector<HTMLElement>(`[data-m="${b.dataset.m}"]`)?.focus();
    } else if (b.dataset.day) {
      setDue(b.dataset.day);
      cal.querySelector<HTMLElement>(`[data-day="${b.dataset.day}"]`)?.focus();
    }
  });
  cal.addEventListener('keydown', (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('[data-day]');
    if (!b) return;
    const rtl = getComputedStyle(cal).direction === 'rtl';
    const step = { ArrowLeft: rtl ? 1 : -1, ArrowRight: rtl ? -1 : 1, ArrowUp: -7, ArrowDown: 7 }[e.key];
    if (!step) return;
    e.preventDefault();
    const d = fromIso(b.dataset.day!);
    const n = new Date(d.getFullYear(), d.getMonth(), d.getDate() + step);
    if (n.getMonth() !== month.getMonth()) {
      month = new Date(n.getFullYear(), n.getMonth(), 1);
      paintCal();
    }
    cal.querySelector<HTMLElement>(`[data-day="${iso(n)}"]`)?.focus();
  });
  const timePop = q<HTMLElement>('[data-pop=time]');
  timePop.addEventListener('click', (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('[data-tm]');
    if (!b) return;
    f.time = b.dataset.tm || '';
    paintDue();
    setPop(null);
    q<HTMLElement>('[data-open=time]').focus();
  });
  timePop.addEventListener('change', (e) => {
    const inp = (e.target as HTMLElement).closest<HTMLInputElement>('[data-anytime]');
    if (!inp || !/^\d{2}:\d{2}$/.test(inp.value)) return;
    f.time = inp.value;
    paintDue();
  });
  q<HTMLElement>('[data-clear]').addEventListener('click', (e) => {
    e.stopPropagation();
    setDue('');
    q<HTMLElement>('[data-open=due]').focus();
  });
  q<HTMLElement>('[data-clear-time]').addEventListener('click', (e) => {
    e.stopPropagation();
    f.time = '';
    paintDue();
    q<HTMLElement>('[data-open=time]').focus();
  });
  paintDue();

  // ── tags, linked notes and assignees: chips and a search with suggestions under it ──
  const chipsOf = (k: ListKey): void => {
    const host = q<HTMLElement>(`.cf-in[data-k=${k}]`);
    host.querySelectorAll('.ch').forEach((c) => c.remove());
    const input = host.querySelector('input')!;
    for (const v of vals[k]) {
      const c = document.createElement('span');
      if (k === 'links') {
        const p = linkPath(v);
        const shown = v.includes('|') ? v.split('|')[1] : p ? noteTitle(p) : v;
        const board = !!p && isBoard(p);
        c.className = `ch ${p ? (board ? 'ch-board' : 'ch-note') : 'ch-miss'}`;
        c.innerHTML = `${p ? (board ? CHIP_ICONS.board : '<i></i>') : CHIP_ICONS.plus}<b dir="auto">${esc(shown)}</b>`;
      } else if (k === 'mentions') {
        c.className = 'ch ch-at';
        c.innerHTML = `<b>@${esc(v)}</b>`;
      } else {
        c.className = 'ch ch-tag';
        c.innerHTML = `<i></i><b>${esc(v)}</b>`;
      }
      const x = document.createElement('button');
      x.type = 'button';
      x.className = 'cf-x';
      x.innerHTML = IC.x;
      x.setAttribute('aria-label', t('Remove {name}', { name: v }));
      x.onclick = () => {
        vals[k] = vals[k].filter((y) => y !== v);
        chipsOf(k);
        input.focus();
      };
      c.appendChild(x);
      input.before(c);
    }
  };

  interface Item {
    value: string;
    html: string;
    isNew?: boolean;
    /** A shared search result row. */
    row?: boolean;
  }
  /** Returns its repaint, for answers that come later. */
  const picker = (k: ListKey, find: (q: string) => Item[]): (() => void) => {
    const host = q<HTMLElement>(`.cf-in[data-k=${k}]`);
    const input = host.querySelector('input')!;
    const pop = host.nextElementSibling as HTMLElement;
    const lead = k === 'tags' ? /^#/ : k === 'mentions' ? /^@/ : /^$/;
    const valid = (v: string): boolean => (k === 'tags' ? TAG_RE.test(v) : k === 'mentions' ? NAME_RE.test(v) : false);
    let items: Item[] = [];
    let cur = 0;
    const paint = (): void => {
      const typed = input.value.trim().replace(lead, '');
      items = typed || k === 'mentions' ? find(typed) : [];
      cur = Math.min(cur, Math.max(0, items.length - 1));
      pop.hidden = !items.length || document.activeElement !== input;
      input.setAttribute('aria-expanded', String(!pop.hidden));
      pop.innerHTML = items
        .map((it, i) => `<button type="button" class="cf-opt${it.isNew ? ' new' : ''}${it.row ? ' fd-row' : ''}" role="option" tabindex="-1" aria-selected="${i === cur}" data-i="${i}">${it.html}</button>`)
        .join('');
      if (!pop.hidden) reveal(pop);
    };
    const take = (v: string): void => {
      if (v && !vals[k].includes(v)) vals[k].push(v);
      input.value = '';
      cur = 0;
      paint();
      chipsOf(k);
      input.focus();
    };
    host.addEventListener('click', (e) => {
      if (e.target === host) input.focus();
    });
    input.addEventListener('input', () => {
      cur = 0;
      paint();
    });
    input.addEventListener('focus', () => {
      setPop(null);
      // Assignees: the names on this board show at once.
      if (k === 'mentions') paint();
    });
    input.addEventListener('blur', () =>
      setTimeout(() => {
        if (document.activeElement !== input) {
          pop.hidden = true;
          input.setAttribute('aria-expanded', 'false');
        }
      }, 150),
    );
    input.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        if (!items.length) return;
        e.preventDefault();
        cur = (cur + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length;
        paint();
      } else if ((e.key === 'Enter' || (k !== 'links' && (e.key === ',' || e.key === ' '))) && !e.isComposing) {
        const typed = input.value.trim().replace(lead, '');
        e.preventDefault();
        e.stopPropagation();
        if (!typed) {
          // An empty box: Enter saves the card.
          if (e.key === 'Enter') save();
          return;
        }
        if (items[cur] && !pop.hidden) take(items[cur].value);
        else if (valid(typed)) take(typed);
      } else if (e.key === 'Escape' && !pop.hidden && items.length) {
        e.preventDefault();
        e.stopPropagation();
        input.value = '';
        pop.hidden = true;
      } else if (e.key === 'Backspace' && !input.value && vals[k].length) {
        vals[k].pop();
        chipsOf(k);
      }
    });
    // A tap on a suggestion must not take the focus (and the keyboard) away first.
    pop.addEventListener('pointerdown', (e) => e.preventDefault());
    pop.addEventListener('click', (e) => {
      const b = (e.target as HTMLElement).closest<HTMLElement>('[data-i]');
      if (b) take(items[Number(b.dataset.i)].value);
    });
    return () => {
      if (document.activeElement === input) paint();
    };
  };

  // Linked notes: the shared search (local name hits at once, then the server's ranking).
  let linkFound: FindResult | null = null;
  let repaintLinks = (): void => {};
  const linkSearch = finder(
    (r) => {
      linkFound = r;
      repaintLinks();
    },
    { limit: 12 },
  );
  repaintLinks = picker('links', (qs) => {
    const ready = linkFound && linkFound.q.trim() === qs ? linkFound : null;
    if (!ready && qs.length >= 2) linkSearch.run(qs, false);
    const res = ready || localFind(qs, { limit: 12 });
    return res.hits
      .filter((h) => h.path !== o.self && !vals.links.includes(linkText(h.path)))
      .slice(0, 8)
      .map((h) => ({
        value: linkText(h.path),
        row: true,
        html: noteRowHtml(h, qs, isBoard(h.path) ? { lead: CHIP_ICONS.board } : {}),
      }));
  });
  picker('tags', (qs) => {
    const s = qs.toLowerCase();
    const list = [...tagCounts.entries()]
      .map(([tag, n]) => ({ tag, n, r: rank(tag, s) }))
      .filter((x) => x.r >= 0 && !vals.tags.includes(x.tag))
      .sort((a, b) => a.r - b.r || b.n - a.n || a.tag.localeCompare(b.tag))
      .slice(0, 8);
    const out: Item[] = list.map((x) => ({
      value: x.tag,
      html: `${IC.hash}<span class="cf-ot"><b>${esc(x.tag)}</b></span>${x.n ? `<span class="cf-n" aria-label="${attr(tn(x.n, '{n} note', '{n} notes'))}">${x.n}</span>` : ''}`,
    }));
    const exact = [...tagCounts.keys()].some((x) => x.toLowerCase() === s) || vals.tags.some((x) => x.toLowerCase() === s);
    if (!exact && TAG_RE.test(qs)) out.push({ value: qs, isNew: true, html: `${CHIP_ICONS.plus}<span class="cf-ot"><b>${esc(t('New tag #{tag}', { tag: qs }))}</b></span>` });
    return out;
  });
  picker('mentions', (qs) => {
    const s = qs.toLowerCase();
    const names = [...new Set([...(o.people || []), ...vals.mentions])].filter((n) => !vals.mentions.includes(n));
    const out: Item[] = names
      .map((n) => ({ n, r: s ? rank(n, s) : 0 }))
      .filter((x) => x.r >= 0)
      .sort((a, b) => a.r - b.r || a.n.localeCompare(b.n))
      .slice(0, 8)
      .map((x) => ({ value: x.n, html: `${IC.user}<span class="cf-ot"><b>@${esc(x.n)}</b></span>` }));
    if (s && NAME_RE.test(qs) && !names.some((n) => n.toLowerCase() === s) && !vals.mentions.some((n) => n.toLowerCase() === s))
      out.push({ value: qs, isNew: true, html: `${CHIP_ICONS.plus}<span class="cf-ot"><b>${esc(t('Mention @{name}', { name: qs }))}</b></span>` });
    return out;
  });
  chipsOf('links');
  chipsOf('tags');
  chipsOf('mentions');

  // ── checklist: steps to tick, edit, move (Alt+arrows) and remove ──
  const steps = f.checklist.map((x) => ({ ...x }));
  const stepsBox = q<HTMLElement>('.cf-steps');
  const paintProg = (): void => {
    const d = steps.filter((x) => x.done).length;
    q<HTMLElement>('.cf-prog').textContent = steps.length ? `${d}/${steps.length}` : '';
    const bar = q<HTMLElement>('.cf-bar');
    bar.hidden = !steps.length;
    bar.querySelector<HTMLElement>('i')!.style.width = steps.length ? `${Math.round((d / steps.length) * 100)}%` : '0';
  };
  const paintSteps = (focus = -1): void => {
    paintProg();
    stepsBox.innerHTML = steps
      .map(
        (x, i) => `<div class="cf-step${x.done ? ' done' : ''}" role="listitem" data-s="${i}"><label class="cf-tick"><input type="checkbox"${x.done ? ' checked' : ''} aria-label="${attr(
          x.done ? t('Mark as not done') : t('Mark as done'),
        )}"></label><input type="text" value="${attr(x.text)}" dir="auto" aria-label="${attr(t('Step {n}', { n: i + 1 }))}"><button type="button" class="cf-x" aria-label="${attr(
          t('Remove {name}', { name: x.text }),
        )}">${IC.x}</button></div>`,
      )
      .join('');
    if (focus >= 0) stepsBox.querySelectorAll<HTMLInputElement>('input[type=text]')[focus]?.focus();
  };
  stepsBox.addEventListener('change', (e) => {
    const r = (e.target as HTMLElement).closest<HTMLElement>('[data-s]');
    if (!r || (e.target as HTMLInputElement).type !== 'checkbox') return;
    // Ticked in place, so the keyboard keeps its place.
    const box2 = e.target as HTMLInputElement;
    steps[Number(r.dataset.s)].done = box2.checked;
    r.classList.toggle('done', box2.checked);
    box2.setAttribute('aria-label', box2.checked ? t('Mark as not done') : t('Mark as done'));
    paintProg();
  });
  stepsBox.addEventListener('input', (e) => {
    const r = (e.target as HTMLElement).closest<HTMLElement>('[data-s]');
    if (r && (e.target as HTMLInputElement).type === 'text') steps[Number(r.dataset.s)].text = (e.target as HTMLInputElement).value;
  });
  stepsBox.addEventListener('click', (e) => {
    const x = (e.target as HTMLElement).closest<HTMLElement>('.cf-x');
    const r = x?.closest<HTMLElement>('[data-s]');
    if (!r) return;
    const i = Number(r.dataset.s);
    steps.splice(i, 1);
    paintSteps(Math.min(i, steps.length - 1));
    if (!steps.length) q<HTMLInputElement>('#cfStepNew').focus();
  });
  stepsBox.addEventListener('keydown', (e) => {
    const r = (e.target as HTMLElement).closest<HTMLElement>('[data-s]');
    if (!r || (e.target as HTMLInputElement).type !== 'text') return;
    const i = Number(r.dataset.s);
    if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
      e.preventDefault();
      e.stopPropagation();
      const j = i + (e.key === 'ArrowUp' ? -1 : 1);
      if (j < 0 || j >= steps.length) return;
      [steps[i], steps[j]] = [steps[j], steps[i]];
      paintSteps(j);
    } else if (e.key === 'Enter' && !e.isComposing && !e.ctrlKey && !e.metaKey) {
      // Enter in a step goes to the next one (or the new-step box), never saves half a list.
      e.preventDefault();
      e.stopPropagation();
      const next = stepsBox.querySelectorAll<HTMLInputElement>('input[type=text]')[i + 1];
      (next || q<HTMLInputElement>('#cfStepNew')).focus();
    } else if (e.key === 'Backspace' && !(e.target as HTMLInputElement).value) {
      e.preventDefault();
      steps.splice(i, 1);
      paintSteps(Math.max(0, i - 1));
      if (!steps.length) q<HTMLInputElement>('#cfStepNew').focus();
    }
  });
  const newStep = q<HTMLInputElement>('#cfStepNew');
  newStep.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' || e.isComposing || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    e.stopPropagation();
    const v = newStep.value.trim();
    if (!v) {
      save();
      return;
    }
    steps.push({ text: v, done: false });
    newStep.value = '';
    paintSteps();
    newStep.focus();
  });
  paintSteps();
  const color = wireColorPick(box, 'cfColor');
  // A colour the picker cannot show (a name, rgb()) stays as it is unless another is picked.
  const color0 = color();

  /** What the panel says now, as card text; null when it cannot be saved yet (steps but no title). */
  const result = (): CardResult | null => {
    // A note name typed in full but not picked still counts.
    const typedLink = q<HTMLInputElement>('#cfLinkQ').value.trim();
    if (typedLink) {
      const p = linkPath(typedLink);
      if (p && !vals.links.includes(linkText(p))) vals.links.push(linkText(p));
    }
    const typedTag = q<HTMLInputElement>('#cfTagQ').value.trim().replace(/^#/, '');
    if (typedTag && TAG_RE.test(typedTag) && !vals.tags.includes(typedTag)) vals.tags.push(typedTag);
    const typedWho = q<HTMLInputElement>('#cfWhoQ').value.trim().replace(/^@/, '');
    if (typedWho && NAME_RE.test(typedWho) && !vals.mentions.includes(typedWho)) vals.mentions.push(typedWho);
    // A step typed but not added yet still counts.
    if (newStep.value.trim()) {
      steps.push({ text: newStep.value.trim(), done: false });
      newStep.value = '';
      paintSteps();
    }
    const head = ta.value.replace(/\s+$/, '');
    const notes = notesEl.value.replace(/\s+$/, '');
    const edited: CardFields = {
      text: notes.trim() ? `${head}\n${notes}` : head,
      links: vals.links,
      tags: vals.tags,
      date: f.date,
      time: f.date ? f.time : '',
      checklist: steps.map((x) => ({ text: x.text.replace(/[\r\n]+/g, ' ').trim(), done: x.done })).filter((x) => x.text),
      mentions: vals.mentions,
    };
    const out = writeCard(parsed, edited, o.settings).trim();
    // Steps need a card to belong to: the text comes first.
    if (!out || (!edited.text.trim() && edited.checklist.length)) {
      ta.focus();
      return null;
    }
    return { text: out, checked: done, lane, color: color() === color0 ? o.color : color() };
  };

  const save = (): void => {
    const r = result();
    if (!r) return;
    Modal.close();
    o.save(r);
  };

  /** The next or previous card: this one is saved first when something changed. */
  const go = (dir: 1 | -1): void => {
    if (!o.step) return;
    const r = result();
    if (!r && (ta.value.trim() || steps.length)) return;
    const changed = !!r && (r.text !== o.text || r.checked !== o.checked || r.lane !== o.lane || r.color !== o.color);
    o.step(dir, changed ? r : null);
  };

  const del = box.querySelector<HTMLElement>('[data-del]');
  if (del)
    del.onclick = () => {
      // A second press deletes: the first one asks.
      if (del.dataset.sure !== '1') {
        del.dataset.sure = '1';
        del.classList.add('danger');
        del.textContent = t('Delete for good?');
        return;
      }
      Modal.close();
      o.remove?.();
    };
  const arch = box.querySelector<HTMLElement>('[data-arch]');
  if (arch)
    arch.onclick = () => {
      Modal.close();
      o.archive?.();
    };

  Modal.open({
    title: o.isNew ? t('New card') : t('Card'),
    body: box,
    side: true,
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      { label: o.isNew ? t('Add card') : t('Save'), cls: 'primary', run: () => save() },
    ],
    onOpen: () => {
      grow();
      // Next and previous card in the header, with where this one is.
      const head = box.closest('.modal')?.querySelector<HTMLElement>('.modal-head');
      if (head && o.step && o.place) {
        const nav = document.createElement('span');
        nav.className = 'cf-nav';
        nav.innerHTML = `<button type="button" data-step="-1" aria-label="${attr(t('Previous card'))}" title="${attr(t('Previous card'))} (K)"${o.place.n <= 1 ? ' disabled' : ''}>${icon(
          'chev-up',
        )}</button><small>${esc(t('{n} of {total}', { n: o.place.n, total: o.place.total }))}</small><button type="button" data-step="1" aria-label="${attr(t('Next card'))}" title="${attr(
          t('Next card'),
        )} (J)"${o.place.n >= o.place.total ? ' disabled' : ''}>${icon('chev-down')}</button>`;
        nav.addEventListener('click', (e) => {
          const b = (e.target as HTMLElement).closest<HTMLElement>('[data-step]');
          if (b) go(Number(b.dataset.step) as 1 | -1);
        });
        head.querySelector('.modal-x')?.before(nav);
      }
      // A new card starts in the title; an open card shows itself without a keyboard popping up.
      if (o.isNew || !matchMedia('(pointer: coarse)').matches) {
        ta.focus({ preventScroll: true });
        ta.setSelectionRange(ta.value.length, ta.value.length);
      }
      const body = box.closest<HTMLElement>('.modal-body');
      if (body) {
        body.scrollTop = 0;
        requestAnimationFrame(() => (body.scrollTop = 0));
        window.setTimeout(() => (body.scrollTop = 0), 350);
      }
    },
  });
  ta.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      save();
    }
  });
  ta.addEventListener('focus', () => setPop(null));
  notesEl.addEventListener('focus', () => setPop(null));
  // Esc closes an open list (the lanes, the calendar, the times, suggestions) before the panel
  // itself; J/K and Alt+↓/↑ open the next or previous card. This runs ahead of the dialog's own
  // keys, and lets go once the panel is gone.
  const keys = (e: KeyboardEvent): void => {
    if (!box.isConnected) {
      window.removeEventListener('keydown', keys, true);
      return;
    }
    const target = e.target as HTMLElement;
    if (o.step && !e.ctrlKey && !e.metaKey && box.closest('.modal')?.contains(target)) {
      const typing = target.matches('input, textarea, [contenteditable]');
      const inStep = !!target.closest('.cf-step');
      const dir =
        !typing && !e.altKey && (e.key === 'j' || e.key === 'J')
          ? 1
          : !typing && !e.altKey && (e.key === 'k' || e.key === 'K')
            ? -1
            : e.altKey && !inStep && e.key === 'ArrowDown'
              ? 1
              : e.altKey && !inStep && e.key === 'ArrowUp'
                ? -1
                : 0;
      if (dir) {
        e.preventDefault();
        e.stopImmediatePropagation();
        go(dir as 1 | -1);
        return;
      }
    }
    if (e.key !== 'Escape') return;
    const sug = [...box.querySelectorAll<HTMLElement>('.cf-in + .cf-pop')].find((p) => !p.hidden);
    if (!openPop && !sug) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    if (openPop) {
      const was = openPop;
      setPop(null);
      q<HTMLElement>(`[data-open=${was}]`).focus();
    } else if (sug) {
      const input = sug.previousElementSibling?.querySelector('input');
      sug.hidden = true;
      if (input) {
        input.value = '';
        input.setAttribute('aria-expanded', 'false');
      }
    }
  };
  window.addEventListener('keydown', keys, true);
  box.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      save();
    }
  });
}
