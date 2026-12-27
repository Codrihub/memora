// Ticking notes and folders in the Notes page, and what can be done with them together: the bar
// over the list, the same in Structure, Folders and Notes.

import { copyText } from '../control/ui';
import { attr, el, esc, useStyles } from '../dom';
import { hooks } from '../hooks';
import { t, tn } from '../i18n';
import { Modal } from '../modal';
import { callTool } from '../tool-call';
import { I } from './icons';
import { deleteNotesToTrash } from './menus';
import { pickFolderDialog } from './folder-picker';
import { deleteFolder, moveMany, reload, setFolderMeta, thingsText, trashNotes } from './ops';
import { clearPicks, dirOf, folderAt, folderColor, folderIcon, isInside, isPinned, notesUnder, pickedFolders, pickerFolders, picking, pinAt, selection, unpin } from './store';
import { folderLookDialog, openMenu, promptName, undoToast, type MenuItem } from './ui';

export type PickKind = 'note' | 'folder';

const isOn = (): boolean => picking.on || selection.size > 1 || pickedFolders.size > 0;
export const isPicking = isOn;

/** Inside a ticked folder: it goes along, so it needs no tick of its own. */
const goesAlong = (path: string): boolean => Array.from(pickedFolders).some((f) => f !== path && isInside(path, f));

function set(kind: PickKind, path: string, on: boolean): void {
  picking.on = true;
  const box = kind === 'note' ? selection : pickedFolders;
  if (!on) {
    box.delete(path);
    return;
  }
  if (goesAlong(path)) return;
  box.add(path);
  if (kind !== 'folder') return;
  for (const p of [...selection]) if (isInside(p, path)) selection.delete(p);
  for (const f of [...pickedFolders]) if (f !== path && isInside(f, path)) pickedFolders.delete(f);
}

/** Start ticking, with `path` ticked when one is given. */
export function startPicks(kind?: PickKind, path?: string): void {
  picking.on = true;
  if (kind && path) set(kind, path, true);
}

const notes = (): string[] => Array.from(selection).filter((p) => !goesAlong(p));
const folders = (): string[] => Array.from(pickedFolders);
const what = (): string => thingsText(notes().length, folders().length);

// ---- what can be done ----

function move(done: () => void): void {
  const [ns, fs] = [notes(), folders()];
  const from = new Set([...ns, ...fs].map(dirOf));
  const here = from.size === 1 ? [...from][0] : null;
  pickFolderDialog({
    title: t('Move {what} to', { what: what() }),
    folders: pickerFolders(),
    current: here,
    exclude: fs,
    disabled: (f) => (f === here ? t('They are already here') : false),
    run: (f) => void moveMany(ns, fs, f).then(done),
  });
}

function trash(done: () => void): void {
  const [ns, fs] = [notes(), folders()];
  if (!fs.length) return void deleteNotesToTrash(ns, done);
  const inside = fs.reduce((n, f) => n + notesUnder(f).length, 0);
  Modal.confirm(
    t('Move {what} to the Trash?', { what: what() }),
    `${inside ? tn(inside, 'The {n} note in the folders goes to the Trash too, and can be restored from there.', 'The {n} notes in the folders go to the Trash too, and can be restored from there.') : t('There are no notes in the folders.')} ${t('Other files in the folders, such as pictures, are deleted for good.')}`,
    t('Move to Trash'),
    async () => {
      Modal.close();
      const text = what();
      let ok = !ns.length || (await trashNotes(ns)).length === ns.length;
      for (const f of fs) ok = (await deleteFolder(f, { mode: 'trash' })) != null && ok;
      if (ok) undoToast(t('Moved {what} to the Trash', { what: text }), null);
      done();
    },
  );
}

const items = (): { kind: PickKind; key: string }[] => [...folders().map((key) => ({ kind: 'folder' as const, key })), ...notes().map((key) => ({ kind: 'note' as const, key }))];
const allPinned = (): boolean => items().every((x) => isPinned(x.kind, x.key));

function pin(done: () => void): void {
  const [all, off] = [items(), allPinned()];
  for (const x of all) {
    if (off) unpin(x);
    else if (!isPinned(x.kind, x.key)) pinAt(x);
  }
  undoToast(off ? t('Unpinned') : t('Pinned {what}', { what: what() }), null, 'ok', 3500);
  done();
}

function tag(done: () => void): void {
  const ns = notes();
  promptName(t('Add a tag'), t('Tags, with commas between them'), '', async (v) => {
    const tags = v
      .split(',')
      .map((x) => x.trim().replace(/^#+/, ''))
      .filter(Boolean)
      .join(',');
    if (!tags) return;
    let failed = '';
    for (const path of ns) await callTool('add_tags', { path, tags }).catch((e: Error) => (failed ||= e.message));
    await reload();
    if (failed) undoToast(failed, null, 'err');
    else undoToast(t('Tagged {what}', { what: thingsText(ns.length, 0) }), null);
    done();
  });
}

function more(done: () => void): MenuItem[] {
  const [ns, fs] = [notes(), folders()];
  const paths = [...fs, ...ns];
  return [
    { label: t('Copy paths'), icon: I.copy, run: () => void copyText(paths.join('\n'), t('Copied')) },
    { label: t('Ask Mnemo about these'), icon: I.mnemo, run: () => hooks.askMnemo('', paths.map((p) => `[[${p.replace(/\.md$/i, '')}]]`).join(' ') + ' ') },
    ...(fs.length && !ns.length
      ? [
          {
            label: t('Color and icon…'),
            icon: I.palette,
            run: () =>
              folderLookDialog(fs[0], folderColor(fs[0]), folderIcon(fs[0]), async (patch) => {
                for (const f of fs) await setFolderMeta(f, patch);
                done();
              }),
          },
        ]
      : []),
  ];
}

// ---- the list ----

const ACTS: { id: string; icon: string; label: () => string; run: (done: () => void) => void; hide?: () => boolean; cls?: string }[] = [
  { id: 'move', icon: I.move, label: () => t('Move to…'), run: move },
  { id: 'tag', icon: I.tag, label: () => t('Add a tag'), run: tag, hide: () => folders().length > 0 },
  { id: 'pin', icon: I.pin, label: () => (allPinned() ? t('Unpin') : t('Pin')), run: pin },
  { id: 'trash', icon: I.trash, label: () => t('Move to Trash'), run: trash, cls: ' danger' },
];

/** Everything on `page` that can be ticked and is on screen, in order. */
const rowsOf = (page: HTMLElement): HTMLElement[] => Array.from(page.querySelectorAll<HTMLElement>('[data-pk]')).filter((r) => r.offsetParent && !r.parentElement?.closest('li[aria-expanded=false]'));
const keyOf = (r: HTMLElement): [PickKind, string] => [r.dataset.pk as PickKind, r.dataset.path || r.dataset.folder || r.dataset.note || ''];

let last = '';

/** Let the rows of `page` be ticked. `redraw` shows or hides the boxes and the bar. */
export function wirePicks(page: HTMLElement, bar: HTMLElement | null, redraw: () => void): void {
  useStyles('vx-picks-css', CSS);
  page.classList.toggle('picking', isOn());
  const done = (): void => {
    clearPicks();
    redraw();
  };
  const paint = (): void => {
    const rows = rowsOf(page);
    let ticked = 0;
    for (const r of rows) {
      const [kind, path] = keyOf(r);
      const along = goesAlong(path);
      const on = along || (kind === 'note' ? selection : pickedFolders).has(path);
      if (on) ticked++;
      r.classList.toggle('picked', on);
      r.classList.toggle('along', along);
      r.setAttribute('aria-selected', String(on));
    }
    if (!bar) return;
    const n = notes().length + folders().length;
    bar.querySelector('[data-n]')!.textContent = n ? t('{n} selected', { n }) : t('Pick notes and folders');
    bar.querySelector('[data-n]')!.setAttribute('title', what());
    bar.querySelector('[data-all]')!.setAttribute('aria-checked', !ticked ? 'false' : ticked === rows.length ? 'true' : 'mixed');
    for (const a of ACTS) {
      const b = bar.querySelector<HTMLButtonElement>(`[data-act="${a.id}"]`)!;
      b.disabled = !n;
      b.hidden = !!a.hide?.();
      b.querySelector('span')!.textContent = a.label();
    }
    bar.querySelector<HTMLButtonElement>('[data-more]')!.disabled = !n;
  };
  const tick = (r: HTMLElement): void => {
    const [kind, path] = keyOf(r);
    if (goesAlong(path)) return;
    set(kind, path, !(kind === 'note' ? selection : pickedFolders).has(path));
    last = r.dataset.pk + path;
  };
  const upTo = (r: HTMLElement): void => {
    const rows = rowsOf(page);
    const a = rows.findIndex((x) => x.dataset.pk + keyOf(x)[1] === last);
    const b = rows.indexOf(r);
    if (a < 0) return tick(r);
    for (const x of rows.slice(Math.min(a, b), Math.max(a, b) + 1)) set(...keyOf(x), true);
  };
  const all = (on: boolean): void => {
    if (on) for (const r of rowsOf(page)) set(...keyOf(r), true);
    else {
      selection.clear();
      pickedFolders.clear();
      picking.on = true;
    }
    paint();
  };

  page.addEventListener(
    'click',
    (e) => {
      const at = e.target as HTMLElement;
      const row = at.closest<HTMLElement>('[data-pk]');
      const mod = e.metaKey || e.ctrlKey;
      if (!row || (!isOn() && !mod) || at.closest('input,[data-more],.vx-st-tw:not(.none)')) return;
      e.preventDefault();
      e.stopPropagation();
      const fresh = !isOn();
      if (e.shiftKey && !fresh) upTo(row);
      else tick(row);
      if (fresh) redraw();
      else paint();
    },
    true,
  );
  page.addEventListener(
    'contextmenu',
    (e) => {
      const row = (e.target as HTMLElement).closest<HTMLElement>('[data-pk]');
      if (!row || !isOn()) return;
      e.preventDefault();
      e.stopPropagation();
      if (!row.classList.contains('picked')) tick(row);
      paint();
      openMenu(
        [
          ...ACTS.filter((a) => !a.hide?.() && a.id !== 'trash').map((a) => ({ label: a.label(), icon: a.icon, run: () => a.run(done) })),
          ...more(done),
          { sep: true, label: '' },
          { label: t('Move to Trash'), icon: I.trash, danger: true, run: () => trash(done) },
        ],
        { x: e.clientX, y: e.clientY },
        what(),
      );
    },
    true,
  );
  page.addEventListener(
    'keydown',
    (e) => {
      const at = e.target as HTMLElement;
      const row = at.closest<HTMLElement>('[data-pk]');
      if (at.closest('input,textarea') || e.altKey) return;
      const mod = e.metaKey || e.ctrlKey;
      const use = (run: () => void): void => {
        e.preventDefault();
        e.stopPropagation();
        run();
      };
      if (mod && e.key.toLowerCase() === 'a' && row)
        return use(() => {
          const fresh = !isOn();
          all(true);
          if (fresh) redraw();
        });
      if (mod) return;
      // Space ticks a note; on a folder it opens it, until something is being ticked.
      if (e.key === ' ' && row && (isOn() || row.dataset.pk === 'note'))
        return use(() => {
          const fresh = !isOn();
          tick(row);
          if (fresh) redraw();
          else paint();
        });
      if (!isOn()) return;
      if (e.key === 'Escape') use(done);
      else if (e.key === 'Enter' && row)
        use(() => {
          tick(row);
          paint();
        });
      else if (e.key === 'Delete' && what()) use(() => trash(done));
      else if (e.key.toLowerCase() === 'm' && what()) use(() => move(done));
    },
    true,
  );
  // Folders that unfold bring new rows.
  if (bar) new MutationObserver((list) => page.isConnected && list.some((m) => !bar.contains(m.target)) && paint()).observe(page, { childList: true, subtree: true, attributes: true, attributeFilter: ['aria-expanded'] });

  bar?.querySelectorAll<HTMLButtonElement>('[data-act]').forEach((b) => (b.onclick = () => ACTS.find((a) => a.id === b.dataset.act)!.run(done)));
  const every = bar?.querySelector<HTMLElement>('[data-all]');
  if (every) every.onclick = () => all(every.getAttribute('aria-checked') !== 'true');
  const dots = bar?.querySelector<HTMLElement>('[data-more]');
  if (dots) dots.onclick = () => openMenu(more(done), dots, what());
  const x = bar?.querySelector<HTMLElement>('[data-x]');
  if (x) x.onclick = done;
  if (isOn()) paint();
}

/** The bar over the list while something is being ticked; null otherwise. */
export function picksBar(): HTMLElement | null {
  if (!isOn()) return null;
  // Moved or deleted meanwhile, here or by an agent: no longer there to act on.
  const there = new Set(notesUnder('').map((n) => n.path));
  for (const p of [...selection]) if (!there.has(p)) selection.delete(p);
  for (const f of [...pickedFolders]) if (!folderAt(f)) pickedFolders.delete(f);
  const bar = el('div', 'vx-picks');
  bar.setAttribute('role', 'toolbar');
  bar.setAttribute('aria-label', t('Pick notes and folders'));
  bar.innerHTML = `<button type="button" class="vx-pk-all" role="checkbox" data-all aria-checked="false" title="${attr(t('Select all'))}" aria-label="${attr(t('Select all'))}">${TICK}</button><b data-n aria-live="polite"></b><span class="vx-pk-acts">${ACTS.map(
    (a) => `<button type="button" class="vx-pk-b${a.cls || ''}" data-act="${a.id}">${a.icon}<span>${esc(a.label())}</span></button>`,
  ).join('')}<button type="button" class="vx-pk-b" data-more aria-haspopup="menu" title="${attr(t('More'))}" aria-label="${attr(t('More'))}">${I.more}</button></span><button type="button" class="vx-pk-b x" data-x title="${attr(t('Done'))}" aria-label="${attr(t('Stop selecting'))}">${I.close}</button>`;
  return bar;
}

/** The box a row shows while rows are being ticked. */
export const TICK = `<span class="vx-ck" aria-hidden="true">${I.check}</span>`;

const CSS = `
.vx-ck{display:none;flex:none;place-items:center;width:19px;height:19px;border:1.5px solid var(--line-strong);border-radius:6px;color:transparent;transition:background .12s,border-color .12s}
.vx-ck .vx-i{width:13px;height:13px;stroke-width:2.8}
.picking .vx-ck,.vx-picks .vx-ck{display:grid}
:is(.picked .vx-ck,[aria-checked=true] .vx-ck){background:var(--accent);border-color:var(--accent);color:var(--accent-fg,#fff)}
li.picked>.vx-st-kids .vx-st-item:not(.picked) .vx-ck{background:none;border-color:var(--line-strong);color:transparent}
.along>.vx-st-row .vx-ck,.along .vx-ck{opacity:.45}
[aria-checked=mixed] .vx-ck{border-color:var(--accent);background:linear-gradient(var(--accent),var(--accent)) center/9px 2px no-repeat}
.vx-st-item.picked>.vx-st-row,.vx-note.picked,.vx-tile.picked{background:var(--accent-soft)}
.vx-tile.picked{border-color:var(--accent-line,var(--accent))}
/* In the table the box takes the place of the icon. */
.vx-note:not(.card)>.vx-ck{position:absolute;inset-inline-start:27px;top:50%;margin-top:-10px}
.picking .vx-note:not(.card)>.vx-note-lead{visibility:hidden}
/* While ticking, a row does one thing. */
.picking :is(.vx-st-go,.vx-st-dots,.vx-row-more,.vx-go){display:none}
.picking .vx-note,.picking .vx-st-row{user-select:none;-webkit-user-select:none}
.vx-picks{position:sticky;top:8px;z-index:6;display:flex;align-items:center;gap:12px;min-height:52px;margin-top:16px;padding:6px 8px 6px 18px;border:1px solid var(--line-strong);border-radius:14px;background:var(--surface-1);box-shadow:0 10px 24px -18px rgba(15,23,42,.5)}
.vx-picks b{flex:1 1 auto;min-width:0;font-size:14px;font-weight:600;color:var(--fg);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.vx-pk-all{display:grid;place-items:center;width:32px;height:36px;margin-inline-start:-7px;padding:0;border:0;border-radius:8px;background:none;cursor:pointer}
.vx-pk-acts{display:flex;gap:2px}
.vx-pk-b{display:inline-flex;align-items:center;justify-content:center;gap:8px;height:38px;padding:0 12px;border:0;border-radius:9px;background:none;color:var(--fg);font:inherit;font-size:13.5px;font-weight:500;white-space:nowrap;cursor:pointer}
.vx-pk-b[hidden]{display:none}
.vx-pk-b .vx-i{width:17px;height:17px;color:var(--muted)}
.vx-pk-b:not(:disabled):hover{background:var(--hover)}
.vx-pk-b:disabled{opacity:.4;cursor:default}
.vx-pk-b.danger,.vx-pk-b.danger .vx-i{color:var(--danger)}
.vx-pk-b:is([data-more],.x){width:38px;padding:0}
.vx-pk-b.x{border-inline-start:0}
:is(.vx-pk-b,.vx-pk-all):focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.vx-lay{container-type:inline-size}
@container (max-width:760px){
  .vx-picks{flex-wrap:wrap;gap:0 8px;padding:4px 6px 6px 14px}
  .vx-pk-acts{order:5;flex:1 1 100%;margin-inline-start:-8px;border-top:1px solid var(--line);padding-top:4px}
  .vx-pk-b[data-act]{flex:1 1 0;min-width:0;padding:0 6px;gap:6px;font-size:13px}
  .vx-pk-b[data-act] span{overflow:hidden;text-overflow:ellipsis}
}
@container (max-width:460px){
  .vx-pk-b[data-act]{flex-direction:column;gap:3px;height:52px;font-size:11.5px}
  .vx-pk-b[data-more]{height:52px}
}
`;
