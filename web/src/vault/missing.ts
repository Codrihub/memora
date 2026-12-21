// "Not found" for a note or folder address (deleted, renamed, a typo), inside the Notes page:
// what was asked for, the closest notes and folders from the shared search, a way into the global
// search, and (when Mnemo is set up) a ready question for Mnemo. The asked path is only ever text.

import { attr, esc, useStyles } from '../dom';
import { fmtTs, relTs } from '../format';
import { hooks } from '../hooks';
import { t } from '../i18n';
import { findNotes, localFind, type FoundNote } from '../find';
import { folderUrl, nodeUrl } from '../nodes-url';
import { isBoard, noteTitle } from '../state';
import { loadState, mnemoState } from '../assistant/api';
import { openPalette } from '../search';
import { similar } from '../ui/match';
import { I, folderGlyph, noteIcon } from './icons';
import { nav } from './nav';
import { ROOT_LABEL, baseName, dirOf, folderAt, folderColor, folderIcon, latestIn, pickerFolders } from './store';

export interface Missing {
  what: 'note' | 'folder';
  /** The path that was asked for (vault-relative, or what a malformed address looked like). */
  path: string;
}

/** At most this many suggestions. */
const MAX = 5;

type Suggestion = { kind: 'folder'; path: string } | { kind: 'note'; path: string };

/** The name a person would search for: the last segment without `.md`. */
export function missingName(path: string): string {
  return baseName(path).replace(/\.md$/i, '').trim();
}

/** The deepest folder above `path` that still exists ('' when none does). */
function nearestFolder(path: string): string {
  let p = dirOf(path);
  while (p && !folderAt(p)) p = dirOf(p);
  return p;
}

/** Folders in the real tree whose name is close to `name`, best first. */
function foldersLike(name: string, limit: number): string[] {
  const q = name.toLowerCase();
  if (!q) return [];
  const scored: { p: string; s: number }[] = [];
  for (const p of pickerFolders()) {
    const b = baseName(p).toLowerCase();
    let s = 0;
    if (b === q) s = 100;
    else if (b.startsWith(q) || q.startsWith(b)) s = 70;
    else if (b.includes(q) || (q.length > 3 && q.includes(b) && b.length > 2)) s = 55;
    else {
      const near = similar(baseName(p), q);
      if (near) s = 30 + near.s / 10;
    }
    if (s) scored.push({ p, s: s - p.split('/').length * 0.1 });
  }
  return scored
    .sort((a, b) => b.s - a.s)
    .slice(0, limit)
    .map((x) => x.p);
}

async function suggestions(miss: Missing): Promise<Suggestion[]> {
  const name = missingName(miss.path);
  const out: Suggestion[] = [];
  const seen = new Set<string>();
  const add = (s: Suggestion): void => {
    const k = s.kind + ':' + s.path;
    if (seen.has(k) || out.length >= MAX) return;
    if (s.kind === 'folder' && (!s.path || !folderAt(s.path))) return;
    seen.add(k);
    out.push(s);
  };
  let hits: FoundNote[] = [];
  if (name) {
    try {
      hits = (await findNotes(name, { limit: MAX })).hits;
    } catch {
      hits = localFind(name, { limit: MAX }).hits;
    }
  }
  const near = nearestFolder(miss.path);
  if (miss.what === 'folder') {
    for (const f of foldersLike(name, 3)) add({ kind: 'folder', path: f });
    // Notes found by their folder's name point at the folder too.
    for (const h of hits) if (h.matched === 'path') add({ kind: 'folder', path: dirOf(h.path) });
    if (near) add({ kind: 'folder', path: near });
    for (const h of hits) add({ kind: 'note', path: h.path });
  } else {
    for (const h of hits.slice(0, 3)) add({ kind: 'note', path: h.path });
    if (near) add({ kind: 'folder', path: near });
    for (const f of foldersLike(name, 1)) add({ kind: 'folder', path: f });
    for (const h of hits) add({ kind: 'note', path: h.path });
  }
  return out;
}

function rowHtml(s: Suggestion): string {
  if (s.kind === 'folder') {
    const f = folderAt(s.path);
    const when = f ? latestIn(s.path) : 0;
    return `<li><a class="vx-miss-row" href="${attr(folderUrl(s.path))}" data-folder="${attr(s.path)}">
      <span class="vx-miss-ico" style="color:${attr(folderColor(s.path))}">${folderGlyph(folderIcon(s.path), false)}</span>
      <span class="vx-miss-main"><b dir="auto">${esc(baseName(s.path))}</b><small dir="auto">${esc(dirOf(s.path) || ROOT_LABEL)}</small></span>
      <span class="vx-miss-kind">${t('Folder')}</span>${when ? `<time title="${attr(fmtTs(when))}">${esc(relTs(when))}</time>` : ''}</a></li>`;
  }
  const n = findMtime(s.path);
  return `<li><a class="vx-miss-row" href="${attr(nodeUrl(s.path))}" data-note="${attr(s.path)}">
    <span class="vx-miss-ico">${noteIcon(s.path)}</span>
    <span class="vx-miss-main"><b dir="auto">${esc(noteTitle(s.path))}</b><small dir="auto">${esc(dirOf(s.path) || ROOT_LABEL)}</small></span>
    <span class="vx-miss-kind">${isBoard(s.path) ? t('Board') : t('Note')}</span>${n ? `<time title="${attr(fmtTs(n))}">${esc(relTs(n))}</time>` : ''}</a></li>`;
}

function findMtime(path: string): number {
  const f = folderAt(dirOf(path));
  return f?.notes.find((n) => n.path === path)?.mtime || 0;
}

/** The question Mnemo gets, ready to send. */
export function mnemoQuestion(miss: Missing): string {
  const name = missingName(miss.path) || miss.path;
  return miss.what === 'note'
    ? t('Where is the note “{name}”? It was at {path}.', { name, path: miss.path })
    : t('Where is the folder “{name}”? It was at {path}.', { name, path: miss.path });
}

/** Mnemo has a provider and a model ready. */
function mnemoReady(): boolean {
  return !!mnemoState()?.ready;
}

/** Draw "not found" for `miss` into the Notes page's main pane. */
export function renderMissing(host: HTMLElement, miss: Missing): void {
  useStyles('vx-missing-css', CSS);
  const note = miss.what === 'note';
  const name = missingName(miss.path) || miss.path;
  host.innerHTML = `<div class="vx-bscroll"><div class="vx-miss" role="region" aria-labelledby="vxMissH">
    <span class="vx-miss-badge">${note ? I.note : I.folder}</span>
    <h1 id="vxMissH" tabindex="-1">${note ? t('Note not found') : t('Folder not found')}</h1>
    <p class="vx-miss-t">${
      note
        ? t('It may have been renamed, moved or deleted. Deleted notes wait in the Trash.')
        : t('It may have been renamed, moved or deleted, or the address has a typo.')
    }</p>
    <div class="vx-miss-path"><span>${note ? t('Note') : t('Folder')}</span><code dir="auto" title="${attr(miss.path)}">${esc(miss.path)}</code></div>
    <div class="vx-miss-acts">
      <button type="button" class="btn primary" data-search>${I.search}<span>${t('Search for “{name}”', { name: esc(name) })}</span></button>
      <button type="button" class="btn" data-mnemo hidden>${I.mnemo}<span>${t('Ask Mnemo')}</span></button>
      <button type="button" class="btn ghost" data-notes>${I.vault}<span>${t('All notes')}</span></button>
      ${note ? `<button type="button" class="btn ghost" data-trash>${I.trash}<span>${t('Open Trash')}</span></button>` : ''}
    </div>
    <section class="vx-miss-sug" aria-labelledby="vxMissS" aria-busy="true">
      <h2 id="vxMissS" class="vx-label">${t('Maybe you meant')}</h2>
      <ul class="vx-miss-list"><li class="vx-miss-wait">${t('Looking for close matches…')}</li></ul>
    </section>
  </div></div>`;
  host.querySelector<HTMLElement>('[data-search]')!.onclick = () => openPalette(name);
  host.querySelector<HTMLElement>('[data-notes]')!.onclick = () => nav.allNotes();
  host.querySelector<HTMLElement>('[data-trash]')?.addEventListener('click', () => nav.openTrash());
  const ask = host.querySelector<HTMLButtonElement>('[data-mnemo]')!;
  ask.onclick = () => hooks.askMnemo('', mnemoQuestion(miss));
  const paintAsk = (): void => {
    ask.hidden = !mnemoReady();
  };
  paintAsk();
  if (!mnemoState()) void loadState().then(paintAsk, () => undefined);

  const list = host.querySelector<HTMLElement>('.vx-miss-list')!;
  const sec = host.querySelector<HTMLElement>('.vx-miss-sug')!;
  void suggestions(miss).then(
    (items) => {
      if (!list.isConnected) return;
      sec.setAttribute('aria-busy', 'false');
      if (!items.length) {
        list.innerHTML = `<li class="vx-miss-wait">${t('Nothing close by that name. Try the search.')}</li>`;
        return;
      }
      list.innerHTML = items.map(rowHtml).join('');
      list.querySelectorAll<HTMLAnchorElement>('.vx-miss-row').forEach((a) => {
        a.onclick = (e) => {
          // A plain click stays in the app; Ctrl/Cmd/Shift/middle click opens the link as usual.
          if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
          e.preventDefault();
          if (a.dataset.note) nav.openNote(a.dataset.note);
          else nav.selectFolder(a.dataset.folder || '');
        };
      });
    },
    () => {
      if (list.isConnected) list.innerHTML = `<li class="vx-miss-wait">${t('Nothing close by that name. Try the search.')}</li>`;
    },
  );
}

const CSS = `
.vx-miss{box-sizing:border-box;width:min(640px,100%);margin:0 auto;padding:8vh 24px 56px;display:flex;flex-direction:column;align-items:flex-start;gap:0}
.vx-miss-badge{display:grid;place-items:center;width:44px;height:44px;border-radius:12px;border:1px solid var(--line);background:var(--surface-1);color:var(--muted);margin-bottom:18px}
.vx-miss-badge .vx-i{width:20px;height:20px;stroke-width:1.7}
.vx-miss h1{margin:0 0 8px;font-size:24px;font-weight:650;letter-spacing:-.015em;color:var(--fg);outline:none}
.vx-miss-t{margin:0;max-width:52ch;font-size:14.5px;line-height:1.6;color:var(--muted)}
.vx-miss-path{display:flex;align-items:center;gap:10px;width:100%;box-sizing:border-box;margin-top:18px;padding:10px 12px;border-radius:10px;border:1px solid var(--line);background:var(--surface-1);min-width:0}
.vx-miss-path span{flex:none;font-size:12px;color:var(--text-3,var(--muted))}
.vx-miss-path code{min-width:0;font:13px var(--mono,monospace);color:var(--fg);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.vx-miss-acts{display:flex;flex-wrap:wrap;gap:8px;margin-top:20px}
.vx-miss-acts .btn{height:38px}
.vx-miss-acts .btn span{overflow:hidden;text-overflow:ellipsis;max-width:32ch}
.vx-miss-sug{width:100%;margin-top:36px}
.vx-miss-sug h2{margin-bottom:10px;font-size:13px;color:var(--muted);font-weight:600}
.vx-miss-list{list-style:none;margin:0;padding:0;border:1px solid var(--line);border-radius:12px;background:var(--surface-1);overflow:hidden}
.vx-miss-list li+li{border-top:1px solid var(--line)}
.vx-miss-wait{padding:14px 16px;font-size:13.5px;color:var(--muted)}
.vx-miss-row{display:flex;align-items:center;gap:12px;min-height:52px;padding:8px 16px;color:var(--fg);text-decoration:none;transition:background .15s}
.vx-miss-row:hover{background:var(--hover)}
.vx-miss-row:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.vx-miss-ico{flex:none;display:grid;place-items:center;width:20px;color:var(--muted)}
.vx-miss-ico .vx-i{width:17px;height:17px;stroke-width:1.7}
.vx-miss-main{flex:1;min-width:0;display:flex;flex-direction:column;gap:2px}
.vx-miss-main b{font-size:14px;font-weight:550;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.vx-miss-main small{font-size:12px;color:var(--muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.vx-miss-kind{flex:none;font-size:11.5px;color:var(--muted);padding:0 7px;border:1px solid var(--line);border-radius:6px;line-height:18px}
.vx-miss-row time{flex:none;font-size:12px;color:var(--muted);min-width:64px;text-align:end}
@media (max-width:760px){
  .vx-miss{padding:5vh 16px 40px}
  .vx-miss h1{font-size:21px}
  .vx-miss-acts{width:100%}
  .vx-miss-acts .btn{flex:1 1 140px;min-height:44px}
  .vx-miss-row time{display:none}
}
@media (max-width:360px){.vx-miss-kind{display:none}}
`;
