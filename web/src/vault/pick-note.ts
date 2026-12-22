// A searchable picker of boards or notes in a dialog (a bottom sheet on phones): "Existing board…"
// to embed one in a note, "Embed in a note…" to put a board into one. Resolves with the path, or
// null when closed. Boards are few and all listed; notes are searched: a few recent ones first, and
// the server's search only once two letters are typed (debounced), so opening it costs nothing.

import { attr, esc, useStyles } from '../dom';
import { finder, noteRowHtml, type FindResult, type FoundNote } from '../find';
import { rankLocal } from '../find-rank';
import { t, tn } from '../i18n';
import { Modal } from '../modal';
import { allNotes, isBoard, noteTitle } from '../state';
import { CHIP_ICONS } from '../ui/chips';
import { boardInfos, type BoardInfo } from '../views/board-card';
import { folderColor } from './store';

const CSS = `
.pk{display:flex;flex-direction:column;gap:10px;min-width:0}
.pk *{box-sizing:border-box}
.pk-q{width:100%;height:42px;padding:0 12px;border:1px solid var(--line-strong);border-radius:12px;background:var(--surface-1);color:var(--fg);font:inherit;font-size:15px;outline:none}
.pk-q:focus{border-color:var(--accent);box-shadow:0 0 0 3px var(--accent-soft)}
.pk-l{display:flex;flex-direction:column;gap:2px;max-height:min(52dvh,420px);overflow-y:auto;overscroll-behavior:contain;min-width:0}
.pk-r{flex:none;display:flex;align-items:center;gap:10px;width:100%;min-width:0;min-height:48px;padding:6px 10px;border:1px solid transparent;border-radius:10px;
  background:none;color:var(--fg);font:inherit;text-align:start;cursor:pointer}
.pk-r:hover,.pk-r[aria-selected=true]{background:var(--hover)}
.pk-r:focus-visible{outline:none;border-color:var(--accent)}
.pk-r .ch-ic{flex:none;width:18px;height:18px;margin-top:1px;color:#7c3aed}
:root:not([data-theme=light]) .pk-r .ch-ic{color:#a78bfa}
.pk-r>i{flex:none;width:9px;height:9px;margin:6px 5px 0 4px;border-radius:50%;background:var(--fc,var(--muted))}
.pk-r .fd-n{flex:none;font-size:11.5px;color:var(--muted)}
.pk-t{flex:1;min-width:0;display:flex;flex-direction:column;gap:1px}
.pk-t b{font-weight:550;font-size:14.5px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.pk-t small{font-size:12px;color:var(--muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.pk-none{margin:12px 4px;color:var(--muted);font-size:13.5px}
.pk-h{margin:4px 10px 2px;font-size:12px;font-weight:650;color:var(--muted)}
@media (max-width:760px){.pk-q{font-size:16px;height:44px}}
`;

interface Row {
  path: string;
  name: string;
  title: string;
  /** Board progress ("3 of 5 done"). */
  info: string;
  board: boolean;
  mtime: number;
  hit?: FoundNote;
}

export function pickNote(opts: { title: string; boards: boolean; exclude?: string[] }): Promise<string | null> {
  useStyles('pk-css', CSS);
  return new Promise((resolve) => {
    let done = false;
    const finish = (p: string | null): void => {
      if (done) return;
      done = true;
      resolve(p);
    };
    const skip = new Set(opts.exclude || []);
    let rows: Row[] = [];
    let infos: BoardInfo[] = [];
    const build = (): void => {
      rows = allNotes()
        .filter((n) => !skip.has(n.path) && isBoard(n.path) === opts.boards)
        .sort((a, b) => (opts.boards ? 0 : (b.mtime || 0) - (a.mtime || 0)))
        .map((n) => {
          const b = infos.find((x) => x.path === n.path);
          const info = b ? t('{done} of {total} done', { done: b.done, total: b.cards }) : '';
          return { path: n.path, name: n.name, title: noteTitle(n.path), info, board: opts.boards, mtime: n.mtime || 0 };
        })
        .sort((a, b) => (opts.boards ? a.title.localeCompare(b.title) : 0));
    };
    build();
    // Notes: the shared search (local name hits at once, then the server's ranking).
    let found: FindResult | null = null;
    const search = finder(
      (r) => {
        found = r;
        if (box.isConnected) paint();
      },
      { limit: 50 },
    );
    const box = document.createElement('div');
    box.className = 'pk';
    box.innerHTML = `<input class="pk-q" type="search" autocomplete="off" placeholder="${attr(opts.boards ? t('Find a board…') : t('Find a note…'))}" aria-label="${attr(
      opts.boards ? t('Find a board') : t('Find a note'),
    )}"><div class="pk-l" role="listbox"></div>`;
    const q = box.querySelector<HTMLInputElement>('.pk-q')!;
    const list = box.querySelector<HTMLElement>('.pk-l')!;
    let shown: Row[] = [];
    let cur = 0;
    const paint = (): void => {
      const s = q.value.trim();
      let head = '';
      const current = found && found.q.trim() === s ? found : null;
      if (opts.boards)
        // Boards are few and all known: the same name ranking, locally.
        shown = (s ? rankLocal(rows, s, 200).map((h) => ({ ...h.note, hit: { path: h.note.path, name: h.note.name, folder: '', matched: h.matched } })) : rows).slice(0, 200);
      else if (s.length < 2) {
        // Before a search: a few recent notes, nothing fetched.
        shown = rows.slice(0, 6);
        head = shown.length ? `<p class="pk-h">${esc(t('Recent notes'))}</p>` : '';
      } else {
        shown = (current?.hits || [])
          .filter((h) => !skip.has(h.path) && !isBoard(h.path))
          .map((h) => ({ path: h.path, name: h.name, title: noteTitle(h.path), info: '', board: false, mtime: 0, hit: h }));
      }
      cur = Math.min(cur, Math.max(0, shown.length - 1));
      list.innerHTML = head + (shown.length
        ? shown
            .map(
              (r, i) =>
                `<button type="button" class="pk-r fd-row" role="option" aria-selected="${i === cur}" data-i="${i}" style="--fc:${attr(folderColor(r.path.includes('/') ? r.path.slice(0, r.path.lastIndexOf('/')) : ''))}">${noteRowHtml(
                  r.hit || { path: r.path, name: r.name, folder: '' },
                  s,
                  { lead: r.board ? CHIP_ICONS.board : '<i></i>' },
                )}${r.info ? `<span class="fd-n">${esc(r.info)}</span>` : ''}</button>`,
            )
            .join('')
        : `<p class="pk-none">${
            opts.boards
              ? rows.length
                ? t('No board matches.')
                : t('There are no boards yet.')
              : s.length < 2
                ? t('Type two or more letters to find a note.')
                : current?.final
                  ? t('No note matches.')
                  : t('Searching…')
          }</p>`);
      if (!opts.boards && s.length < 2 && shown.length) list.insertAdjacentHTML('beforeend', `<p class="pk-none">${esc(t('Type two or more letters to find a note.'))}</p>`);
    };
    q.addEventListener('input', () => {
      cur = 0;
      const s = q.value.trim();
      if (!opts.boards && s.length >= 2) search.run(s);
      else search.cancel();
      paint();
    });
    q.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        if (!shown.length) return;
        cur = (cur + (e.key === 'ArrowDown' ? 1 : -1) + shown.length) % shown.length;
        paint();
        list.querySelector<HTMLElement>(`[data-i="${cur}"]`)?.scrollIntoView({ block: 'nearest' });
      } else if (e.key === 'Enter' && shown[cur]) {
        e.preventDefault();
        Modal.close();
        finish(shown[cur].path);
      }
    });
    list.addEventListener('click', (e) => {
      const b = (e.target as HTMLElement).closest<HTMLElement>('[data-i]');
      if (!b) return;
      Modal.close();
      finish(shown[Number(b.dataset.i)].path);
    });
    Modal.open({
      title: opts.title,
      sub: opts.boards ? tn(rows.length, '{n} board', '{n} boards') : undefined,
      body: box,
      actions: [{ label: t('Cancel'), cls: 'ghost', run: () => Modal.close() }],
      onOpen: () => {
        paint();
        q.focus();
        if (opts.boards)
          void boardInfos().then((list) => {
            infos = list;
            build();
            if (box.isConnected) paint();
          });
      },
    });
    // Closing the dialog any other way answers null.
    const watch = window.setInterval(() => {
      if (!box.isConnected) {
        window.clearInterval(watch);
        search.cancel();
        finish(null);
      }
    }, 400);
  });
}
