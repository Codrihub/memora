// Changes from outside (/outside): every note and folder that appeared, moved or was deleted in the
// vault folder without Memora, by folder, to look through and mark as seen. The sidebar shows the
// first few (vault/outside.ts).

import { sift } from '../sift';
import { $, attr, esc, useStyles } from '../dom';
import { systemHeader, useControlStyles } from '../control/ui';
import { t } from '../i18n';
import { state } from '../state';
import { icon } from '../ui/icons';
import { pageTabs, wirePageTabs } from '../ui/page-tabs';
import { ROWS_CSS } from '../ui/rows';
import { folderGlyph, I } from '../vault/icons';
import { askToSort, iconHTML, loadOutside, markSeen, onOutsideChange, openItem, OUTSIDE_CSS, outsideItems, title, what, type OutsideItem } from '../vault/outside';
import { folderColor, folderIcon } from '../vault/store';

type Kind = 'all' | OutsideItem['kind'];

/** Rows of one folder before "Show more". */
const PAGE = 20;

let kind: Kind = 'all';
let query = '';
const open = new Map<string, number>();
/** The list on screen, for the clicks. */
let groups: { top: string; items: OutsideItem[] }[] = [];

const top = (it: OutsideItem): string => (it.what === 'folder' || it.path.includes('/') ? it.path.split('/')[0] : '');

function rowHTML(it: OutsideItem, g: number, i: number): string {
  const name = title(it);
  const gone = it.kind === 'removed';
  const text = `${iconHTML(it)}<span class="ml-t"><b dir="auto">${esc(name)}</b><small dir="auto">${esc(what(it))}</small></span>`;
  return `<li class="ml-r ou-r vx-out-i ${it.kind}" data-at="${g}:${i}">${
    gone ? `<span class="ou-o">${text}</span>` : `<button type="button" class="ou-o" data-open title="${attr(it.from ? `${it.from} → ${it.path}` : it.path)}">${text}</button>`
  }<button type="button" class="icon-btn ou-ok" data-seen title="${attr(t('Mark as seen'))}" aria-label="${attr(t('Mark {name} as seen', { name }))}">${icon('check')}</button></li>`;
}

function listHTML(all: OutsideItem[]): string {
  const found = sift(
    all.filter((it) => kind === 'all' || it.kind === kind),
    query,
    (it) => it.path + ' ' + (it.from || ''),
  );
  const by = new Map<string, OutsideItem[]>();
  for (const it of found) by.set(top(it), [...(by.get(top(it)) || []), it]);
  groups = [...by].map(([k, items]) => ({ top: k, items })).sort((a, b) => a.top.localeCompare(b.top));
  if (!groups.length) return `<p class="ml-none">${all.length ? t('Nothing matches.') : t('No changes yet')}</p>`;
  return groups
    .map((g, n) => {
      const name = g.top || t('Top level');
      const shown = open.get(g.top) ?? PAGE;
      const left = g.items.length - shown;
      return `<section aria-label="${attr(name)}"><header class="ml-g"><h2><i class="ou-f" style="color:${attr(folderColor(g.top))}">${g.top ? folderGlyph(folderIcon(g.top), true) : I.vault}</i><span dir="auto">${esc(name)}</span></h2><small>${g.items.length}</small>
        <button type="button" class="btn sm ghost" data-all="${n}">${t('Mark as seen')}</button></header>
        <ul class="ml">${g.items.slice(0, shown).map((it, i) => rowHTML(it, n, i)).join('')}</ul>
        ${left > 0 ? `<button type="button" class="btn sm ml-more" data-more="${n}">${t('Show {n} more', { n: Math.min(left, PAGE * 2) })}</button>` : ''}</section>`;
    })
    .join('');
}

function paint(): void {
  const host = $('#view-outside');
  const all = outsideItems();
  const body = host.querySelector<HTMLElement>('#ouBody');
  if (!body) return;
  const n = (k: Kind): number => (all || []).filter((it) => k === 'all' || it.kind === k).length;
  const tab = (k: Kind, label: string): [string, string] => [k, `${label}<span class="nav-n">${n(k)}</span>`];
  host.querySelector<HTMLElement>('#ouTabs')!.innerHTML = pageTabs(t('Show'), [tab('all', t('All')), tab('added', t('New')), tab('moved', t('Moved')), tab('removed', t('Deleted'))], kind);
  wirePageTabs(host, (id) => {
    kind = id as Kind;
    open.clear();
    paint();
  });
  host.querySelectorAll<HTMLButtonElement>('.sys-acts .btn').forEach((b) => (b.disabled = !all?.length));
  // Nothing there: nothing to sort, mark, filter or search either.
  host.querySelectorAll<HTMLElement>('.sys-acts,.ou-bar').forEach((x) => (x.style.display = all && !all.length ? 'none' : ''));
  body.innerHTML = all ? listHTML(all) : `<p class="ml-none">${t('Loading…')}</p>`;
}

export function renderOutside(): void {
  useControlStyles();
  useStyles('rows-css', ROWS_CSS);
  useStyles('vault-outside-css', OUTSIDE_CSS);
  useStyles('outside-page-css', CSS);
  const host = $('#view-outside');
  host.innerHTML = `<div class="cc ml-page">${systemHeader(
    'outside',
    t('New changes from outside Memora'),
    t('Made in the vault folder by hand or by another app, such as a sync tool. Mnemo and agents connected over MCP see this list too.'),
    `<button type="button" class="btn" id="ouAsk">${icon('mnemo')}<span>${t('Ask Mnemo to sort these out')}</span></button><button type="button" class="btn primary" id="ouAll">${icon('check')}<span>${t('Mark all as seen')}</span></button>`,
  )}<div class="ou-bar"><div id="ouTabs"></div><label class="ou-q">${icon('search')}<input type="search" id="ouQ" placeholder="${attr(t('Search'))}" aria-label="${attr(t('Search'))}" value="${attr(query)}" autocomplete="off" spellcheck="false"></label></div><div id="ouBody"></div></div>`;
  $('#ouAsk').onclick = askToSort;
  $('#ouAll').onclick = () => void markSeen('all', t('Marked every change as seen'));
  const q = $('#ouQ') as HTMLInputElement;
  q.oninput = () => {
    query = q.value;
    paint();
  };
  $('#ouBody').onclick = (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('button');
    if (!b) return;
    if (b.dataset.all) {
      const g = groups[Number(b.dataset.all)];
      return void markSeen(
        g.items.flatMap((it) => it.paths),
        t('Marked {name} as seen', { name: g.top || t('Top level') }),
      );
    }
    if (b.dataset.more) {
      const g = groups[Number(b.dataset.more)];
      open.set(g.top, (open.get(g.top) ?? PAGE) + PAGE * 2);
      return paint();
    }
    const [g, i] = (b.closest<HTMLElement>('[data-at]')?.dataset.at || '').split(':').map(Number);
    const it = groups[g]?.items[i];
    if (!it) return;
    if (b.hasAttribute('data-seen')) void markSeen(it.paths, t('Marked {name} as seen', { name: title(it) }));
    else openItem(it);
  };
  paint();
  void loadOutside().then(() => state.page === 'outside' && paint());
}

onOutsideChange(() => state.page === 'outside' && paint());

const CSS = `
.ou-bar{display:flex;flex-wrap:wrap;align-items:center;gap:12px 24px;border-bottom:1px solid var(--line)}
.ou-bar .pg-tabs{margin:0;border:0}
.ou-bar .nav-n{font-weight:500;color:var(--muted)}
.ou-q{display:flex;align-items:center;gap:9px;flex:1 1 220px;max-width:300px;height:36px;margin:0 0 8px auto;padding:0 12px;border-radius:10px;background:var(--surface-2);color:var(--muted)}
.ou-q .i{flex:none;width:16px;height:16px}
.ou-q input{flex:1;min-width:0;padding:0;border:0;background:none;box-shadow:none;outline:none;font:inherit;font-size:14px;color:var(--fg)}
.ou-q:focus-within{box-shadow:inset 0 0 0 1px var(--line-strong)}
.ou-f{display:grid;flex:none}
.ou-r{grid-template-columns:minmax(0,1fr) auto;padding:0;padding-inline-end:12px}
.ou-o{display:flex;align-items:center;gap:16px;min-width:0;min-height:60px;padding:9px 0;padding-inline-start:18px;border:0;border-radius:13px;background:none;color:inherit;font:inherit;text-align:start}
.ou-o:is(button){cursor:pointer}
.ou-o:is(button):hover b{text-decoration:underline;text-decoration-color:var(--line-strong);text-underline-offset:3px}
.ou-o:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.ou-r .vx-out-ico svg.vx-i{width:19px;height:19px}
.ou-r.removed .vx-out-mark{background:var(--danger,#dc2626)}
.ou-r.moved .vx-out-mark{background:var(--accent,#0ea5e9)}
.ou-r.removed .ml-t b{color:var(--muted);text-decoration:line-through;text-decoration-color:var(--line-strong)}
.ou-ok{width:36px;height:36px;border-radius:9px;color:var(--muted)}
.ou-ok:hover{color:var(--ok,#16a34a);background:var(--hover)}
#ouBody>.ml-none{margin-top:24px}
#ouBody>section:first-child .ml-g{margin-top:16px}
@media (max-width:760px){
  .ou-bar{gap:12px;border:0}
  .ou-bar #ouTabs{flex:1 1 100%}
  .ou-bar .pg-tabs{justify-content:space-between;gap:8px;border-bottom:1px solid var(--line)}
  .ou-q{flex-basis:100%;max-width:none;height:44px;margin:0}
  .ou-q input{font-size:16px}
  .ou-o{padding-inline-start:16px}
  .ou-r{padding-inline-end:8px}
  .ou-ok{width:44px;height:44px}
}
`;
