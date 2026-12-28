// "New changes from outside Memora" in the sidebar: notes or folders that appeared, were deleted, moved or
// renamed in the vault folder without going through Memora (by hand, or by a sync app). Only shown
// when there is something to show; each change can be marked as seen. The server keeps the list
// (/api/outside); nothing here moves or changes a note.

import { setCount } from '../ui/counts';
import { el, esc, attr, useStyles } from '../dom';
import { t, tn } from '../i18n';
import { apiGet, apiPost } from '../api';
import { toast } from '../toast';
import { I, folderGlyph, noteIcon } from './icons';
import { nav } from './nav';
import { hooks } from '../hooks';
import { state } from '../state';
import { baseName, dirOf, folderColor, folderIcon } from './store';
import { stemTitle } from '../format';

export interface OutsideItem {
  kind: 'added' | 'removed' | 'moved';
  what: 'note' | 'folder';
  path: string;
  from?: string;
  notes: number;
  paths: string[];
}

interface OutsideList {
  count: number;
  items: OutsideItem[];
}

/** Rows in the sidebar; the page has them all. */
const FEW = 3;
const LS_OPEN = 'memora.vault.outside.open.v1';

let list: OutsideList | null = null;
let sig = '';
let open = (() => {
  try {
    return localStorage.getItem(LS_OPEN) !== '0';
  } catch {
    return true;
  }
})();
const redraws = new Set<() => void>();
const repaint = (): void => redraws.forEach((fn) => fn());
let inflight: Promise<void> | null = null;

/** Called when the list changed (the tree and the page redraw). */
export function onOutsideChange(fn: () => void): void {
  redraws.add(fn);
}

/** Every change, or null while it was never read. */
export const outsideItems = (): OutsideItem[] | null => list && list.items;

/** Fetch the list again; redraws only when it changed. An older server (no route) shows nothing. */
export function loadOutside(): Promise<void> {
  if (inflight) return inflight;
  inflight = apiGet<OutsideList>('/api/outside')
    .then((r) => {
      const next = r && Array.isArray(r.items) ? r : { count: 0, items: [] };
      const s = JSON.stringify(next.items.map((i) => [i.kind, i.what, i.path, i.from || '', i.notes]));
      if (s !== sig) {
        const had = list && new Set(list.items.map((i) => i.kind + i.path));
        sig = s;
        list = next;
        setCount('outside', next.items.length);
        repaint();
        // The tree this page has was read before the change: without it the new note is "not found".
        if (had && !state.editing && next.items.some((i) => !had.has(i.kind + i.path))) void hooks.loadCore().then(() => state.page === 'vault' && hooks.refreshPage());
      }
    })
    .catch(() => {})
    .finally(() => {
      inflight = null;
    });
  return inflight;
}

// Changes made outside send no event: look again now and then while the page is in view.
let timer = 0;
function schedule(): void {
  window.clearInterval(timer);
  timer = window.setInterval(() => {
    if (!document.hidden) void loadOutside();
  }, 60_000);
}
document.addEventListener('visibilitychange', () => {
  if (!document.hidden) void loadOutside();
});
schedule();

export async function markSeen(paths: string[] | 'all', label: string): Promise<void> {
  try {
    await apiPost('/api/outside/seen', paths === 'all' ? { all: true } : { paths });
    toast(label, 'ok');
  } catch (e) {
    toast(t('Could not mark as seen: {error}', { error: (e as Error).message || '' }), 'err');
  }
  sig = '';
  await loadOutside();
}

/** A note's name as the tree shows it (no `.md`). */
function noteName(p: string): string {
  return stemTitle(baseName(p).replace(/\.md$/i, ''));
}

export function title(it: OutsideItem): string {
  return it.what === 'note' ? noteName(it.path) : baseName(it.path);
}

/** One line under the name: what happened, in plain words. */
export function what(it: OutsideItem): string {
  const n = it.notes;
  if (it.what === 'folder') {
    if (it.kind === 'added') return tn(n, 'New folder, {n} note', 'New folder, {n} notes');
    if (it.kind === 'removed') return tn(n, 'Folder deleted, {n} note', 'Folder deleted, {n} notes');
    const from = it.from || '';
    return dirOf(from) === dirOf(it.path)
      ? t('Renamed from {name}', { name: baseName(from) })
      : t('Moved from {place}', { place: dirOf(from) || t('the top level') });
  }
  if (it.kind === 'added') return dirOf(it.path) ? t('New in {place}', { place: dirOf(it.path) }) : t('New at the top level');
  if (it.kind === 'removed') return t('Deleted from {place}', { place: dirOf(it.path) || t('the top level') });
  const from = it.from || '';
  return dirOf(from) === dirOf(it.path)
    ? t('Renamed from {name}', { name: noteName(from) })
    : t('Moved from {place}', { place: dirOf(from) || t('the top level') });
}

const MARK: Record<OutsideItem['kind'], string> = {
  added: '<path d="M12 7v10M7 12h10"/>',
  removed: '<path d="M7 12h10"/>',
  moved: '<path d="M6 12h11M13 8l4 4-4 4"/>',
};

/** The icon with its small mark: added, deleted or moved. */
export function iconHTML(it: OutsideItem): string {
  const color = it.what === 'note' ? folderColor(dirOf(it.path)) : folderColor(it.path);
  const ico = it.what === 'note' ? noteIcon(it.path) : folderGlyph(folderIcon(it.path), false);
  return `<span class="vx-out-ico" style="color:${attr(color)}">${ico}<i class="vx-out-mark" aria-hidden="true"><svg viewBox="0 0 24 24">${MARK[it.kind]}</svg></i></span>`;
}

export function openItem(it: OutsideItem): void {
  if (it.kind === 'removed') return;
  if (it.what === 'note') nav.openNote(it.path);
  else nav.selectFolder(it.path);
}

/** A new chat with the request typed in; the owner reads it and sends it. */
export const askToSort = (): void =>
  hooks.askMnemo(
    '',
    t('Look at the new changes from outside Memora (list_outside) and sort them out: put new notes in the right folders, tag and link them, then mark what you handled as seen. Tell me your plan before you move anything.'),
  );

function row(it: OutsideItem): HTMLElement {
  const r = el('div', 'vx-out ' + it.kind);
  r.setAttribute('role', 'listitem');
  r.tabIndex = -1;
  r.dataset.nav = '1';
  r.dataset.key = 'out:' + it.kind + ':' + it.path;
  const gone = it.kind === 'removed';
  const name = title(it);
  r.innerHTML = `${iconHTML(it)}
    <span class="vx-out-txt"><span class="vx-out-name" title="${attr(it.from ? `${it.from} → ${it.path}` : it.path)}">${esc(name)}</span><span class="vx-out-sub">${esc(what(it))}</span></span>
    <button type="button" class="vx-out-ok" title="${attr(t('Mark as seen'))}" aria-label="${attr(t('Mark {name} as seen', { name }))}">${I.check}</button>`;
  const go = (): void => openItem(it);
  r.onclick = (e) => {
    if ((e.target as HTMLElement).closest('.vx-out-ok')) return;
    go();
  };
  r.onkeydown = (e) => {
    if (e.key === 'Enter') go();
  };
  r.querySelector<HTMLButtonElement>('.vx-out-ok')!.onclick = (e) => {
    e.stopPropagation();
    void markSeen(it.paths, t('Marked {name} as seen', { name }));
  };
  if (gone) r.classList.add('gone');
  return r;
}

/** The section, or null when nothing changed outside Memora. */
export function outsideSection(): HTMLElement | null {
  const items = list?.items || [];
  if (!items.length) return null;
  useStyles('vault-outside-css', OUTSIDE_CSS);
  const sec = el('section', 'vx-sec vx-outside' + (open ? '' : ' folded'));
  const head = el(
    'header',
    'vx-sec-head vx-fold',
    `<span class="vx-sec-title">${I.warn}<span class="vx-out-title" title="${attr(t('Made in the vault folder by hand or by another app, such as a sync tool. Mnemo and agents connected over MCP see this list too.'))}">${t('New changes from outside Memora')} <span class="vx-sec-count">${items.length}</span></span></span>
     <span class="vx-sec-acts"><button type="button" class="vx-icon-btn vx-out-all" title="${attr(t('Mark all as seen'))}" aria-label="${attr(t('Mark all as seen'))}">${I.check}</button></span>
     <span class="vx-fold-caret">${I.caret}</span>`,
  );
  head.setAttribute('role', 'button');
  head.tabIndex = 0;
  head.setAttribute('aria-expanded', String(open));
  const toggle = (): void => {
    open = !open;
    try {
      localStorage.setItem(LS_OPEN, open ? '1' : '0');
    } catch {
      /* private mode */
    }
    sec.classList.toggle('folded', !open);
    head.setAttribute('aria-expanded', String(open));
    body.inert = !open;
  };
  head.onclick = (e) => {
    if ((e.target as HTMLElement).closest('.vx-out-all')) return;
    toggle();
  };
  head.onkeydown = (e) => {
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      toggle();
    }
  };
  head.querySelector<HTMLButtonElement>('.vx-out-all')!.onclick = (e) => {
    e.stopPropagation();
    void markSeen('all', t('Marked every change as seen'));
  };
  sec.appendChild(head);

  const body = el('div', 'vx-sec-body vx-out-body');
  body.inert = !open;
  const inner = el('div', 'vx-out-in');
  const rows = el('div', 'vx-out-list');
  rows.setAttribute('role', 'list');
  items.slice(0, FEW).forEach((it) => rows.appendChild(row(it)));
  inner.appendChild(rows);
  if (items.length > FEW) {
    const more = el('a', 'vx-out-more', esc(t('Show all {n}', { n: items.length }))) as HTMLAnchorElement;
    more.href = '/outside';
    more.onclick = (e) => {
      // Ctrl/Cmd/Shift/middle click opens it in a new tab, as any link.
      if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
      e.preventDefault();
      hooks.go('outside');
    };
    inner.appendChild(more);
  }
  const ask = el('button', 'vx-out-ask', `${I.mnemo}<span>${esc(t('Ask Mnemo to sort these out'))}</span>`) as HTMLButtonElement;
  ask.type = 'button';
  ask.onclick = askToSort;
  inner.appendChild(ask);
  body.appendChild(inner);
  sec.appendChild(body);
  return sec;
}

export const OUTSIDE_CSS = `
.vx-outside .vx-sec-title .vx-i{color:var(--warn)}
.vx-outside .vx-sec-head{align-items:flex-start}
.vx-outside .vx-sec-title{min-width:0;align-items:flex-start}
.vx-out-title{white-space:normal;line-height:1.35}
.vx-outside .vx-sec-acts,.vx-outside .vx-fold-caret{margin-top:-2px}
.vx-out-body{display:grid;grid-template-rows:1fr;transition:grid-template-rows .25s cubic-bezier(.2,.8,.2,1)}
.vx-outside.folded .vx-out-body{grid-template-rows:0fr}
.vx-out-in{min-height:0;overflow:hidden;display:flex;flex-direction:column;gap:2px;padding:6px 2px 6px}
.vx-out-list{display:flex;flex-direction:column;gap:1px}
.vx-out{display:flex;align-items:center;gap:9px;padding:5px 8px;border-radius:8px;cursor:pointer;min-height:38px}
.vx-out:hover{background:var(--hover)}
.vx-out.gone{cursor:default}
.vx-out.gone .vx-out-name{text-decoration:line-through;text-decoration-color:color-mix(in srgb,var(--muted) 60%,transparent);color:var(--muted)}
.vx-out-ico{position:relative;display:inline-flex;flex:none}
.vx-out-mark{position:absolute;right:-5px;bottom:-4px;width:13px;height:13px;border-radius:50%;display:grid;place-items:center;
  background:var(--ok,#16a34a);box-shadow:0 0 0 2px var(--panel,var(--bg))}
.vx-out.removed .vx-out-mark{background:var(--danger,#dc2626)}
.vx-out.moved .vx-out-mark{background:var(--accent,#0ea5e9)}
.vx-out-mark svg{width:9px;height:9px;fill:none;stroke:#fff;stroke-width:3;stroke-linecap:round;stroke-linejoin:round}
.vx-out-txt{flex:1;min-width:0;display:flex;flex-direction:column;line-height:1.25}
.vx-out-name{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.vx-out-sub{font-size:11.5px;color:var(--muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.vx-out-ok{opacity:0;flex:none;border:0;background:none;color:var(--muted);cursor:pointer;padding:4px;border-radius:6px;display:inline-flex}
.vx-out-ok .vx-i{width:14px;height:14px}
.vx-out:hover .vx-out-ok,.vx-out:focus-within .vx-out-ok{opacity:1}
.vx-out-ok:hover{color:var(--ok,#16a34a);background:var(--panel)}
.vx-out-ask{align-self:flex-start;display:inline-flex;align-items:center;gap:7px;margin:6px 6px 2px;padding:6px 11px;border:1px solid var(--line);border-radius:999px;
  background:none;color:var(--fg);font:inherit;font-size:12.5px;font-weight:600;cursor:pointer}
.vx-out-ask:hover{background:var(--hover);border-color:var(--line-strong,var(--line))}
.vx-out-ask .vx-i{width:15px;height:15px;color:var(--accent)}
@media (max-width:760px){.vx-out-ask{min-height:40px;padding:8px 14px}}
.vx-out-more{align-self:flex-start;margin:2px 8px 0;border:0;background:none;color:var(--accent);font:inherit;font-size:12px;font-weight:600;cursor:pointer;padding:2px 0;text-decoration:none}
.vx-out-more:hover{text-decoration:underline}
@media (hover:none){.vx-out-ok{opacity:1}}
@media (max-width:760px){.vx-out{min-height:44px}.vx-out-ok{opacity:1;padding:8px}}
@media (prefers-reduced-motion:reduce){.vx-out-body{transition:none}}
`;
