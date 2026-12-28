// The Sort button and its panel. What is picked is kept on the server for the folder it was picked
// in, so every device, Mnemo and every agent sees the same order, and Activity says who changed it.

import { apiPost } from '../api';
import { attr, el, esc, useStyles } from '../dom';
import { fmtBytes, fmtTs, relTs } from '../format';
import { hooks } from '../hooks';
import { t } from '../i18n';
import { noteTitle, state } from '../state';
import type { NoteRef } from '../types';
import { icon } from '../ui/icons';
import { openPopOver, type PopOver } from '../ui/pop-over';
import { byOrder, foldersBy, orderIn, SORT_KEYS, usual, type Order, type SortKey } from './sort-model';
import { orderWords, sortName, way } from './sort-words';
import { baseName, dirOf, ROOT_LABEL, type FolderNode } from './store';
import { undoToast } from './ui';

/** Picked here and not answered by the server yet; null = back to the folder above. */
const fresh = new Map<string, Order | null>();

/** The order kept for a folder, with the folder it comes from; null when none was ever picked. */
export function kept(path: string): (Order & { from: string }) | null {
  if (!fresh.size) return orderIn(state.folderMeta, path);
  const meta: Record<string, { sort?: string; order?: string } | undefined> = { ...state.folderMeta };
  for (const [p, o] of fresh) meta[p || 'Root'] = o ? { sort: o.k, order: o.d < 0 ? 'desc' : 'asc' } : {};
  return orderIn(meta, path);
}

/** The folders in `f`, in its order (by name when it has none). */
export function foldersIn(f: FolderNode): FolderNode[] {
  const o = kept(f.path);
  return o ? f.children.slice().sort(foldersBy(o)) : f.children;
}

/** The notes right in `f`, in its order, else in `otherwise` (left as they are without one). */
export function notesIn(f: FolderNode, otherwise?: Order): NoteRef[] {
  const o = kept(f.path) || otherwise;
  return o ? f.notes.slice().sort(byOrder(o, noteTitle)) : f.notes;
}

/** A list sorted by file name shows the file names, or its order would look random. */
export const shownName = (n: NoteRef, o: Order | null): string => (o?.k === 'name' ? n.name : noteTitle(n.path));

/** Draw what the order changes: the tree, and the Notes page when it is open. */
function redraw(): void {
  if (state.page === 'vault' && !state.editing) hooks.refreshPage();
  hooks.refreshTree();
}

/** What a row says about a note: the date or size the list is sorted by, else its last change. */
export function factHTML(n: NoteRef, o: Order | null): string {
  if (o?.k === 'size') return esc(fmtBytes(n.size || 0));
  const at = (o?.k === 'created' && n.created) || n.mtime;
  return at ? `<time title="${attr(fmtTs(at))}">${esc(relTs(at))}</time>` : '';
}

const timers = new Map<string, number>();

/** Keep an order for a folder (null: that of the folder above again). Shown at once, saved a moment later. */
export function setOrder(path: string, o: Order | null): void {
  fresh.set(path, o);
  redraw();
  window.clearTimeout(timers.get(path));
  timers.set(
    path,
    window.setTimeout(() => {
      void apiPost('/api/folder-meta', { folder: path || 'Root', sort: o ? o.k : '', ...(o ? { order: o.d < 0 ? 'desc' : 'asc' } : {}) })
        .then(() => {
          const key = path || 'Root';
          const { sort: _s, order: _o, ...rest } = state.folderMeta[key] || {};
          state.folderMeta[key] = o ? { ...rest, sort: o.k, order: o.d < 0 ? 'desc' : 'asc' } : rest;
        })
        .catch((e: Error) => undoToast(t('Could not keep the order: {error}', { error: e.message }), null, 'err'))
        .finally(() => {
          if (fresh.get(path) !== o) return;
          fresh.delete(path);
          redraw();
        });
    }, 500),
  );
}

let open: PopOver | null = null;

/** The panel for `path`; `now` is what it shows while no order was picked. */
export function openSort(at: HTMLElement | { x: number; y: number }, path: string, now: Order): void {
  useStyles('vx-sort-css', STYLES);
  open?.close(false);
  let spot: HTMLElement | null = null;
  if (!(at instanceof HTMLElement)) {
    spot = el('i', 'vx-sort-spot');
    spot.style.left = at.x + 'px';
    spot.style.top = at.y + 'px';
    document.body.append(spot);
  }
  const btn = spot || (at as HTMLElement);
  const shown = open = openPopOver(btn, {
    title: path ? t('Sort {name}', { name: baseName(path) }) : t('Sort {name}', { name: ROOT_LABEL }),
    label: t('Sort by'),
    className: 'vx-sort',
    html: '<div class="vx-sort-b"></div>',
    // The page behind is drawn again with every pick, its button with it.
    anchor: () => (btn.isConnected ? btn : document.querySelector<HTMLElement>(`[data-sortb="${CSS.escape(path)}"]`)),
    end: !spot,
    onClose: () => {
      spot?.remove();
      if (open === shown) open = null;
    },
  });
  const body = shown.pop.querySelector<HTMLElement>('.vx-sort-b')!;
  const draw = (): void => {
    const k = kept(path);
    const o = k || now;
    const own = !!k && k.from === path;
    const up = path ? dirOf(path) : '';
    const above = path ? kept(up) : null;
    body.innerHTML = `<div class="vx-sort-l" role="radiogroup" aria-label="${attr(t('Sort by'))}">${SORT_KEYS.map(
      (x) => `<button type="button" role="radio" data-k="${x}" aria-checked="${o.k === x}"><span>${esc(sortName(x))}</span>${o.k === x ? icon('check') : ''}</button>`,
    ).join('')}</div>
      <div class="vx-sort-d" role="radiogroup" aria-label="${attr(t('Direction'))}">${([usual(o.k).d, -usual(o.k).d] as (1 | -1)[])
        .map((d) => `<button type="button" role="radio" data-d="${d}" aria-checked="${o.d === d}">${esc(way(o.k, d))}</button>`)
        .join('')}</div>
      ${
        own
          ? `<button type="button" class="vx-sort-r" data-reset>${icon('refresh')}<span>${path ? t('Same as {name}', { name: esc(up ? baseName(up) : ROOT_LABEL) }) : t('Back to the usual order')}${above ? `<small>${esc(orderWords(above))}</small>` : ''}</span></button>`
          : ''
      }
      <p>${path ? t('Kept for this folder and the ones in it, on every device and for your AIs.') : t('Kept for every folder without its own order, on every device and for your AIs.')}</p>`;
  };
  draw();
  shown.place();
  body.onclick = (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('button');
    if (!b) return;
    const o = kept(path) || now;
    if (b.dataset.k) setOrder(path, b.dataset.k === o.k ? { k: o.k, d: o.d } : usual(b.dataset.k as SortKey));
    else if (b.dataset.d) setOrder(path, { k: o.k, d: Number(b.dataset.d) as 1 | -1 });
    else if (b.dataset.reset != null) setOrder(path, null);
    draw();
    shown.place();
  };
}

/** The Sort button of a page: what `path` is sorted by, and which way. */
export function sortButton(path: string, now: Order): HTMLButtonElement {
  useStyles('vx-sort-css', STYLES);
  const o = kept(path) || now;
  const b = el('button', 'vx-sortb') as HTMLButtonElement;
  b.type = 'button';
  b.dataset.sortb = path;
  b.title = t('Sort by {name}', { name: orderWords(o) });
  b.setAttribute('aria-label', b.title);
  b.setAttribute('aria-haspopup', 'dialog');
  b.innerHTML = `${ICO}<span>${esc(sortName(o.k))}</span><i class="${o.d < 0 ? 'desc' : ''}" aria-hidden="true">${icon('arrow-down')}</i>`;
  b.onclick = () => openSort(b, path, now);
  return b;
}

const ICO = '<svg class="vx-i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 7h11M4 12h8M4 17h5M18 8v10M15 15l3 3 3-3"/></svg>';
export const SORT_ICON = ICO;

const STYLES = `
.vx-sortb{display:inline-flex;align-items:center;gap:7px;flex:none;height:32px;padding:0 10px;border:0;border-radius:8px;background:none;color:var(--text-2);font:inherit;font-size:13px;white-space:nowrap;cursor:pointer;transition:background .15s,color .15s}
.vx-sortb:hover,.vx-sortb[aria-expanded=true]{background:var(--hover);color:var(--fg)}
.vx-sortb:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.vx-sortb .vx-i{width:16px;height:16px}
.vx-sortb i{display:inline-grid;transform:rotate(180deg);transition:transform .2s}
.vx-sortb i.desc{transform:none}
.vx-sortb i .i{width:13px;height:13px}
.vx-sort-spot{position:fixed;width:1px;height:1px;pointer-events:none}
.ui-sel-pop.vx-sort{width:272px;min-width:0;padding:6px}
.ui-sel-pop.vx-sort.sheet{width:auto;padding:0 0 max(12px,env(safe-area-inset-bottom))}
.vx-sort-l{display:flex;flex-direction:column}
.vx-sort-l button,.vx-sort-r{display:flex;align-items:center;gap:10px;width:100%;min-height:38px;padding:0 10px;border:0;border-radius:8px;background:none;color:var(--fg);font:inherit;font-size:13.5px;text-align:start;cursor:pointer}
.vx-sort-l button>span{flex:1}
.vx-sort-l button:hover,.vx-sort-r:hover{background:var(--hover)}
.vx-sort-l button[aria-checked=true]{font-weight:600}
.vx-sort-l .i{width:16px;height:16px;color:var(--accent)}
.vx-sort-d{display:grid;grid-template-columns:1fr 1fr;margin:6px 4px;border:1px solid var(--line);border-radius:10px;overflow:hidden}
.vx-sort-d button{min-height:36px;padding:4px 8px;border:0;background:none;color:var(--muted);font:inherit;font-size:13px;cursor:pointer}
.vx-sort-d button+button{border-inline-start:1px solid var(--line)}
.vx-sort-d button:hover{color:var(--fg)}
.vx-sort-d button[aria-checked=true]{background:var(--hover);color:var(--fg);font-weight:600}
.vx-sort-r .i{width:16px;height:16px;flex:none;color:var(--muted)}
.vx-sort-r span{min-width:0;overflow:hidden;text-overflow:ellipsis}
.vx-sort-r small{display:block;font-size:12px;color:var(--muted)}
.vx-sort p{margin:6px 10px 6px;font-size:12px;line-height:1.45;color:var(--muted)}
.vx-sort button:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.vx-sort.sheet .vx-sort-b{padding:0 12px;overflow-y:auto}
.vx-sort.sheet .vx-sort-l button,.vx-sort.sheet .vx-sort-r{min-height:48px;font-size:15px}
.vx-sort.sheet .vx-sort-d button{min-height:46px;font-size:14px}
@media (pointer:coarse){.vx-sortb{height:40px}}
@media (prefers-reduced-motion:reduce){.vx-sortb i{transition:none}}
`;
