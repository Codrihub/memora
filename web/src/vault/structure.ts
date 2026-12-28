// The Notes page's Structure tab: the whole folder tree on one roomy page. A folder opens to its
// subfolders, then its notes. Folders open and close on their own (structure-model.ts), children are
// drawn only once opened, long note lists come in pages, and what is open is kept for this tab's
// session. One click does one thing: a folder's row opens and closes it, the button at its end goes to
// the folder, a note's row opens the note.

import { attr, el, esc, useStyles } from '../dom';
import { t, tn } from '../i18n';
import type { NoteRef } from '../types';
import { I, folderGlyph, noteIcon } from './icons';
import { folderMenu, noteMenu } from './menus';
import { nav } from './nav';
import { folderAt, folderColor, folderIcon, type FolderNode } from './store';
import { TICK } from './picks';
import { factHTML, foldersIn, kept, notesIn, shownName, sortButton } from './sort-menu';
import type { Order } from './sort-model';
import { closeFolderIn, inside, openDiff, openFolderIn, restoreOpen, toggleFolderIn } from './structure-model';

const SS_KEY = 'memora.vx.structure.v2';
/** Notes drawn per folder before a "Show more" row. */
const NOTE_PAGE = 150;

/** The open folders below the one on screen (full paths, a folder after the ones it is in). */
let open: string[] = [];
let openBase: string | null = null;
/** How many notes each open folder shows (grows with "Show more"). */
const shown = new Map<string, number>();
/** The row that had the keyboard last (`f:<path>` or `n:<path>`). */
let focusKey: string | null = null;

/** Every folder left open, on any page of this tab. */
function saved(): string[] {
  try {
    const v: unknown = JSON.parse(sessionStorage.getItem(SS_KEY) || '[]');
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];
  } catch {
    return [];
  }
}

function save(): void {
  const base = openBase || '';
  try {
    sessionStorage.setItem(SS_KEY, JSON.stringify([...saved().filter((p) => p === base || !inside(p, base)), ...open]));
  } catch {
    /* storage blocked */
  }
}

const GO =
  '<svg class="vx-i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h14M13 6l6 6-6 6"/></svg>';

const reduced = (): boolean => window.matchMedia('(prefers-reduced-motion: reduce)').matches;
/** Folders and notes run from A to Z until a folder has an order of its own. */
const USUAL: Order = { k: 'title', d: 1 };

/** What can be done with a row, for whoever does not right-click. */
const dotsHTML = (label: string): string => `<button type="button" class="vx-st-dots" data-dots tabindex="-1" aria-haspopup="menu" title="${attr(t('Actions'))}" aria-label="${attr(label)}">${I.more}</button>`;

function folderItem(f: FolderNode, level: number): HTMLElement {
  const li = el('li', 'vx-st-item is-folder');
  li.setAttribute('role', 'treeitem');
  li.setAttribute('aria-level', String(level));
  li.setAttribute('aria-expanded', 'false');
  li.tabIndex = -1;
  li.dataset.folder = f.path;
  li.dataset.pk = 'folder';
  li.dataset.key = 'f:' + f.path;
  const bits: string[] = [];
  if (f.children.length) bits.push(tn(f.children.length, '{n} folder', '{n} folders'));
  bits.push(tn(f.total, '{n} note', '{n} notes'));
  li.innerHTML = `<div class="vx-st-row" style="--lv:${level - 1}">${TICK}
    <span class="vx-st-tw" aria-hidden="true">${I.caret}</span>
    <span class="vx-st-ico" style="color:${attr(folderColor(f.path))}">${folderGlyph(folderIcon(f.path), false)}</span>
    <span class="vx-st-name" dir="auto">${esc(f.name)}</span>
    <span class="vx-st-meta">${bits.join(' · ')}</span>
    ${dotsHTML(t('Folder actions'))}<button type="button" class="vx-st-go" tabindex="-1" title="${attr(t('Open {name}', { name: f.name }))}" aria-label="${attr(t('Open {name}', { name: f.name }))}">${GO}</button>
  </div><div class="vx-st-kids"><ul class="vx-st-group" role="group" style="--glv:${level - 1}"></ul></div>`;
  return li;
}

function noteItem(n: NoteRef, level: number, o: Order): HTMLElement {
  const li = el('li', 'vx-st-item is-note');
  li.setAttribute('role', 'treeitem');
  li.setAttribute('aria-level', String(level));
  li.tabIndex = -1;
  li.dataset.note = n.path;
  li.dataset.pk = 'note';
  li.dataset.key = 'n:' + n.path;
  li.innerHTML = `<div class="vx-st-row" style="--lv:${level - 1}">${TICK}
    <span class="vx-st-tw none" aria-hidden="true"></span>
    <span class="vx-st-ico">${noteIcon(n.path)}</span>
    <span class="vx-st-nname" dir="auto">${esc(shownName(n, o))}</span>
    <span class="vx-st-meta">${factHTML(n, o)}</span>
    ${dotsHTML(t('Note actions'))}
  </div>`;
  return li;
}

/** Fill a folder's group: subfolders, then its notes (a page at a time). */
function fill(group: HTMLElement, f: FolderNode, level: number): void {
  group.replaceChildren();
  for (const c of foldersIn(f)) group.appendChild(folderItem(c, level));
  const order = kept(f.path) || USUAL;
  const notes = notesIn(f, USUAL);
  const limit = shown.get(f.path) ?? NOTE_PAGE;
  for (const n of notes.slice(0, limit)) group.appendChild(noteItem(n, level, order));
  if (notes.length > limit) {
    const more = el('li', 'vx-st-more');
    more.setAttribute('role', 'none');
    more.innerHTML = `<button type="button" class="vx-st-morebtn" style="--lv:${level - 1}" data-more="${attr(f.path)}">${t('Show {n} more', {
      n: Math.min(NOTE_PAGE, notes.length - limit),
    })}</button>`;
    group.appendChild(more);
  }
  if (!group.childElementCount) {
    const empty = el('li', 'vx-st-empty', `<span style="--lv:${level - 1}">${t('Empty folder')}</span>`);
    empty.setAttribute('role', 'none');
    group.appendChild(empty);
  }
}

function itemOf(tree: HTMLElement, path: string): HTMLElement | null {
  return tree.querySelector<HTMLElement>(`li[data-folder="${CSS.escape(path)}"]`);
}

/** Open or close one folder row; `animate` false for restoring what was open. */
function setOpen(li: HTMLElement | null, on: boolean, animate: boolean): void {
  if (!li) return;
  const path = li.dataset.folder || '';
  const f = folderAt(path);
  const group = li.querySelector<HTMLElement>(':scope > .vx-st-kids > .vx-st-group');
  const kids = li.querySelector<HTMLElement>(':scope > .vx-st-kids');
  if (!f || !group || !kids) return;
  const level = Number(li.getAttribute('aria-level')) || 1;
  const ico = li.querySelector<HTMLElement>(':scope > .vx-st-row .vx-st-ico');
  if (on) {
    if (li.getAttribute('aria-expanded') === 'true' && group.childElementCount) return;
    fill(group, f, level + 1);
    if (ico) ico.innerHTML = folderGlyph(folderIcon(path), true);
    if (animate && !reduced()) {
      kids.classList.add('anim');
      // The closed height first, so the open one transitions.
      void kids.offsetHeight;
    } else kids.classList.remove('anim');
    li.setAttribute('aria-expanded', 'true');
    return;
  }
  if (li.getAttribute('aria-expanded') !== 'true') return;
  if (ico) ico.innerHTML = folderGlyph(folderIcon(path), false);
  li.setAttribute('aria-expanded', 'false');
  shown.delete(path);
  // Closed folders keep nothing drawn: big trees stay light.
  const clear = (): void => {
    if (li.getAttribute('aria-expanded') === 'false') group.replaceChildren();
  };
  if (animate && !reduced()) {
    kids.classList.add('anim');
    window.setTimeout(clear, 260);
  } else clear();
}

function apply(tree: HTMLElement, next: string[], animate: boolean): void {
  const diff = openDiff(open, next);
  open = next;
  save();
  for (const p of diff.close) setOpen(itemOf(tree, p), false, animate);
  for (const p of diff.open) setOpen(itemOf(tree, p), true, animate);
}

/** Rows a person can reach now: every row whose folders above it are open. */
function visible(tree: HTMLElement): HTMLElement[] {
  return Array.from(tree.querySelectorAll<HTMLElement>('li[role=treeitem]')).filter(
    (li) => !li.parentElement?.closest('li[aria-expanded=false]'),
  );
}

function focusItem(tree: HTMLElement, li: HTMLElement | null | undefined): void {
  if (!li) return;
  tree.querySelectorAll<HTMLElement>('li[role=treeitem][tabindex="0"]').forEach((x) => (x.tabIndex = -1));
  li.tabIndex = 0;
  focusKey = li.dataset.key || null;
  li.focus({ preventScroll: false });
}

function parentItem(li: HTMLElement): HTMLElement | null {
  return li.parentElement?.closest<HTMLElement>('li[role=treeitem]') || null;
}

export interface StructureOpts {
  /** Enter animation of the tab body. */
  anim: '' | 'left' | 'right';
  /** Put the keyboard back on the last row (the list was redrawn while it had focus). */
  refocus: boolean;
  /** A folder's own button: show that folder. */
  openFolder: (path: string) => void;
}

/** The Structure tab's body for the folder `base`. */
export function structureSection(base: FolderNode, opts: StructureOpts): HTMLElement {
  useStyles('vx-structure-css', STYLES);
  if (openBase !== base.path) shown.clear();
  // Also when the tree changed under it: a folder that is gone takes its place with it.
  open = restoreOpen(openBase === base.path ? open : saved(), base.path, (p) => !!folderAt(p));
  openBase = base.path;
  const sec = el('section', 'vx-bsec vx-tabbody vx-st-sec');
  if (opts.anim) sec.classList.add('in-' + opts.anim);
  sec.setAttribute('aria-label', t('Structure'));
  const card = el('div', 'vx-lcard vx-st-card');
  const head = el('div', 'vx-ltools');
  // The tree starts at the open folder: name it, so it is clear where the hierarchy hangs from.
  const from = base.path ? `<span class="vx-st-from" title="${attr(base.path)}">${esc(base.path)}</span>` : '';
  head.innerHTML = `<h2 class="vx-label">${t('Structure')}</h2>${from}<span class="vx-grow"></span>
    <button type="button" class="btn sm ghost vx-st-fold" data-fold title="${attr(t('Close all subfolders'))}">${I.foldUp}<span>${t('Close all')}</span></button>`;
  head.querySelector('[data-fold]')!.before(sortButton(base.path, USUAL));
  card.appendChild(head);
  const tree = el('ul', 'vx-st');
  tree.setAttribute('role', 'tree');
  tree.setAttribute('aria-label', t('Folders and notes'));
  fill(tree, base, 1);
  card.appendChild(tree);
  sec.appendChild(card);

  // What was open comes back at once (no motion), then the keyboard position.
  const want = open;
  open = [];
  apply(tree, want, false);
  const rows = visible(tree);
  const cur = rows.find((r) => r.dataset.key === focusKey) || rows[0];
  if (cur) cur.tabIndex = 0;
  if (opts.refocus && cur) requestAnimationFrame(() => cur.isConnected && cur.focus({ preventScroll: true }));

  head.querySelector<HTMLElement>('[data-fold]')!.onclick = () => apply(tree, [], true);

  const toggle = (li: HTMLElement): void => apply(tree, toggleFolderIn(open, li.dataset.folder || '', base.path), true);

  tree.onclick = (e) => {
    const target = e.target as HTMLElement;
    const moreBtn = target.closest<HTMLElement>('[data-more]');
    if (moreBtn) {
      const p = moreBtn.dataset.more || '';
      const f = folderAt(p);
      if (!f) return;
      shown.set(p, (shown.get(p) ?? NOTE_PAGE) + NOTE_PAGE);
      if (p === base.path) {
        // The top level: draw it again with the same folders open.
        const keep = open;
        open = [];
        fill(tree, base, 1);
        apply(tree, keep, false);
        return;
      }
      const owner = itemOf(tree, p);
      if (!owner) return;
      const group = owner.querySelector<HTMLElement>(':scope > .vx-st-kids > .vx-st-group');
      if (group) fill(group, f, (Number(owner.getAttribute('aria-level')) || 1) + 1);
      return;
    }
    const li = target.closest<HTMLElement>('li[role=treeitem]');
    if (!li) return;
    focusItem(tree, li);
    const dots = target.closest<HTMLElement>('[data-dots]');
    if (dots) {
      if (li.dataset.note) noteMenu([li.dataset.note], dots);
      else folderMenu(li.dataset.folder || '', dots);
      return;
    }
    if (li.dataset.note) {
      nav.openNote(li.dataset.note);
      return;
    }
    if (target.closest('.vx-st-go')) {
      opts.openFolder(li.dataset.folder || '');
      return;
    }
    // A double click counts once, so the folder does not open and close again.
    if (e.detail < 2) toggle(li);
  };
  tree.oncontextmenu = (e) => {
    const li = (e.target as HTMLElement).closest<HTMLElement>('li[role=treeitem]');
    if (!li) return;
    e.preventDefault();
    if (li.dataset.note) noteMenu([li.dataset.note], { x: e.clientX, y: e.clientY });
    else folderMenu(li.dataset.folder || '', { x: e.clientX, y: e.clientY });
  };
  tree.onkeydown = (e) => {
    const li = (e.target as HTMLElement).closest<HTMLElement>('li[role=treeitem]');
    if (!li || e.ctrlKey || e.metaKey || e.altKey) return;
    const all = visible(tree);
    const i = all.indexOf(li);
    const folder = li.dataset.folder;
    const isFolder = folder != null;
    const isOpen = li.getAttribute('aria-expanded') === 'true';
    switch (e.key) {
      case 'ArrowDown':
        focusItem(tree, all[Math.min(all.length - 1, i + 1)]);
        break;
      case 'ArrowUp':
        focusItem(tree, all[Math.max(0, i - 1)]);
        break;
      case 'Home':
        focusItem(tree, all[0]);
        break;
      case 'End':
        focusItem(tree, all[all.length - 1]);
        break;
      case 'ArrowRight':
        if (!isFolder) return;
        if (!isOpen) apply(tree, openFolderIn(open, folder, base.path), true);
        else focusItem(tree, li.querySelector<HTMLElement>(':scope > .vx-st-kids li[role=treeitem]'));
        break;
      case 'ArrowLeft':
        if (isFolder && isOpen) apply(tree, closeFolderIn(open, folder), true);
        else focusItem(tree, parentItem(li));
        break;
      case 'Enter':
        if (!isFolder) nav.openNote(li.dataset.note || '');
        else if (e.shiftKey) opts.openFolder(folder);
        else toggle(li);
        break;
      case ' ':
        if (!isFolder) return;
        toggle(li);
        break;
      case 'ContextMenu':
        if (isFolder) folderMenu(folder, li);
        else noteMenu([li.dataset.note || ''], li);
        break;
      default:
        return;
    }
    e.preventDefault();
  };
  return sec;
}

/** Forget what was open (a new vault). */
export function resetStructure(): void {
  open = [];
  openBase = null;
  shown.clear();
  focusKey = null;
  try {
    sessionStorage.removeItem(SS_KEY);
  } catch {
    /* storage blocked */
  }
}

const STYLES = `
.vx-st-card{padding-bottom:6px}
.vx-st-fold .vx-i{width:14px;height:14px}
.vx-st,.vx-st-group{list-style:none;margin:0;padding:0}
.vx-st{padding:2px 4px 4px}
.vx-st-item{outline:none}
.vx-st-row{display:flex;align-items:center;gap:10px;min-height:44px;padding:0 12px 0 calc(10px + min(var(--lv,0),10) * 22px);border-radius:10px;cursor:pointer;
  color:var(--fg);transition:background .15s;user-select:none;-webkit-user-select:none}
.vx-st-row:hover{background:var(--hover)}
.vx-st-item:focus-visible>.vx-st-row{outline:2px solid var(--accent);outline-offset:-2px}
.vx-st-tw{flex:none;display:grid;place-items:center;width:18px;height:18px;color:var(--muted)}
.vx-st-tw .vx-i{width:14px;height:14px;transition:transform .2s var(--ease-out,ease-out)}
.vx-st-item[aria-expanded=true]>.vx-st-row .vx-st-tw .vx-i{transform:rotate(90deg)}
.vx-st-tw.none{visibility:hidden}
.vx-st-ico{flex:none;display:grid;place-items:center;width:20px;color:var(--muted)}
.vx-st-ico .vx-i{width:18px;height:18px;stroke-width:1.7}
.vx-st-name{flex:0 1 auto;min-width:0;font-size:14.5px;font-weight:600;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
/* The row's actions: there at once on touch, with the pointer or the keyboard elsewhere. */
.vx-st-dots{flex:none;display:grid;place-items:center;width:34px;height:34px;margin-inline:2px -4px;border-radius:9px;color:var(--text-3);transition:background .15s,color .15s,opacity .12s}
.vx-st-dots .vx-i{width:17px;height:17px}
.vx-st-row:hover .vx-st-dots{color:var(--text-2)}
.vx-st-dots:hover{background:color-mix(in srgb,var(--fg) 9%,transparent);color:var(--fg)}
.vx-st-dots+.vx-st-go{margin-inline-start:0}
/* Goes to the folder; its own place, so it never fights with opening and closing the row. */
.vx-st-go{flex:none;display:grid;place-items:center;width:34px;height:34px;margin-inline:2px -6px;border-radius:9px;color:var(--text-3);transition:background .15s,color .15s}
.vx-st-go .vx-i{width:16px;height:16px}
.vx-st-row:hover .vx-st-go{color:var(--text-2)}
.vx-st-go:hover{background:color-mix(in srgb,var(--fg) 9%,transparent);color:var(--fg)}
.vx-st-go:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
[dir=rtl] .vx-st-go .vx-i{transform:scaleX(-1)}
.vx-st-nname{flex:1;min-width:0;font-size:14px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.vx-st-meta{flex:none;margin-inline-start:auto;font-size:12.5px;color:var(--muted);white-space:nowrap;font-variant-numeric:tabular-nums}
.vx-st-kids{display:grid;grid-template-rows:0fr}
.vx-st-kids.anim{transition:grid-template-rows .22s var(--ease-out,ease-out)}
.vx-st-item[aria-expanded=true]>.vx-st-kids{grid-template-rows:1fr}
.vx-st-kids>.vx-st-group{min-height:0;overflow:hidden;position:relative}
.vx-st-item[aria-expanded=true]>.vx-st-kids>.vx-st-group::before{content:"";position:absolute;top:2px;bottom:8px;
  left:calc(19px + min(var(--glv,0),10) * 22px);border-left:1px solid var(--line)}
.vx-st-more,.vx-st-empty{display:block}
.vx-st-morebtn{display:block;width:100%;min-height:40px;padding:0 12px 0 calc(10px + min(var(--lv,0),10) * 22px + 28px);border:0;border-radius:10px;background:none;
  color:var(--accent);font:inherit;font-size:13px;font-weight:600;text-align:start;cursor:pointer}
.vx-st-morebtn:hover{background:var(--hover)}
.vx-st-empty span{display:block;padding:10px 12px 10px calc(10px + min(var(--lv,0),10) * 22px + 28px);font-size:13px;color:var(--muted)}
@media (max-width:760px){
  .vx-st-row{min-height:48px;padding-left:calc(6px + min(var(--lv,0),6) * 16px)}
  .vx-st-morebtn,.vx-st-empty span{padding-left:calc(6px + min(var(--lv,0),6) * 16px + 28px)}
  .vx-st-item[aria-expanded=true]>.vx-st-kids>.vx-st-group::before{left:calc(15px + min(var(--glv,0),6) * 16px)}
  .vx-st-item.is-folder .vx-st-meta{display:none}
  .vx-st-item.is-folder .vx-st-dots{margin-inline-start:auto}
  .vx-st-dots,.vx-st-go{width:42px;height:44px}
}
.vx-st-from{min-width:0;margin-left:10px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;color:var(--muted);font-size:13px}
.vx-st-card .vx-label{flex:none}
@media (max-width:760px){.vx-st-from{display:none}}
@media (max-width:360px){.vx-st-item.is-note .vx-st-meta{display:none}}
@media (prefers-reduced-motion:reduce){.vx-st-kids.anim,.vx-st-tw .vx-i{transition:none}}
`;
