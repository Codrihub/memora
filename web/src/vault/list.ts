// Folder browser: header, toolbar, active filters, sub folder tiles, then the notes as a table or grid.

import { sift } from '../sift';
import { attr, el, esc } from '../dom';
import { avatarHTML } from '../control/agents';
import { fmtTs, hashColor, relTs, stemTitle } from '../format';
import { hooks } from '../hooks';
import { t, tn } from '../i18n';
import { Modal } from '../modal';
import { noteTitle, state } from '../state';
import type { NoteRef } from '../types';
import { excerptOf, keepExcerpts, onExcerpt, wantExcerpt } from './excerpts';
import { I, folderGlyph, noteIcon } from './icons';
import { lockMark } from '../ui/privacy';
import { askMoveNotes, confirmFolderMove, deleteNotesToTrash, folderMenu, noteMenu, pinToggle } from './menus';
import { drag, endDrag, nav, startDrag } from './nav';
import { moveNotes, renameNote } from './ops';
import { betweenHTML, wirePath } from './path-drop';
import { stepsTo } from './path-steps';
import {
  baseName,
  dirOf,
  folderAt,
  folderColor,
  folderIcon,
  isInside,
  isPinned,
  notesUnder,
  prefs,
  savePrefs,
  selection,
  touched,
  ROOT_LABEL,
  type FolderNode,
  type ListFilter,
} from './store';
import { emptyState, inlineEdit, openMenu } from './ui';
import { openNewMenu } from './new-menu';
import { normQuery, similar } from '../ui/match';
import { findKey, finder, localFind, markQuery, matchLineHtml, type FindResult, type FoundNote } from '../find';
import { mountSelect } from '../ui/select';
import { icon } from '../ui/icons';
import { allImages, galleryGrid } from './images';
import { replaceHistory, syncUrl } from '../router';
import type { NotesView } from '../nodes-url';
import { picksBar, startPicks, TICK, wirePicks, type PickKind } from './picks';
import { structureSection } from './structure';
import { factHTML, foldersIn, kept, setOrder, shownName, sortButton } from './sort-menu';
import { byOrder, pageOf, usual, type Order, type SortKey } from './sort-model';
import { sortName } from './sort-words';

let query = '';
/** Structure, Folders or Notes: from the whole to the single thing (kept while browsing; in the address as `?view=`). */
let tab: NotesView = 'structure';
const TABS: NotesView[] = ['structure', 'folders', 'nodes'];
/** Direction of the last tab switch, for the content's enter animation. */
let tabAnim: '' | 'left' | 'right' = '';
let focusPath: string | null = null;
let listHost: HTMLElement | null = null;
let listMobile = false;
/** The shared note search for the list's query: local hits first, then the server's ranking. */
let found: { key: string; res: FindResult } | null = null;
/** Why each listed note matched the query (for its match line). */
let foundBy = new Map<string, FoundNote>();
/** At most this many matches are listed for a query. */
const FIND_LIMIT = 100;
const listFinder = finder(
  (res) => {
    const key = findKey(res.q, { limit: FIND_LIMIT, folder: prefs.folder || undefined });
    found = { key, res };
    if (listHost?.isConnected && normQuery(query)) renderList(listHost, listMobile);
  },
  { limit: FIND_LIMIT, delay: 180 },
);
let observer: IntersectionObserver | null = null;

const FILTERS: { k: ListFilter; label: string }[] = [
  { k: 'all', label: t('All') },
  { k: 'recent', label: t('Last 24 hours') },
  { k: 'pinned', label: t('Pinned') },
];

/** The page of the list on screen, and the list it is a page of (another list starts on its first). */
let pageNo = 1;
let pageKey = '';
const PER = [50, 100, 200, 500];

/** The order of the Notes tab where no folder keeps one: the last one picked on this device before
 *  folders kept their own, newest first otherwise. */
const usualHere = (): Order => ({ k: ({ mtime: 'updated', name: 'title', folder: 'folder' } as const)[prefs.sort] ?? 'updated', d: prefs.dir < 0 ? -1 : 1 });
const orderHere = (): Order => kept(prefs.folder || '') || usualHere();

/** The list searches sub folders too ("All", a quick filter, a list filter). */
function deep(folder: string): boolean {
  return !folder || !!query.trim() || prefs.filter !== 'all';
}

function visibleNotes(): NoteRef[] {
  const folder = prefs.folder || '';
  let notes = deep(folder) ? notesUnder(folder) : (folderAt(folder)?.notes || []).slice();
  const now = Date.now() / 1000;
  if (prefs.filter === 'recent') notes = notes.filter((n) => now - (n.mtime || 0) < 86400);
  else if (prefs.filter === 'pinned') notes = notes.filter((n) => isPinned('note', n.path));
  // The same search as every other search box: the server's ranking (local hits until it answers).
  const q = query.trim();
  if (normQuery(q)) {
    const opts = { limit: FIND_LIMIT, folder: folder || undefined };
    const key = findKey(q, opts);
    const res = found?.key === key ? found.res : localFind(q, opts);
    const byPath = new Map(notes.map((n) => [n.path, n]));
    foundBy = new Map(res.hits.map((h) => [h.path, h]));
    return res.hits.map((h) => byPath.get(h.path)).filter((n): n is NoteRef => !!n);
  }
  foundBy = new Map();
  return notes.sort(byOrder(orderHere(), noteTitle));
}

function latest(notes: NoteRef[]): number {
  return notes.reduce((m, n) => Math.max(m, n.mtime || 0), 0);
}

/** "Did you mean" for a filter nothing matches, as the global search offers it. */
function didYouMean(folder: string): string {
  const q = normQuery(query);
  const near = notesUnder(folder)
    .map((n) => ({ n, near: similar(n.name, q) }))
    .filter((x) => x.near)
    .sort((a, b) => b.near!.s - a.near!.s)
    .slice(0, 4);
  if (!near.length) return '';
  return `<div class="vx-near"><span>${t('Did you mean')}</span>${near
    .map(({ n, near: m }) => `<button type="button" class="vx-near-b" data-open="${attr(n.path)}" title="${attr(m!.why)}">${esc(noteTitle(n.path))}</button>`)
    .join('')}</div>`;
}

/** The query key asked of the server and not answered yet. */
let pending = '';

/** Ask the server for the list's query when its answer is not in yet. */
function askServer(): void {
  const q = query.trim();
  if (!normQuery(q)) {
    listFinder.cancel();
    found = null;
    pending = '';
    return;
  }
  const key = findKey(q, { limit: FIND_LIMIT, folder: prefs.folder || undefined });
  if (found?.key === key) return;
  if (pending === key) return;
  pending = key;
  listFinder.run(q, false);
}

/** What to tick once the folder it is in is on screen. */
let wanted: { kind: PickKind; path: string } | null = null;

/** Start ticking with this note or folder; the open folder itself starts with nothing ticked. */
export function pickFrom(kind: PickKind, path: string): void {
  const own = kind === 'folder' && path === (prefs.folder || '');
  const shown = !!listHost?.isConnected && state.page === 'vault' && !state.note;
  if (shown && (own || listHost!.querySelector(`[data-pk="${kind}"]:is([data-path="${CSS.escape(path)}"],[data-folder="${CSS.escape(path)}"],[data-note="${CSS.escape(path)}"])`))) {
    startPicks(own ? undefined : kind, path);
    renderList(listHost!, listMobile);
    return;
  }
  wanted = { kind, path };
  // Where it is a row of its own: the folder it is in, on a tab that shows it.
  if (tab !== 'structure' && !(tab === 'folders' && kind === 'folder') && !(tab === 'nodes' && kind === 'note')) tab = 'structure';
  nav.selectFolder(own ? path : dirOf(path));
}

/** The folder whose images are shown instead of its notes. Another folder or tab starts on the
 *  notes again, so a list never seems to be missing. */
let imagesOf: string | null = null;

export function renderList(host: HTMLElement, mobile: boolean): void {
  listHost = host;
  listMobile = mobile;
  if (found && found.key !== findKey(query.trim(), { limit: FIND_LIMIT, folder: prefs.folder || undefined })) {
    found = null;
    pending = '';
  }
  askServer();
  const folder = prefs.folder || '';
  if (wanted) {
    const w = wanted;
    if (w.kind === 'folder' && w.path === folder) startPicks();
    else if (dirOf(w.path) === folder) startPicks(w.kind, w.path);
    wanted = null;
  }
  const f = folderAt(folder);
  const notes = visibleNotes();
  const searchRes = normQuery(query) ? (found?.key === findKey(query.trim(), { limit: FIND_LIMIT, folder: folder || undefined }) ? found.res : { final: false, total: 0, hits: [] }) : null;
  const scroller = host.querySelector<HTMLElement>('.vx-bscroll');
  const scroll = scroller?.scrollTop || 0;
  const hadFocus = host.contains(document.activeElement);
  const searchFocused = document.activeElement?.classList.contains('vx-list-q');
  const treeFocused = !!document.activeElement?.closest('.vx-st');
  const all = notesUnder(folder);
  const subs = f ? foldersIn(f) : [];
  const order = orderHere();
  const listKey = [folder, prefs.filter, normQuery(query), order.k, order.d].join('|');
  if (listKey !== pageKey) pageNo = 1;
  pageKey = listKey;
  const part = pageOf(notes.length, pageNo, prefs.per);
  pageNo = part.page;
  const isDeep = deep(folder);

  host.innerHTML = '';
  host.style.setProperty('--fc', folderColor(folder));
  const sc = el('div', 'vx-bscroll');
  const page = el('div', 'vx-browse' + (folder ? '' : ' is-all'));
  sc.appendChild(page);
  host.appendChild(sc);

  const head = el('header', 'vx-phead');
  // Each part is its own span, so a narrow header wraps between parts, never inside one.
  const meta: string[] = [`<span>${tn(all.length, '{n} note', '{n} notes')}</span>`];
  if (subs.length) meta.push(`<span>${tn(subs.length, '{n} folder', '{n} folders')}</span>`);
  if (!folder && state.stats.links) meta.push(`<span>${tn(state.stats.links, '{n} link', '{n} links')}</span>`);
  const upd = latest(all);
  if (upd) meta.push(`<span title="${attr(fmtTs(upd))}">${t('updated {when}', { when: esc(relTs(upd)) })}</span>`);
  const sep = '<span class="vx-crumb-sep" aria-hidden="true">/</span>';
  head.innerHTML = `${
    folder
      ? `<nav class="vx-crumbs" aria-label="${attr(t('Folder path'))}">
      <button class="vx-icon-btn vx-up" data-f="${attr(dirOf(folder))}" aria-label="${attr(
        t('Up to {name}', { name: dirOf(folder) ? baseName(dirOf(folder)) : ROOT_LABEL }),
      )}" title="${attr(t('Up one folder'))}">${I.back}</button>
      <button class="vx-crumb" data-f="">${ROOT_LABEL}</button>${betweenHTML(stepsTo(folder).slice(0, -1))}${sep}<span class="vx-crumb cur" aria-current="page"><span>${esc(baseName(folder))}</span></span></nav>`
      : ''
  }
    <div class="vx-btitle">
      <span class="vx-bico${folder ? '' : ' brand'}" style="--fc:${attr(folderColor(folder))}">${
        folder ? folderGlyph(folderIcon(folder), true) : I.vault
      }</span>
      <div class="vx-btext"><h1>${esc(folder ? baseName(folder) : ROOT_LABEL)}</h1>
      <p class="vx-bmeta">${meta.join('<span class="vx-dot-sep" aria-hidden="true">·</span>')}</p></div>
      ${
        folder
          ? `<button type="button" class="btn vx-ask" data-mnemo aria-label="${attr(t('Ask Mnemo about this folder'))}" title="${attr(t('Ask Mnemo about this folder'))}">${I.mnemo}<span class="vx-ask-s">${t(
              'Ask Mnemo',
            )}</span><span class="vx-ask-l">${t('Ask Mnemo about this folder')}</span></button>`
          : ''
      }
      <div class="vx-bacts">
        <button class="btn ghost" data-new-folder aria-label="${attr(t('New folder'))}" title="${attr(
          folder ? t('New folder in {parent}', { parent: baseName(folder) }) : t('New folder'),
        )}">${I.newFolder}<span>${t('New folder')}</span></button>
        <button class="btn primary vx-new" data-new-menu aria-haspopup="menu" aria-label="${attr(t('New note or board'))}" title="${attr(
          t('New note or board'),
        )}">${I.plus}<span>${t('New')}</span></button>
        <button class="vx-icon-btn vx-round" data-more aria-label="${attr(folder ? t('Folder actions') : t('More'))}" title="${attr(folder ? t('Folder actions') : t('More'))}">${I.more}</button>
      </div>
    </div>`;
  page.appendChild(head);

  const tbar = el('div', 'vx-tbar');
  const folderSearch = !!f && tab === 'folders';
  tbar.innerHTML = `<label class="vx-search${query ? ' has' : ''}">${I.search}<input class="vx-list-q" type="search" placeholder="${attr(
    folderSearch ? t('Search folders') : t('Search notes'),
  )}" aria-label="${attr(folderSearch ? t('Search folders') : folder ? t('Search notes in {folder}', { folder: baseName(folder) }) : t('Search notes'))}" value="${attr(query)}" spellcheck="false" autocomplete="off"><button type="button" class="vx-search-x" aria-label="${attr(t('Clear the search'))}" title="${attr(t('Clear'))}">${I.close}</button></label>`;

  // Every folder, the deepest included, gets the three tabs: Structure always shows the
  // hierarchy from this folder down, even when it holds only notes.
  const tabbed = !!f;
  // A search keeps the Folders tab (it finds folders) and the Notes tab; Structure hands it to Notes.
  const showTab = !tabbed ? 'nodes' : query && tab === 'structure' ? 'nodes' : tab;
  if (tabbed) {
    const tabs = el('div', 'vx-tabs n3');
    tabs.setAttribute('role', 'tablist');
    tabs.setAttribute('aria-label', t('Show'));
    tabs.style.setProperty('--i', String(TABS.indexOf(showTab)));
    const tabBtn = (k: NotesView, label: string, n: string): string =>
      `<button type="button" role="tab" data-tab="${k}" aria-selected="${showTab === k}" tabindex="${showTab === k ? 0 : -1}"><span>${label}</span>${n}</button>`;
    tabs.innerHTML = `<span class="vx-tabs-pill" aria-hidden="true"></span>${tabBtn('structure', t('Structure'), '')}${tabBtn('folders', t('Folders'), `<b>${subs.length.toLocaleString()}</b>`)}${tabBtn(
      'nodes',
      t('Notes'),
      `<b>${notes.length.toLocaleString()}</b>`,
    )}`;
    tabs.querySelectorAll<HTMLElement>('[data-tab]').forEach(
      (b) =>
        (b.onclick = (e) => {
          const next = b.dataset.tab as NotesView;
          if (next === showTab) return;
          switchTab(host, mobile, tabs, next, showTab, e.detail === 0);
        }),
    );
    tabs.onkeydown = (e) => {
      if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight' && e.key !== 'Home' && e.key !== 'End') return;
      e.preventDefault();
      const at = TABS.indexOf(showTab);
      const to = e.key === 'Home' ? 0 : e.key === 'End' ? TABS.length - 1 : Math.max(0, Math.min(TABS.length - 1, at + (e.key === 'ArrowLeft' ? -1 : 1)));
      const next = TABS[to];
      if (next !== showTab) switchTab(host, mobile, tabs, next, showTab, true);
    };
    tbar.appendChild(tabs);
  }
  const cards = prefs.view === 'cards';
  if (imagesOf !== folder) imagesOf = null;
  // A search looks for notes, so it shows the notes.
  const gallery = imagesOf === folder && !query;
  if (showTab === 'nodes') {
    tbar.insertAdjacentHTML(
      'beforeend',
      `<span class="vx-grow"></span><div class="vx-pills" role="group" aria-label="${attr(t('Filter'))}">${FILTERS.map(
        (x) =>
          `<button type="button" class="vx-pill" data-filter="${x.k}" aria-pressed="${prefs.filter === x.k}">${esc(x.label)}</button>`,
      ).join('')}</div>
    <div class="vx-seg" role="group" aria-label="${attr(t('Layout'))}">
      <button type="button" data-view="list" aria-pressed="${!cards && !gallery}" aria-label="${attr(t('List'))}" title="${attr(t('List'))}">${LIST_ICON}</button>
      <button type="button" data-view="cards" aria-pressed="${cards}" aria-label="${attr(t('Grid'))}" title="${attr(t('Grid'))}">${CARDS_ICON}</button>
      <button type="button" data-view="gallery" aria-pressed="${gallery}" aria-label="${attr(folder ? t('Images in this folder') : t('Images'))}" title="${attr(folder ? t('Images in this folder') : t('Images'))}">${I.image}</button>
    </div>`,
    );
  }
  page.appendChild(tbar);

  // The folder is already in the path and the title above, so only a filter or a search shows here, each with its own ×.
  const chips: string[] = [];
  if (prefs.filter !== 'all')
    chips.push(
      `<span class="vx-chip"><span>${esc(FILTERS.find((x) => x.k === prefs.filter)?.label || '')}</span><button type="button" data-x="filter" aria-label="${attr(t('Remove the filter'))}" title="${attr(t('Remove the filter'))}">${I.close}</button></span>`,
    );
  if (query.trim())
    chips.push(
      `<span class="vx-chip"><span>“${esc(query.trim())}”</span><button type="button" data-x="query" aria-label="${attr(t('Clear the search'))}" title="${attr(t('Clear the search'))}">${I.close}</button></span>`,
    );
  if (chips.length) {
    const act = el('div', 'vx-active');
    act.setAttribute('aria-label', t('Showing'));
    act.innerHTML = chips.join('');
    page.appendChild(act);
  }

  const bar = gallery && showTab === 'nodes' ? null : picksBar();
  if (bar) page.appendChild(bar);

  if (showTab === 'structure' && f) {
    page.appendChild(
      structureSection(f, {
        anim: tabAnim,
        refocus: hadFocus && treeFocused,
        openFolder: (p) => nav.selectFolder(p),
      }),
    );
  }

  if (showTab === 'folders') {
    const sec = el('section', 'vx-bsec vx-tabbody');
    if (tabAnim) sec.classList.add('in-' + tabAnim);
    sec.setAttribute('aria-label', t('Folders'));
    const fq = normQuery(query);
    const shown = fq ? foldersMatching(subs, fq) : subs;
    if (shown.length) {
      const line = el('div', 'vx-fline', `<span>${tn(shown.length, '{n} folder', '{n} folders')}</span>`);
      if (!fq) line.append(sortButton(folder, { k: 'title', d: 1 }));
      sec.append(line);
      const tiles = el('div', 'vx-tiles');
      for (const c of shown) tiles.appendChild(folderTile(c));
      sec.appendChild(tiles);
    } else
      sec.innerHTML = fq
        ? emptyState(I.search, t('No matches'), t('No folder matches "{query}".', { query: esc(query.trim()) }), '')
        : emptyState(I.folder, t('No subfolders'), '');
    page.appendChild(sec);
  }

  const sec = el('section', 'vx-bsec vx-bsec-nodes vx-tabbody');
  if (showTab !== 'nodes') sec.hidden = true;
  else if (tabAnim) sec.classList.add('in-' + tabAnim);
  tabAnim = '';
  const card = el('div', 'vx-lcard' + (cards ? ' is-cards' : ''));
  const tools = el('div', 'vx-ltools');
  tools.innerHTML = `<h2 class="vx-label">${
    prefs.filter === 'all' ? t('Notes') : esc(FILTERS.find((x) => x.k === prefs.filter)?.label || t('Notes'))
  }<span>${notes.length}</span>${folder && isDeep ? `<em>${t('including sub folders')}</em>` : ''}${
    searchRes?.final && searchRes.total > searchRes.hits.length ? `<em>${t('best {n} of {total} matches', { n: searchRes.hits.length, total: searchRes.total })}</em>` : ''
  }</h2>
    <span class="vx-grow"></span>`;
  // Matches come best first, so there is nothing to sort while searching.
  if (!normQuery(query)) tools.append(sortButton(folder, usualHere()));
  card.appendChild(tools);

  if (!cards && notes.length) {
    const ranked = !!normQuery(query);
    const col = (k: SortKey, label: string): string => {
      const on = !ranked && order.k === k;
      return `<button type="button" data-sort="${k}" class="${on ? 'on' : ''}" aria-pressed="${on}" title="${attr(t('Sort by {name}', { name: label.toLowerCase() }))}">${label}${
        on ? `<span class="vx-th-dir${order.d < 0 ? ' desc' : ''}" aria-hidden="true">${ARROW}</span>` : ''
      }</button>`;
    };
    card.insertAdjacentHTML(
      'beforeend',
      `<div class="vx-thead" role="group" aria-label="${attr(t('Sort by column'))}">${order.k === 'name' ? col('name', t('File name')) : col('title', t('Title'))}${col('folder', t('Folder'))}${order.k === 'created' || order.k === 'size' ? col(order.k, sortName(order.k)) : col('updated', t('Updated'))}<span></span></div>`,
    );
  }

  const rows = el('div', 'vx-rows' + (cards ? ' cards' : ''));
  rows.setAttribute('role', 'listbox');
  rows.setAttribute('aria-label', t('Notes'));
  rows.setAttribute('aria-multiselectable', 'true');
  if (!notes.length) {
    rows.classList.add('empty');
    rows.innerHTML = query
      ? searchRes && !searchRes.final
        ? emptyState(I.search, t('Searching…'), t('Looking in names, folders, tags and note text.'), '')
        : emptyState(I.search, t('No matches'), t('No note matches “{query}”.', { query: esc(query) }), didYouMean(folder))
      : prefs.filter !== 'all'
        ? emptyState(I.note, t('Nothing here'), t('No note here matches this filter.'), `<button class="btn sm" data-filter-all>${t('Show all notes')}</button>`)
        : subs.length
          ? emptyState(
              I.folder,
              t('No notes in this folder'),
              t('Its notes are in its folders. You can also start one here.'),
              `<button class="btn sm primary" data-new>${I.plus}${t('New note')}</button><button class="btn sm" data-new-board>${I.board}${t('New board')}</button>`,
            )
          : folder
            ? emptyState(I.note, t('This folder is empty'), t('Start the first note in it.'), `<button class="btn sm primary" data-new>${I.plus}${t('New note')}</button><button class="btn sm" data-new-board>${I.board}${t('New board')}</button>`)
            : emptyState(
                I.note,
                t('No notes yet'),
                t('A note is a page of text you and your AI agents can read and add to.'),
                `<button class="btn sm primary" data-new>${I.plus}${t('New note')}</button><button class="btn sm" data-new-board>${I.board}${t('New board')}</button>`,
              );
  }
  const groups = isDeep && order.k === 'folder' && !cards;
  const frag = document.createDocumentFragment();
  let lastGroup: string | null = null;
  for (const n of notes.slice(Math.max(0, part.from - 1), part.to)) {
    if (groups && dirOf(n.path) !== lastGroup) {
      lastGroup = dirOf(n.path);
      const g = el('div', 'vx-group');
      g.style.setProperty('--fc', folderColor(lastGroup));
      g.innerHTML = `<i></i>${esc(lastGroup || ROOT_LABEL)}`;
      frag.appendChild(g);
    }
    frag.appendChild(noteRow(n, folder, order));
  }
  // Phones keep the short labels: the folder is already the page title, and two long labels do not fit side by side.
  const named = !!folder && !mobile;
  const add =
    notes.length && !query && prefs.filter === 'all'
      ? `<div class="vx-addrows"><button type="button" class="vx-addrow" data-new>${I.plus}<span>${named ? t('New note in {folder}', { folder: esc(baseName(folder)) }) : t('New note')}</span></button><button type="button" class="vx-addrow" data-new-board>${I.board}<span>${
          named ? t('New board in {folder}', { folder: esc(baseName(folder)) }) : t('New board')
        }</span></button></div>`
      : '';
  rows.appendChild(frag);
  if (add && cards) rows.insertAdjacentHTML('beforeend', add);
  card.appendChild(rows);
  if (notes.length > PER[0]) card.appendChild(pager(notes.length, part, () => renderList(host, mobile)));
  if (add && !cards) card.insertAdjacentHTML('beforeend', add);
  sec.appendChild(card);
  if (gallery && showTab === 'nodes') {
    sec.hidden = true;
    page.appendChild(gallerySection(folder));
  }
  page.appendChild(sec);
  sc.scrollTop = scroll;
  // The table shows no excerpts: only grid cards ask the server for them.
  if (cards) watchExcerpts(rows, sc);
  else observer?.disconnect();

  head.querySelectorAll<HTMLElement>('[data-f]').forEach((b) => {
    b.onclick = () => nav.selectFolder(b.dataset.f || '');
    wireFolderDrop(b, b.dataset.f || '');
  });
  const path = head.querySelector<HTMLElement>('.vx-crumbs');
  if (path) wirePath(path, { folder, go: (f) => nav.selectFolder(f) });
  head.querySelector<HTMLElement>('[data-more]')!.onclick = (e) => {
    const at = e.currentTarget as HTMLElement;
    const keys = mobile ? [] : [{ sep: true, label: '' }, { label: t('Keyboard shortcuts'), icon: KBD_ICON, run: showKeys }];
    if (folder) folderMenu(folder, at, undefined, keys);
    else
      openMenu(
        [
          { label: t('Select notes and folders'), icon: I.pick, run: () => nav.pick('folder', '') },
          { label: t('New folder'), icon: I.newFolder, run: () => nav.newFolder('') },
          { label: t('Trash'), icon: I.trash, run: () => nav.openTrash() },
          ...keys,
        ],
        at,
        ROOT_LABEL,
      );
  };
  host.querySelectorAll<HTMLElement>('[data-new]').forEach((b) => (b.onclick = () => nav.newNote(folder)));
  host.querySelectorAll<HTMLElement>('[data-new-board]').forEach((b) => (b.onclick = () => nav.newBoard(folder)));
  head.querySelector<HTMLElement>('[data-new-menu]')?.addEventListener('click', (e) => openNewMenu(e.currentTarget as HTMLElement, folder));
  head.querySelector<HTMLElement>('[data-mnemo]')?.addEventListener('click', () => hooks.askMnemo('folder:' + folder));
  head.querySelector<HTMLElement>('[data-new-folder]')!.onclick = () => nav.newFolder(folder);
  host.querySelector<HTMLElement>('[data-filter-all]')?.addEventListener('click', () => {
    prefs.filter = 'all';
    savePrefs();
    renderList(host, mobile);
  });
  tbar.querySelectorAll<HTMLElement>('[data-filter]').forEach((b) => {
    b.onclick = () => {
      // The filters are about notes: picking one leaves the images.
      imagesOf = null;
      prefs.filter = b.dataset.filter as ListFilter;
      savePrefs();
      renderList(host, mobile);
    };
  });
  tbar.querySelectorAll<HTMLElement>('[data-view]').forEach((b) => {
    b.onclick = () => {
      imagesOf = b.dataset.view === 'gallery' ? folder : null;
      if (b.dataset.view !== 'gallery') prefs.view = b.dataset.view === 'cards' ? 'cards' : 'list';
      savePrefs();
      renderList(host, mobile);
    };
  });
  host.querySelectorAll<HTMLElement>('[data-open]').forEach((b) => (b.onclick = () => nav.openNote(b.dataset.open || '')));
  page.querySelectorAll<HTMLElement>('.vx-active [data-x]').forEach((b) => {
    b.onclick = () => {
      const k = b.dataset.x;
      if (k === 'query') {
        query = '';
        renderList(host, mobile);
        host.querySelector<HTMLInputElement>('.vx-list-q')?.focus();
        return;
      }
      if (k === 'filter') {
        prefs.filter = 'all';
        savePrefs();
      }
      renderList(host, mobile);
    };
  });
  card.querySelectorAll<HTMLElement>('.vx-thead [data-sort]').forEach((b) => {
    b.onclick = () => {
      const k = b.dataset.sort as SortKey;
      if (normQuery(query)) query = '';
      setOrder(folder, order.k === k ? { k, d: order.d < 0 ? 1 : -1 } : usual(k));
      renderList(host, mobile);
      host.querySelector<HTMLElement>(`.vx-thead [data-sort=${k}]`)?.focus();
    };
  });
  const q = tbar.querySelector<HTMLInputElement>('.vx-list-q')!;
  tbar.querySelector<HTMLElement>('.vx-search-x')!.onclick = (e) => {
    e.preventDefault();
    query = '';
    renderList(host, mobile);
    host.querySelector<HTMLInputElement>('.vx-list-q')?.focus();
  };
  q.oninput = () => {
    query = q.value;
    renderList(host, mobile);
  };
  q.onkeydown = (e) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      (showTab === 'folders' ? page.querySelector<HTMLElement>('.vx-tile') : rows.querySelector<HTMLElement>('.vx-note'))?.focus();
    } else if (e.key === 'Escape' && q.value) {
      e.stopPropagation();
      query = '';
      renderList(host, mobile);
    }
  };
  if (searchFocused) {
    const nq = host.querySelector<HTMLInputElement>('.vx-list-q');
    nq?.focus();
    nq?.setSelectionRange(query.length, query.length);
  }
  // N starts a node here (the tree has its own N).
  sc.onkeydown = (e) => {
    const t = e.target as HTMLElement;
    if (t.tagName === 'INPUT' || t.tagName === 'SELECT' || e.ctrlKey || e.metaKey || e.altKey) return;
    if ((e.key === 'n' || e.key === 'N') && !t.closest('.vx-note')) {
      e.preventDefault();
      nav.newNote(folder);
    } else if ((e.key === 'b' || e.key === 'B') && !t.closest('.vx-note')) {
      e.preventDefault();
      nav.newBoard(folder);
    }
  };

  wirePicks(page, bar, () => renderList(host, mobile));
  rows.onkeydown = (e) => onRowsKey(e, rows);
  const list = Array.from(rows.querySelectorAll<HTMLElement>('.vx-note'));
  const cur = list.find((r) => r.dataset.path === focusPath) || list.find((r) => r.classList.contains('active')) || list[0];
  if (cur) cur.tabIndex = 0;
  if (hadFocus && !searchFocused && cur && focusPath === cur.dataset.path) cur.focus({ preventScroll: true });
}

/** "1 to 100 of 341", with the way to the other pages and how many are on one. */
function pager(total: number, p: { page: number; pages: number; from: number; to: number }, redraw: () => void): HTMLElement {
  const bar = el('nav', 'vx-pager');
  bar.setAttribute('aria-label', t('Pages'));
  const n = (x: number): string => x.toLocaleString();
  const go = (to: number): void => {
    pageNo = to;
    redraw();
    const sc = listHost?.querySelector<HTMLElement>('.vx-bscroll');
    const top = sc?.querySelector<HTMLElement>('.vx-lcard:not(.vx-st-card)');
    if (sc && top) sc.scrollTop += top.getBoundingClientRect().top - sc.getBoundingClientRect().top - 12;
  };
  const step = (to: number, ico: string, label: string): string =>
    `<button type="button" class="vx-icon-btn" data-to="${to}" aria-label="${attr(label)}" title="${attr(label)}"${to < 1 || to > p.pages ? ' disabled' : ''}>${icon(ico)}</button>`;
  bar.innerHTML = `<span class="vx-pager-n">${t('{from} to {to} of {total}', { from: n(p.from), to: n(p.to), total: `<b>${n(total)}</b>` })}</span><span data-per></span>
    <span class="vx-pager-b">${step(p.page - 1, 'chev-left', t('Previous'))}${step(p.page + 1, 'chev-right', t('Next'))}</span>`;
  bar.querySelectorAll<HTMLElement>('[data-to]').forEach((b) => (b.onclick = () => go(Number(b.dataset.to))));
  mountSelect(bar.querySelector('[data-per]'), {
    label: t('Notes on one page'),
    className: 'vx-select',
    align: 'end',
    minWidth: 150,
    value: String(prefs.per),
    options: PER.map((x) => ({ value: String(x), label: t('{n} a page', { n: x }) })),
    render: (o) => `<span>${esc(o?.label || '')}</span>${icon('chev-down')}`,
    onChange: (v) => {
      // The first note on screen stays on it.
      const first = p.from;
      prefs.per = Number(v);
      savePrefs();
      go(Math.ceil(first / prefs.per));
    },
  });
  return bar;
}

/** How many pictures the gallery draws at a time. */
const GALLERY_PAGE = 60;

/** The images of the open folder and everything under it, like its list of notes; at the top level, all of them. */
function gallerySection(folder: string): HTMLElement {
  const sec = el('section', 'vx-bsec vx-galsec');
  sec.setAttribute('aria-label', t('Images'));
  sec.innerHTML = `<div class="vx-galhead"><h2 class="vx-label">${t('Images')}<span data-n></span></h2><em>${esc(
    folder ? t('In {folder} and its sub folders', { folder: baseName(folder) }) : t('In every folder'),
  )}</em></div><div class="vx-galbody"><p class="vx-muted">${t('Loading the images…')}</p></div>`;
  const body = sec.querySelector<HTMLElement>('.vx-galbody')!;
  let shown = GALLERY_PAGE;
  const load = (): void => {
    allImages().then(
      (all) => {
        const images = all.filter((i) => !folder || i.folder === folder || i.folder.startsWith(folder + '/')).sort((a, b) => b.mtime - a.mtime);
        sec.querySelector('[data-n]')!.textContent = images.length.toLocaleString();
        const draw = (): void => {
          body.replaceChildren(galleryGrid(images.slice(0, shown), t('No images here yet. Add one while editing a note: the Image button, paste or drop.'), load, folder));
          const left = images.length - shown;
          if (left <= 0) return;
          const more = el('button', 'btn vx-gal-more', esc(t('Show more ({n} left)', { n: left.toLocaleString() }))) as HTMLButtonElement;
          more.type = 'button';
          more.onclick = () => {
            shown += GALLERY_PAGE;
            draw();
          };
          body.appendChild(more);
        };
        draw();
      },
      (e: Error) => (body.innerHTML = `<p class="vx-muted">${t('Could not load the images: {error}', { error: esc(e.message) })}</p>`),
    );
  };
  load();
  return sec;
}

/** Another tab: the old list fades out toward the side it leaves, then the new one renders. */
function switchTab(host: HTMLElement, mobile: boolean, tabs: HTMLElement, next: NotesView, from: NotesView, byKey: boolean): void {
  tab = next;
  imagesOf = null;
  if (next !== 'nodes') query = '';
  // The address follows the tab without a new history entry.
  replaceHistory();
  syncUrl();
  const forward = TABS.indexOf(next) > TABS.indexOf(from);
  tabAnim = forward ? 'right' : 'left';
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  tabs.style.setProperty('--i', String(TABS.indexOf(next)));
  tabs.querySelectorAll<HTMLElement>('[data-tab]').forEach((b) => {
    b.setAttribute('aria-selected', String(b.dataset.tab === next));
    b.tabIndex = b.dataset.tab === next ? 0 : -1;
  });
  const sc = host.querySelector<HTMLElement>('.vx-bscroll');
  const body = host.querySelector<HTMLElement>('.vx-tabbody:not([hidden])');
  body?.classList.add('out-' + (forward ? 'left' : 'right'));
  window.setTimeout(
    () => {
      if (!host.isConnected) return;
      // Keep the tabs where they were on screen when the page was scrolled past them.
      const top = sc && tabs.offsetTop - 16 < sc.scrollTop ? tabs.offsetTop - 16 : -1;
      if (reduced) tabAnim = '';
      renderList(host, mobile);
      const nsc = host.querySelector<HTMLElement>('.vx-bscroll');
      if (nsc && top >= 0) nsc.scrollTop = top;
      const now = host.querySelector<HTMLElement>(`.vx-tabs [data-tab=${next}]`);
      // The tab was drawn again: keep the focus on it, with its ring only for the keyboard.
      now?.classList.toggle('no-ring', !byKey);
      now?.focus({ preventScroll: true });
    },
    reduced ? 0 : 140,
  );
}

const LIST_ICON = `<svg class="vx-i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01"/></svg>`;
const CARDS_ICON = `<svg class="vx-i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3.5" y="3.5" width="7" height="7" rx="1.5"/><rect x="13.5" y="3.5" width="7" height="7" rx="1.5"/><rect x="3.5" y="13.5" width="7" height="7" rx="1.5"/><rect x="13.5" y="13.5" width="7" height="7" rx="1.5"/></svg>`;
const ARROW = `<svg class="vx-i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 5v14M6 13l6 6 6-6"/></svg>`;
const KBD_ICON = `<svg class="vx-i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2.5" y="6" width="19" height="12" rx="2.5"/><path d="M6.5 10h.01M10 10h.01M13.5 10h.01M17 10h.01M8 14h8"/></svg>`;

function showKeys(): void {
  const k = (keys: string[], what: string): string =>
    `<dt>${keys.map((x) => `<kbd>${esc(x)}</kbd>`).join('')}</dt><dd>${esc(what)}</dd>`;
  Modal.open({
    title: t('Keyboard shortcuts'),
    body: `<dl class="vx-keys">
      ${k(['↑', '↓'], t('Move in the tree or list'))}${k(['←', '→'], t('Collapse or expand a folder'))}
      ${k(['Enter'], t('Open'))}${k(['N'], t('New note here'))}${k(['B'], t('New board here'))}${k(['F2'], t('Rename'))}${k(['P'], t('Pin or unpin'))}
      ${k(['M'], t('Move selected notes'))}${k(['Del'], t('Move to Trash'))}${k(['Ctrl', 'A'], t('Select all notes'))}
      ${k(['Shift', 'F10'], t('Context menu'))}${k(['E'], t('Edit the open note'))}${k(['Ctrl', 'E'], t('Switch read and edit'))}
      ${k(['Esc'], t('Stop editing (asks before dropping changes)'))}${k(['Ctrl', 'S'], t('Save'))}${k(['F6'], t('Next pane'))}</dl>
      <p class="vx-muted">${t('Drag notes or folders onto a folder to move them, onto Pinned to pin them.')}</p>`,
    actions: [{ label: t('Close'), cls: 'primary', run: () => Modal.close() }],
  });
}

/** Every folder below, at any depth, whose name holds the query (already normalised), in tree order. */
function foldersMatching(list: FolderNode[], q: string): FolderNode[] {
  const out: FolderNode[] = [];
  const walk = (xs: FolderNode[]): void => {
    for (const c of xs) {
      out.push(c);
      walk(c.children);
    }
  };
  walk(list);
  return sift(out, q, (c) => c.name);
}

function folderTile(c: FolderNode): HTMLElement {
  const b = el('div', 'vx-tile');
  b.setAttribute('role', 'button');
  b.tabIndex = 0;
  b.dataset.folder = c.path;
  b.dataset.pk = 'folder';
  b.style.setProperty('--fc', folderColor(c.path));
  const bits = [tn(c.total, '{n} note', '{n} notes')];
  if (c.children.length) bits.push(tn(c.children.length, '{n} folder', '{n} folders'));
  b.innerHTML = `${TICK}<span class="vx-tile-ico">${folderGlyph(folderIcon(c.path), false)}</span>
    <span class="vx-tile-txt"><b>${esc(c.name)}${lockMark('folder', c.path)}</b><small>${bits.join(' · ')}</small></span>
    <button type="button" class="vx-row-more" aria-haspopup="menu" title="${attr(t('Actions'))}" aria-label="${attr(t('Folder actions'))}">${I.more}</button>`;
  b.title = c.path;
  b.onclick = (e) => {
    const dots = (e.target as HTMLElement).closest<HTMLElement>('.vx-row-more');
    if (dots) folderMenu(c.path, dots);
    else nav.selectFolder(c.path);
  };
  b.onkeydown = (e) => {
    if (e.target !== b || (e.key !== 'Enter' && e.key !== ' ')) return;
    e.preventDefault();
    nav.selectFolder(c.path);
  };
  b.oncontextmenu = (e) => {
    e.preventDefault();
    folderMenu(c.path, { x: e.clientX, y: e.clientY });
  };
  b.draggable = true;
  b.ondragstart = (e) => {
    startDrag(e, { kind: 'folder', path: c.path }, `${c.name} (${c.total})`);
    b.classList.add('vx-dragsrc');
  };
  b.ondragend = () => {
    b.classList.remove('vx-dragsrc');
    endDrag();
  };
  wireFolderDrop(b, c.path);
  return b;
}

/** A folder cell: colour dot, then the path; a long path is cut at its start, never at the name. */
function folderPath(sub: string, rel: string): string {
  const shown = rel || (sub ? baseName(sub) : ROOT_LABEL);
  const cut = shown.lastIndexOf('/');
  const pre = cut > 0 ? `<span class="vx-fp-pre">${esc(shown.slice(0, cut))}</span><span class="vx-fp-sep" aria-hidden="true">/</span>` : '';
  return `<span class="vx-note-folder" title="${attr(sub || ROOT_LABEL)}"><i></i>${pre}<span class="vx-fp-leaf">${esc(shown.slice(cut + 1))}</span></span>`;
}

type RenameRow = HTMLElement & { _rename?: () => void };

function noteRow(n: NoteRef, folder: string, order: Order): HTMLElement {
  const row = el('div', 'vx-note');
  row.setAttribute('role', 'option');
  row.tabIndex = -1;
  row.dataset.path = n.path;
  row.dataset.pk = 'note';
  row.dataset.m = String(Math.floor(n.mtime || 0));
  row.draggable = true;
  const active = state.note === n.path;
  row.classList.toggle('active', active);
  row.setAttribute('aria-selected', String(active));
  const sub = dirOf(n.path);
  const rel = folder ? sub.slice(folder.length).replace(/^\//, '') : sub;
  const tc = touched.get(n.path);
  row.style.setProperty('--fc', folderColor(sub));
  const lock = lockMark('node', n.path);
  const pin = isPinned('note', n.path) ? `<span class="vx-note-pin" title="${attr(t('Pinned'))}">${I.pin}</span>` : '';
  // The date (or size) the list is sorted by, and the file name when that is what it goes by.
  const when = factHTML(n, order);
  const called = shownName(n, order);
  const by = tc
    ? `<span class="vx-by" title="${attr(`${tc.actor} · ${tc.action.replace(/_/g, ' ')} · ${relTs(tc.at / 1000)}`)}">${avatarHTML(tc.actor, 22)}</span>`
    : '';
  const more = `<button class="vx-row-more" tabindex="-1" aria-label="${attr(t('Note actions'))}" title="${attr(t('Actions'))}">${I.more}</button>`;
  const lead = `<span class="vx-note-lead" aria-hidden="true">${noteIcon(n.path)}<span class="vx-note-thumb"></span></span>`;
  const place = folderPath(sub, rel);
  // While searching: the query marked in the title, and why the note matched.
  const hit = foundBy.get(n.path);
  const title = hit ? markQuery(noteTitle(n.path), query) : esc(called);
  const why = hit ? matchLineHtml(hit) : '';
  if (prefs.view === 'cards') {
    row.classList.add('card');
    row.innerHTML = `<span class="vx-card-top">${TICK}${lead}<span class="vx-note-name">${title}</span>${lock}${pin}${more}</span>${why}
      <span class="vx-note-ex"></span>
      <dl class="vx-props">
        <dt>${t('Folder')}</dt><dd>${folderPath(sub, sub)}</dd>
        <dt>${t('Tags')}</dt><dd class="vx-note-tags"><span class="vx-none">${t('None')}</span></dd>
        <dt>${order.k === 'created' || order.k === 'size' ? esc(sortName(order.k)) : t('Updated')}</dt><dd>${when}</dd>
        ${tc ? `<dt>${t('By')}</dt><dd>${by}<span>${esc(tc.actor)}</span></dd>` : ''}
      </dl>`;
  } else {
    // A table row on wide screens, stacked on phones.
    const leaf = sub ? baseName(sub) : ROOT_LABEL;
    row.innerHTML = `${TICK}${lead}<span class="vx-note-main">
      <span class="vx-note-l1"><span class="vx-note-name">${title}</span>${lock}${pin}</span>${why}
      <span class="vx-note-meta"><span class="vx-note-mf" title="${attr(sub || ROOT_LABEL)}"><i></i><span>${esc(leaf)}</span></span><span class="vx-note-fact">${when}</span>${by}</span>
    </span><span class="vx-note-fcol">${place}</span>
    <span class="vx-note-top">${by}${when}</span>${more}`;
  }
  paintExcerpt(row);

  const rename = (): void => {
    const name = row.querySelector<HTMLElement>('.vx-note-name');
    if (!name) return;
    row.draggable = false;
    void inlineEdit(name, stemTitle(n.name)).then((v) => {
      row.draggable = true;
      if (v) void renameNote(n.path, v);
    });
  };

  row.onclick = (e) => {
    const target = e.target as HTMLElement;
    if (target.closest('.vx-row-more')) {
      e.stopPropagation();
      noteMenu([n.path], target.closest('.vx-row-more') as HTMLElement, rename);
      return;
    }
    if (target.tagName === 'INPUT') return;
    focusPath = n.path;
    nav.openNote(n.path);
  };
  row.ondblclick = (e) => {
    if ((e.target as HTMLElement).closest('.vx-note-name')) {
      e.preventDefault();
      rename();
    }
  };
  row.oncontextmenu = (e) => {
    e.preventDefault();
    noteMenu([n.path], { x: e.clientX, y: e.clientY }, rename);
  };
  row.ondragstart = (e) => {
    const paths = selection.has(n.path) && selection.size > 1 ? Array.from(selection) : [n.path];
    startDrag(e, { kind: 'notes', paths }, paths.length > 1 ? tn(paths.length, '{n} note', '{n} notes') : noteTitle(n.path));
    row.classList.add('vx-dragsrc');
  };
  row.ondragend = () => {
    row.classList.remove('vx-dragsrc');
    endDrag();
  };
  (row as RenameRow)._rename = rename;
  return row;
}

/** Fill a row's excerpt and tags from the cache (a skeleton while loading). */
function paintExcerpt(row: HTMLElement): void {
  const ex = row.querySelector<HTMLElement>('.vx-note-ex');
  const tg = row.querySelector<HTMLElement>('.vx-note-tags');
  if (!ex || !tg) return;
  const e = excerptOf(row.dataset.path || '', Number(row.dataset.m) || 0);
  if (!e) {
    if (!ex.firstChild) ex.innerHTML = '<span class="vx-skel"></span>';
    return;
  }
  ex.classList.toggle('none', !e.text);
  ex.textContent = e.text || t('Empty note');
  // Only grid cards have an excerpt and tags, so a row that gets here is a card.
  const shown = e.tags.slice(0, 3);
  if (shown.length) tg.innerHTML = shown.map((x) => `<span class="vx-chip-tag" style="--tc:${hashColor(x)}"><i></i>${esc(x)}</span>`).join('');
  const th = row.querySelector<HTMLElement>('.vx-note-thumb');
  if (th && e.img && !th.firstChild) {
    const img = document.createElement('img');
    img.alt = '';
    img.loading = 'lazy';
    img.decoding = 'async';
    img.draggable = false;
    img.onerror = () => {
      img.remove();
      row.classList.remove('has-thumb');
    };
    img.src = e.img;
    th.appendChild(img);
    row.classList.add('has-thumb');
  }
}

/** Ask for excerpts of rows (nearly) on screen; rows that scroll away drop their queued request so on-screen rows never wait behind them. */
function watchExcerpts(rows: HTMLElement, scroller: HTMLElement): void {
  observer?.disconnect();
  const onScreen = new Set<string>();
  observer = new IntersectionObserver(
    (entries) => {
      for (const en of entries) {
        const r = en.target as HTMLElement;
        const p = r.dataset.path || '';
        if (!en.isIntersecting) {
          onScreen.delete(p);
          continue;
        }
        if (excerptOf(p, Number(r.dataset.m) || 0)) {
          observer?.unobserve(r);
          continue;
        }
        onScreen.add(p);
        wantExcerpt(p, Number(r.dataset.m) || 0);
      }
      keepExcerpts(onScreen);
    },
    // Measure against the list's own scroll box so the margin preloads the next rows.
    { root: scroller, rootMargin: '300px 0px' },
  );
  rows.querySelectorAll<HTMLElement>('.vx-note').forEach((r) => {
    if (!excerptOf(r.dataset.path || '', Number(r.dataset.m) || 0)) observer!.observe(r);
  });
}

onExcerpt((path) => {
  if (!listHost || !listHost.isConnected) return;
  listHost.querySelectorAll<HTMLElement>('.vx-note').forEach((r) => {
    if (r.dataset.path !== path) return;
    paintExcerpt(r);
    if (excerptOf(path, Number(r.dataset.m) || 0)) observer?.unobserve(r);
  });
});

/** Keys on a note of the list; ticking has its own (picks.ts). */
function onRowsKey(e: KeyboardEvent, rows: HTMLElement): void {
  const row = (e.target as HTMLElement).closest<HTMLElement>('.vx-note');
  if (!row || (e.target as HTMLElement).tagName === 'INPUT') return;
  const all = Array.from(rows.querySelectorAll<HTMLElement>('.vx-note'));
  const i = all.indexOf(row);
  const path = row.dataset.path || '';
  const go = (j: number): void => {
    const r = all[Math.max(0, Math.min(all.length - 1, j))];
    if (!r) return;
    all.forEach((x) => (x.tabIndex = -1));
    r.tabIndex = 0;
    r.focus();
    focusPath = r.dataset.path || null;
  };
  switch (e.key) {
    case 'ArrowDown':
      e.preventDefault();
      go(i + 1);
      break;
    case 'ArrowUp':
      e.preventDefault();
      go(i - 1);
      break;
    case 'Home':
      e.preventDefault();
      go(0);
      break;
    case 'End':
      e.preventDefault();
      go(all.length - 1);
      break;
    case 'Enter':
      e.preventDefault();
      nav.openNote(path);
      break;
    case 'F2':
      e.preventDefault();
      (row as RenameRow)._rename?.();
      break;
    case 'Delete':
      e.preventDefault();
      void deleteNotesToTrash([path]);
      break;
    case 'p':
    case 'P':
      if (!e.ctrlKey && !e.metaKey) {
        e.preventDefault();
        pinToggle('note', path);
      }
      break;
    case 'm':
    case 'M':
      if (!e.ctrlKey && !e.metaKey) {
        e.preventDefault();
        askMoveNotes([path]);
      }
      break;
    case 'ContextMenu':
      e.preventDefault();
      noteMenu([path], row, (row as RenameRow)._rename);
      break;
    default:
      break;
  }
}

/** Folder tiles and crumbs accept dropped notes and folders too. */
function wireFolderDrop(b: HTMLElement, path: string): void {
  // Pointer drags from the tree find it by this (TreeView.targetAt).
  b.dataset.dropFolder = path;
  b.ondragover = (e) => {
    const d = drag.cur;
    if (!d) return;
    const ok =
      d.kind === 'notes'
        ? d.paths.some((p) => dirOf(p) !== path)
        : d.kind === 'folder'
          ? !isInside(path, d.path) && dirOf(d.path) !== path
          : false;
    if (!ok) return;
    e.preventDefault();
    b.classList.add('vx-drop-into');
  };
  b.ondragleave = () => b.classList.remove('vx-drop-into');
  b.ondrop = (e) => {
    const d = drag.cur;
    if (!d) return;
    e.preventDefault();
    endDrag();
    if (d.kind === 'notes') void moveNotes(d.paths, path);
    else if (d.kind === 'folder') confirmFolderMove(d.path, path);
  };
}

export function resetListQuery(): void {
  query = '';
}

/** Back to the start ("Notes" in the menu): the Structure tab, no search. */
export function resetListView(): void {
  resetListQuery();
  tab = 'structure';
}

/** The tab on screen. */
export function listView(): NotesView {
  return tab;
}

/** Show `view` next time (an address with `?view=`). */
export function setListView(view: NotesView): void {
  tab = view;
}
