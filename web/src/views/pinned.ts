// The Pinned page (/pinned): every pinned note, board and folder on one page, in the sidebar's
// order. Open on click, unpin from the row (with undo), move up or down (Alt+↑/↓ too).

import { attr, el, esc, useStyles } from '../dom';
import { fmtTs, relTs } from '../format';
import { t, tn } from '../i18n';
import { allNotes, isBoard, noteTitle, state } from '../state';
import { folderUrl, nodeUrl } from '../nodes-url';
import { I, folderGlyph, noteIcon } from '../vault/icons';
import { nav } from '../vault/nav';
import {
  ROOT_LABEL,
  baseName,
  dirOf,
  folderColor,
  folderIcon,
  latestIn,
  onPinsSynced,
  pinAt,
  pinnedItems,
  unpin,
  wireBus,
  type PinItem,
} from '../vault/store';
import { undoToast } from '../vault/ui';
import { VAULT_CSS } from '../vault/styles';

const host = (): HTMLElement | null => document.getElementById('view-pinned');
/** The row that had the keyboard, kept across redraws (`<kind>:<path>`). */
let focusKey: string | null = null;

const keyOf = (it: PinItem): string => it.kind + ':' + it.key;

function kindLabel(it: PinItem): string {
  if (it.kind === 'folder') return t('Folder');
  return isBoard(it.key) ? t('Board') : t('Note');
}

function rowHtml(it: PinItem, i: number, n: number, mtimes: Map<string, number>): string {
  const isNote = it.kind === 'note';
  const missing = !!it.missing;
  const label = isNote ? noteTitle(it.key) : baseName(it.key) || ROOT_LABEL;
  const where = dirOf(it.key);
  const color = isNote ? folderColor(dirOf(it.key)) : folderColor(it.key);
  const when = missing ? 0 : isNote ? mtimes.get(it.key) || 0 : latestIn(it.key);
  const href = isNote ? nodeUrl(it.key) : folderUrl(it.key);
  const up = i > 0;
  const down = i < n - 1;
  return `<li class="pn-row${missing ? ' missing' : ''}" data-key="${attr(keyOf(it))}" data-i="${i}">
    <a class="pn-open" href="${attr(href)}" ${missing ? 'aria-disabled="true"' : ''} title="${attr(missing ? t('{path} (not found)', { path: it.key }) : it.key)}">
      <span class="pn-ico" style="color:${attr(color)}">${isNote ? noteIcon(it.key) : folderGlyph(folderIcon(it.key), false)}</span>
      <span class="pn-main"><b dir="auto">${esc(label)}</b><small dir="auto">${missing ? esc(t('Not found')) : esc(where ? where.split('/').join(' / ') : ROOT_LABEL)}</small></span>
      <span class="pn-kind">${esc(kindLabel(it))}</span>
      <span class="pn-when">${when ? `<time title="${attr(fmtTs(when))}">${esc(relTs(when))}</time>` : ''}</span>
    </a>
    <span class="pn-acts">
      <button type="button" class="vx-icon-btn" data-move="-1" ${up ? '' : 'disabled'} aria-label="${attr(t('Move {name} up', { name: label }))}" title="${attr(t('Move up'))}">${I.foldUp}</button>
      <button type="button" class="vx-icon-btn" data-move="1" ${down ? '' : 'disabled'} aria-label="${attr(t('Move {name} down', { name: label }))}" title="${attr(t('Move down'))}">${I.foldDown}</button>
      <button type="button" class="vx-icon-btn pn-x" data-unpin aria-label="${attr(t('Unpin {name}', { name: label }))}" title="${attr(t('Unpin'))}">${I.pinOff}</button>
    </span>
  </li>`;
}

function paint(h: HTMLElement): void {
  const items = pinnedItems();
  const mtimes = new Map(allNotes().map((n) => [n.path, n.mtime || 0]));
  const hadFocus = h.contains(document.activeElement);
  const page = el('div', 'pn');
  const notes = items.filter((x) => x.kind === 'note').length;
  const folders = items.length - notes;
  const meta: string[] = [];
  if (notes) meta.push(tn(notes, '{n} note', '{n} notes'));
  if (folders) meta.push(tn(folders, '{n} folder', '{n} folders'));
  page.innerHTML = `<header class="pn-head">
      <span class="pn-tile" aria-hidden="true">${I.pin}</span>
      <div class="pn-title"><h1>${t('Pinned')}</h1><p>${items.length ? meta.join(' · ') : t('Nothing pinned yet')}</p></div>
    </header>`;
  if (!items.length) {
    page.insertAdjacentHTML(
      'beforeend',
      `<div class="pn-empty"><span class="pn-empty-ico">${I.pin}</span><b>${t('Nothing pinned yet')}</b>
      <p>${t('Pin a note, board or folder to keep it one click away: use Pin in its menu, press P on a row in Notes, or drag it onto Pinned in the sidebar.')}</p>
      <button type="button" class="btn" data-notes>${I.vault}<span>${t('Browse notes')}</span></button></div>`,
    );
  } else {
    page.insertAdjacentHTML(
      'beforeend',
      `<p class="pn-hint">${t('The same list as Pinned in the sidebar. Alt+↑ and Alt+↓ change the order.')}</p>
      <ul class="pn-list" aria-label="${attr(t('Pinned'))}">${items.map((it, i) => rowHtml(it, i, items.length, mtimes)).join('')}</ul>`,
    );
  }
  h.replaceChildren(page);
  page.querySelector<HTMLElement>('[data-notes]')?.addEventListener('click', () => nav.allNotes());
  const list = page.querySelector<HTMLElement>('.pn-list');
  if (!list) return;

  const itemAt = (row: HTMLElement): { it: PinItem; i: number } | null => {
    const i = Number(row.dataset.i);
    const it = items[i];
    return it && keyOf(it) === row.dataset.key ? { it, i } : null;
  };
  const move = (it: PinItem, i: number, by: number): void => {
    const to = i + by;
    if (to < 0 || to >= items.length) return;
    focusKey = keyOf(it);
    pinAt(it, to);
  };
  list.onclick = (e) => {
    const target = e.target as HTMLElement;
    const row = target.closest<HTMLElement>('.pn-row');
    const hit = row && itemAt(row);
    if (!row || !hit) return;
    const { it, i } = hit;
    const mv = target.closest<HTMLElement>('[data-move]');
    if (mv) {
      move(it, i, Number(mv.dataset.move));
      return;
    }
    if (target.closest('[data-unpin]')) {
      const name = it.kind === 'note' ? noteTitle(it.key) : baseName(it.key) || ROOT_LABEL;
      unpin(it);
      undoToast(t('Unpinned “{name}”', { name }), () => pinAt(it, i), 'info', 4000);
      return;
    }
    const a = target.closest<HTMLAnchorElement>('.pn-open');
    if (!a) return;
    // Ctrl/Cmd/Shift/middle click opens the address in a new tab, as any link.
    if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    if (it.missing) return;
    focusKey = keyOf(it);
    if (it.kind === 'note') nav.openNote(it.key);
    else nav.selectFolder(it.key);
  };
  list.onkeydown = (e) => {
    const row = (e.target as HTMLElement).closest<HTMLElement>('.pn-row');
    const hit = row && itemAt(row);
    if (!row || !hit) return;
    const rows = Array.from(list.querySelectorAll<HTMLElement>('.pn-open'));
    const at = rows.indexOf(row.querySelector<HTMLElement>('.pn-open')!);
    if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
      e.preventDefault();
      move(hit.it, hit.i, e.key === 'ArrowUp' ? -1 : 1);
    } else if (!e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown') && (e.target as HTMLElement).classList.contains('pn-open')) {
      e.preventDefault();
      rows[Math.max(0, Math.min(rows.length - 1, at + (e.key === 'ArrowUp' ? -1 : 1)))]?.focus();
    } else if (e.key === 'Delete' && (e.target as HTMLElement).classList.contains('pn-open')) {
      e.preventDefault();
      row.querySelector<HTMLElement>('[data-unpin]')?.click();
    }
  };
  list.addEventListener('focusin', (e) => {
    const row = (e.target as HTMLElement).closest<HTMLElement>('.pn-row');
    if (row) focusKey = row.dataset.key || null;
  });
  if (hadFocus && focusKey) {
    const row = list.querySelector<HTMLElement>(`.pn-row[data-key="${CSS.escape(focusKey)}"] .pn-open`);
    row?.focus({ preventScroll: true });
  }
}

/** Router entry. */
export function renderPinnedPage(): void {
  useStyles('vx-styles', VAULT_CSS);
  useStyles('pn-css', PN_CSS);
  wireBus();
  const h = host();
  if (h) paint(h);
}

// Pins change from the sidebar, from agents and from other tabs: redraw while on screen.
onPinsSynced(() => {
  const h = host();
  if (h && state.page === 'pinned') paint(h);
});

const PN_CSS = `
.pn{max-width:880px;margin:0 auto;padding:8px 8px 64px}
.pn-head{display:flex;align-items:center;gap:16px}
.pn-tile{display:grid;place-items:center;flex:none;width:48px;height:48px;border-radius:13px;color:var(--muted);
  background:color-mix(in srgb,var(--fg) 5%,transparent);box-shadow:inset 0 0 0 1px var(--line)}
.pn-tile .vx-i{width:22px;height:22px;stroke-width:1.7}
.pn-title{flex:1;min-width:0}
.pn-title h1{margin:0;font-size:26px;font-weight:650;letter-spacing:-.02em;line-height:1.25}
.pn-title p{margin:3px 0 0;font-size:14px;color:var(--muted);font-variant-numeric:tabular-nums}
.pn-hint{margin:20px 0 14px;font-size:13.5px;line-height:1.55;color:var(--text-2,var(--muted))}
.pn-list{list-style:none;margin:0;padding:0;border:1px solid var(--line);border-radius:14px;background:var(--surface-1);overflow:hidden}
.pn-row{display:flex;align-items:center;gap:4px;padding-right:8px}
.pn-row+.pn-row{border-top:1px solid var(--line)}
.pn-open{flex:1;min-width:0;display:flex;align-items:center;gap:14px;min-height:60px;padding:8px 8px 8px 18px;color:var(--fg);text-decoration:none;border-radius:12px}
.pn-row:hover{background:var(--hover)}
.pn-open:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.pn-ico{flex:none;display:grid;place-items:center;width:22px}
.pn-ico .vx-i{width:19px;height:19px;stroke-width:1.7}
.pn-main{flex:1;min-width:0;display:flex;flex-direction:column;gap:3px}
.pn-main b{font-size:14.5px;font-weight:600;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.pn-main small{font-size:12.5px;color:var(--muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.pn-kind{flex:none;font-size:11.5px;color:var(--muted);padding:0 7px;border:1px solid var(--line);border-radius:6px;line-height:18px}
.pn-when{flex:none;width:92px;text-align:end;font-size:12.5px;color:var(--muted);font-variant-numeric:tabular-nums}
.pn-acts{flex:none;display:flex;gap:2px}
.pn-acts .vx-icon-btn{width:34px;height:34px}
.pn-acts .vx-icon-btn:disabled{opacity:.3;cursor:default}
.pn-acts .vx-i{width:16px;height:16px}
.pn-x:hover{color:var(--danger)}
.pn-row.missing .pn-open{cursor:default}
.pn-row.missing .pn-main b{color:var(--muted);text-decoration:line-through;text-decoration-color:var(--line-strong)}
.pn-row.missing .pn-main small{color:var(--warn)}
.pn-empty{display:flex;flex-direction:column;align-items:center;gap:8px;margin-top:28px;padding:56px 24px;text-align:center;border:1px dashed var(--line-strong);border-radius:14px;color:var(--muted)}
.pn-empty-ico{display:grid;place-items:center;width:44px;height:44px;border-radius:12px;background:color-mix(in srgb,var(--fg) 5%,transparent);margin-bottom:6px}
.pn-empty-ico .vx-i{width:20px;height:20px;stroke-width:1.7}
.pn-empty b{font-size:15px;font-weight:600;color:var(--fg)}
.pn-empty p{margin:0 0 12px;max-width:52ch;font-size:14px;line-height:1.55}
@media (hover:hover){.pn-acts [data-move]{opacity:0;transition:opacity .15s}.pn-row:hover .pn-acts [data-move],.pn-row:focus-within .pn-acts [data-move]{opacity:1}}
@media (max-width:760px){
  .pn{padding:4px 2px 48px}
  .pn-title h1{font-size:22px}
  .pn-open{gap:12px;min-height:64px;padding-left:14px}
  .pn-when{display:none}
  .pn-acts .vx-icon-btn{width:38px;height:38px}
}
/* Narrow phones drop the order buttons, and with them the hint about the order keys. */
@media (max-width:440px){.pn-acts [data-move]{display:none}.pn-kind{display:none}.pn-hint{display:none}.pn-list{margin-top:20px}}
`;
