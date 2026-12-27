// The Backups section of Settings: make a backup of the server's database now, list the
// ones kept in state/backups/, download one or both in one go, and delete one or all
// (downloading and deleting ask for the owner's password).
// The same backups as `memora-cli db backup`. Restoring is in `./restore`.

import { apiGet, apiPost } from '../api';
import { el, esc, useStyles } from '../dom';
import { Modal } from '../modal';
import { toast } from '../toast';
import { icon } from '../ui/icons';
import { lang, t, tn } from '../i18n';
import { ts } from '../i18n/server';
import { backupForm, keepField, stayUntil, type Picked } from './backup-form';
import { forGood, partsHTML, partsOf, pinHTML, stayHTML, usePartStyles, wireMore, type Part, type PartId } from './backup-parts';
import { endHTML, onRestore, restoreSectionHTML, wireRestore } from './restore';
import { fmtBytes } from './storage';

interface BackupRow {
  name: string;
  size: number;
  modified: number;
  /** `zip`: one file with the parts the owner picked. */
  kind: 'backup' | 'pre-restore' | 'zip';
  mnemo: boolean;
  mnemo_size: number | null;
  key_seal: boolean;
  pinned?: boolean;
  until?: number | null;
}

interface BackupList {
  keep: number;
  backups: BackupRow[];
}

/** The list, with how a backup made by hand is getting on. */
interface Status extends BackupList {
  running: boolean;
  made: { at: number; ok: boolean; file: string; error: string; warnings: string[] } | null;
}

/** What was picked last time, on this device. */
const LAST_PICK = 'memora.backup.now';

/** Copies of the databases the console makes that are kept, besides those kept for good. */
const KEEP = 10;
/** The shortest time a button shows its busy state, so a fast backup still reads as work. */
const MIN_BUSY_MS = 650;
/** How long a button shows "Done" before going back to its label. */
const DONE_MS = 1600;

const CSS = `
.bk-acts .btn{position:relative}
.bk-acts .btn .ic,.bk-acts .btn .bk-spin,.bk-acts .btn .bk-ok{flex:none}
.bk-spin{width:15px;height:15px;border-radius:50%;border:2px solid currentColor;border-right-color:transparent;
  animation:bk-turn .7s linear infinite;box-sizing:border-box}
.bk-ok{display:inline-flex;animation:bk-pop .42s cubic-bezier(.2,1.4,.4,1)}
.bk-ok .ic{width:16px;height:16px}
.btn.bk-busy{cursor:progress}
@keyframes bk-turn{to{transform:rotate(360deg)}}
@keyframes bk-pop{0%{transform:scale(.3);opacity:0}100%{transform:scale(1);opacity:1}}
.bp-list li.bk-new{animation:bk-in .5s cubic-bezier(.2,.8,.2,1) both,bk-mark 2.4s ease-out .3s both}
.bp-list li.bk-new .bk-tag{animation:bk-tag 3s ease-out both}
@keyframes bk-in{from{opacity:0;transform:translateY(-12px)}to{opacity:1;transform:none}}
@keyframes bk-mark{from{background:color-mix(in srgb,var(--accent) 12%,transparent)}to{background:transparent}}
@keyframes bk-tag{0%,70%{opacity:1}100%{opacity:0}}
.bk-tag{font-weight:600;color:var(--accent)}
.bp-acts .btn{height:36px}
.bk-del{width:36px;padding:0;justify-content:center;color:var(--muted)}
.bk-del:hover,.bk-del:focus-visible{color:var(--danger,#d64545)}
.bk-head{display:flex;align-items:center;justify-content:space-between;gap:12px}
.bk-del-all{height:32px;font-size:13px;color:var(--muted)}
.bk-del-all:hover,.bk-del-all:focus-visible{color:var(--danger,#d64545)}
.bk-del-all[hidden]{display:none}
.bk-fade{animation:bk-in .4s ease-out both}
.bk-empty{padding:18px 24px;font-size:13px;color:var(--muted)}
.bk-pw{margin-top:14px}
@media (max-width:760px){
  /* Phones: Download and Delete as icon buttons on the right. */
  .bp-acts{gap:2px}
  .bp-acts .btn{width:40px;height:40px;padding:0;justify-content:center}
  .bp-acts .btn>span{display:none}
}
@media (prefers-reduced-motion:reduce){
  .bk-spin{animation-duration:1.6s}
  .bk-ok,.bp-list li.bk-new,.bp-list li.bk-new .bk-tag,.bk-fade{animation:none}
}
`;

export function backupSectionHTML(): string {
  return `<div class="st-card">
    <div class="st-ch"><h3>${t('Back up now')}</h3><p>${t('One backup right away, for instance before an update. It is kept on this server; you decide what goes in and how long it stays.')}</p></div>
    <div class="bp-foot bk-acts">
      <button class="btn" id="bkMakeGet" type="button">${icon('download')}<span>${t('Back up and download')}</span></button>
      <button class="btn primary" id="bkMake" type="button">${icon('archive')}<span>${t('Back up now')}</span></button>
    </div></div>
  <div class="st-card"><div class="st-ch bk-head"><h3>${t('Backups on the server')}</h3>
    <button class="btn ghost bk-del-all" id="bkDelAll" type="button" hidden>${icon('trash')}<span>${t('Delete all')}</span></button></div>
    <div id="bkList" aria-live="polite"><div class="bk-empty">${t('Loading…')}</div></div></div>
  ${restoreSectionHTML()}`;
}

const reduced = (): boolean => window.matchMedia('(prefers-reduced-motion: reduce)').matches;
const wait = (ms: number): Promise<void> => new Promise((r) => window.setTimeout(r, ms));

/** A button's busy state (spinner and `busyLabel`) until `done()` or `reset()`. */
function busy(btn: HTMLButtonElement, busyLabel: string): { done: () => void; reset: () => void } {
  const before = btn.innerHTML;
  btn.style.minWidth = `${btn.offsetWidth}px`;
  btn.disabled = true;
  btn.classList.add('bk-busy');
  btn.setAttribute('aria-busy', 'true');
  btn.innerHTML = `<span class="bk-spin" aria-hidden="true"></span><span>${esc(busyLabel)}</span>`;
  const back = (): void => {
    btn.innerHTML = before;
    btn.disabled = false;
    btn.classList.remove('bk-busy');
    btn.removeAttribute('aria-busy');
    btn.style.minWidth = '';
  };
  return {
    done: () => {
      btn.classList.remove('bk-busy');
      btn.removeAttribute('aria-busy');
      btn.innerHTML = `<span class="bk-ok" aria-hidden="true">${icon('check')}</span><span>${esc(t('Done'))}</span>`;
      window.setTimeout(back, DONE_MS);
    },
    reset: back,
  };
}

/** Wait until `since` is at least MIN_BUSY_MS ago. */
async function settle(since: number): Promise<void> {
  const left = MIN_BUSY_MS - (performance.now() - since);
  if (left > 0) await wait(left);
}

function when(secs: number): string {
  return new Date(secs * 1000).toLocaleString(lang(), { dateStyle: 'medium', timeStyle: 'short' });
}

/** Download and Delete at the end of a row. */
export const actsHTML = (name: string, at: string): string => `<span class="bp-acts">
      <button class="btn" type="button" data-bk="${esc(name)}" aria-label="${esc(t('Download the backup of {when}', { when: at }))}">${icon('download')}<span>${t('Download')}</span></button>
      <button class="btn ghost bk-del" type="button" data-bk-del="${esc(name)}" data-when="${esc(at)}" aria-label="${esc(t('Delete the backup of {when}', { when: at }))}" title="${esc(t('Delete'))}">${icon('trash')}</button>
    </span>`;

/** The same two in the list of automatic backups; `path` deletes one there. */
export function onActs<T>(e: Event, path: string, done: (v: T) => void): void {
  const at = e.target as HTMLElement;
  const get = at.closest<HTMLElement>('[data-bk]');
  const del = at.closest<HTMLElement>('[data-bk-del]');
  if (get) askDownload(get.dataset.bk!);
  if (del)
    askPassword<T>({
      title: t('Delete backup'),
      text: t('The backup of {when} is deleted. This cannot be undone.', { when: del.dataset.when! }),
      action: t('Delete'),
      danger: true,
      run: (current) => apiPost<T>(path, { name: del.dataset.bkDel, current }),
      fallback: t('Could not delete the backup'),
      onDone: done,
    });
}

function rowHTML(b: BackupRow, fresh: boolean, i: number): string {
  const meta = [
    fresh ? `<span class="bk-tag">${t('New')}</span>` : '',
    fmtBytes(b.size + (b.mnemo_size || 0)),
    b.kind === 'pre-restore' ? t('Kept by a restore') : '',
  ].filter(Boolean);
  const at = when(b.modified);
  return `<li data-name="${esc(b.name)}"${fresh ? ' class="bk-new"' : ''}><button type="button" class="bp-row" data-open aria-expanded="false" aria-controls="bkIn${i}">${icon('chev-right', 'i bp-chev')}<span><b>${esc(at)}${pinHTML(b.pinned)}</b><small>${meta.join(' · ')}</small></span></button>
    ${actsHTML(b.name, at)}<div class="bp-in" id="bkIn${i}" hidden></div></li>`;
}

const ALL: PartId[] = ['settings', 'mnemo', 'notes', 'history'];

/** What a backup in the list holds, and how long it stays. */
async function heldHTML(b: BackupRow, newer: number): Promise<string> {
  if (b.kind === 'zip') {
    const { parts, locked } = await partsOf(b.name);
    const always = b.pinned || !b.until;
    const words = always ? forGood() : t('Kept until {when}. Then it is deleted.', { when: esc(when(b.until!)) });
    const no = ALL.filter((id) => !parts.some((x) => x.id === id));
    return `${stayUntil(words, always)}${partsHTML(parts, no)}${locked ? `<p>${t('Locked: opening it takes its password. Sizes are before packing.')}</p>` : ''}${endHTML(b.name)}`;
  }
  const left = Math.max(1, KEEP - newer);
  const stay =
    b.kind === 'pre-restore'
      ? `<p class="bp-stay">${icon('clock')}<span>${t('What was here before a restore. It stays until you delete it.')}</span></p>`
      : stayHTML(b.pinned ? forGood() : tn(left, 'Kept until {n} newer backup is made here.', 'Kept until {n} newer backups are made here.'), !!b.pinned);
  const parts: Part[] = [{ id: 'settings', size: b.size }, ...(b.mnemo ? [{ id: 'mnemo' as const, size: b.mnemo_size || 0 }] : [])];
  return `${stay}${partsHTML(parts, ALL.filter((id) => !parts.some((x) => x.id === id)))}${endHTML(b.name)}`;
}

/** How long one stays, asked again. */
function askStay(b: BackupRow, done: (list: BackupRow[]) => void): void {
  const left = b.until ? Math.max(1, Math.round((b.until * 1000 - Date.now()) / 86_400_000)) : 0;
  const keep = keepField(true, b.until && !b.pinned ? { by: 'days', n: left } : { by: 'always', n: 1 });
  const body = el('div', 'mp-form');
  body.innerHTML = `<p style="margin:0 0 12px">${t('Counted from today.')}</p>`;
  body.append(keep.el);
  Modal.open({
    title: t('How long to keep it'),
    body,
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      {
        label: t('Save'),
        cls: 'primary',
        run: async () => {
          const k = keep.read();
          if (!k) return;
          try {
            const r = await apiPost<BackupList>('/api/backups/keep', { name: b.name, days: k.by === 'days' ? k.n : null });
            Modal.close();
            done(r.backups);
          } catch (e) {
            toast((e as Error).message, 'err');
          }
        },
      },
    ],
  });
}

/** Draw the list. With `fresh`, that row slides in and the rows below glide down to make room. */
function paint(host: HTMLElement, list: BackupRow[], fresh?: string): void {
  const box = host.querySelector<HTMLElement>('#bkList');
  if (!box) return;
  const all = host.querySelector<HTMLButtonElement>('#bkDelAll');
  if (all) all.hidden = !list.length;
  const animate = !reduced();
  // FLIP: where each row was before the list changed.
  const was = new Map<string, number>();
  if (animate) box.querySelectorAll<HTMLElement>('li[data-name]').forEach((li) => was.set(li.dataset.name!, li.getBoundingClientRect().top));
  box.innerHTML = list.length
    ? `<ul class="bp-list">${list.map((b, i) => rowHTML(b, b.name === fresh, i)).join('')}</ul>`
    : `<div class="bk-empty bk-fade">${t('No backups yet.')}</div>`;
  box.querySelectorAll<HTMLElement>('[data-open]').forEach((btn, i) => {
    const inside = box.querySelector<HTMLElement>(`#bkIn${i}`)!;
    const b = list[i];
    wireMore(btn, inside, () => heldHTML(b, list.slice(0, i).filter((x) => !x.pinned && x.kind === 'backup').length));
    const again = (backups: BackupRow[]): void => {
      paint(host, backups);
      box.querySelectorAll<HTMLElement>('[data-open]')[i]?.click();
    };
    inside.onclick = (e) => {
      if (onRestore(e, 'server')) return;
      if ((e.target as HTMLElement).closest('[data-stay]')) return askStay(b, again);
      const pin = (e.target as HTMLElement).closest<HTMLButtonElement>('[data-pin]');
      if (!pin) return;
      pin.disabled = true;
      void apiPost<BackupList>('/api/backups/keep', { name: b.name, on: !!pin.dataset.pin }).then(
        (r) => again(r.backups),
        (err: Error) => {
          pin.disabled = false;
          toast(err.message, 'err');
        },
      );
    };
  });
  box.querySelectorAll<HTMLButtonElement>('[data-bk]').forEach((btn) => {
    btn.onclick = () => askDownload(btn.dataset.bk || '');
  });
  box.querySelectorAll<HTMLButtonElement>('[data-bk-del]').forEach((btn) => {
    btn.onclick = () => askDelete(host, { name: btn.dataset.bkDel || '', when: btn.dataset.when || '' });
  });
  if (!animate) return;
  box.querySelectorAll<HTMLElement>('li[data-name]').forEach((li) => {
    const top = was.get(li.dataset.name!);
    if (top === undefined) return;
    const dy = top - li.getBoundingClientRect().top;
    if (!dy) return;
    li.animate([{ transform: `translateY(${dy}px)` }, { transform: 'none' }], {
      duration: 480,
      easing: 'cubic-bezier(.2,.8,.2,1)',
    });
  });
}

/** Fold the rows of `names` (every row with `null`) away, one after another. */
async function foldAway(host: HTMLElement, names: string[] | null): Promise<void> {
  if (reduced()) return;
  const rows = Array.from(host.querySelectorAll<HTMLElement>('#bkList li[data-name]')).filter(
    (li) => !names || names.includes(li.dataset.name!),
  );
  const step = names ? 0 : Math.min(60, 360 / Math.max(rows.length, 1));
  const runs = rows.map((li, i) => {
    const h = li.offsetHeight;
    li.style.overflow = 'hidden';
    return li.animate(
      [
        { height: `${h}px`, opacity: 1, transform: 'none' },
        { height: `${h}px`, opacity: 0, transform: 'translateX(24px)', offset: 0.55 },
        { height: '0px', opacity: 0, transform: 'translateX(24px)', paddingTop: '0px', paddingBottom: '0px', borderTopWidth: '0px' },
      ],
      { duration: 420, delay: i * step, easing: 'cubic-bezier(.4,0,.2,1)', fill: 'forwards' },
    ).finished;
  });
  await Promise.all(runs).catch(() => {});
}

interface PasswordAsk<T> {
  title: string;
  text: string;
  action: string;
  danger?: boolean;
  /** Runs with the typed password; a thrown error is shown and the dialog stays open. */
  run: (current: string) => Promise<T>;
  fallback: string;
  onDone: (value: T) => void;
  /** The dialog closed without `run` succeeding. */
  onCancel?: () => void;
}

/** A dialog that asks for the owner's password, then runs `run` with it. */
export function askPassword<T>(o: PasswordAsk<T>): void {
  let ok = false;
  Modal.open({
    title: o.title,
    body: `<p>${esc(o.text)}</p><div class="bk-pw">${Modal.field(t('Your Memora password'), 'bkPw', { type: 'password' })}</div>`,
    onOpen: (body) => {
      const pw = body.querySelector<HTMLInputElement>('#bkPw');
      if (!pw) return;
      pw.setAttribute('autocomplete', 'current-password');
      pw.addEventListener('keydown', (e) => {
        if (e.key !== 'Enter') return;
        e.preventDefault();
        body.closest('.modal')?.querySelector<HTMLButtonElement>('.modal-foot .btn.primary,.modal-foot .btn.danger')?.click();
      });
      pw.focus();
    },
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      {
        label: o.action,
        cls: o.danger ? 'danger' : 'primary',
        run: async (body) => {
          const pw = body.querySelector<HTMLInputElement>('#bkPw')!;
          if (!pw.value) {
            toast(t('Enter your Memora password'), 'warn');
            pw.focus();
            return;
          }
          try {
            const v = await o.run(pw.value);
            ok = true;
            Modal.close();
            o.onDone(v);
          } catch (err) {
            toast((err as Error).message || o.fallback, 'err');
            pw.select();
          }
        },
      },
    ],
  });
  const mh = document.getElementById('modalHost');
  if (mh && o.onCancel) {
    const mo = new MutationObserver(() => {
      if (mh.childElementCount) return;
      mo.disconnect();
      if (!ok) o.onCancel?.();
    });
    mo.observe(mh, { childList: true });
  }
}

const PRIVATE = (): string => t('The file holds password hashes, sealed agent keys and Mnemo chats. Keep it somewhere private.');

/** The password, then the file. */
function askDownload(name: string): void {
  askPassword({
    title: t('Download backup'),
    text: PRIVATE(),
    action: t('Download'),
    run: (pw) => download(name, pw),
    fallback: t('Could not download the backup'),
    onDone: () => undefined,
  });
}

/** The password, then delete one backup (or all of them, with `null`). */
function askDelete(host: HTMLElement, one: { name: string; when: string } | null): void {
  askPassword({
    title: one ? t('Delete backup') : t('Delete all backups'),
    text: one
      ? t('The backup of {when} and its Mnemo copy are deleted from the server. This cannot be undone.', { when: one.when })
      : t('Every backup on the server is deleted, with its Mnemo copy. This cannot be undone.'),
    action: one ? t('Delete') : t('Delete all'),
    danger: true,
    run: (current) =>
      apiPost<BackupList & { removed: string[] }>('/api/backups/delete', one ? { name: one.name, current } : { all: true, current }),
    fallback: t('Could not delete the backup'),
    onDone: async (r) => {
      await foldAway(host, one ? r.removed : null);
      paint(host, r.backups);
      toast(tn(r.removed.length, 'Deleted {n} backup', 'Deleted {n} backups', { n: r.removed.length }), 'ok');
    },
  });
}

function save(url: string, name: string): void {
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
}

/** Download a backup. A zip is fetched by the browser itself, however large it is; a copy of the
 *  databases is packed for it first. */
async function download(name: string, current: string): Promise<void> {
  if (name.endsWith('.zip')) {
    const { url } = await apiPost<{ url: string }>('/api/backups/ticket', { name, current });
    return save(url, name);
  }
  const res = await fetch('/api/backups/download', {
    method: 'POST',
    credentials: 'same-origin',
    headers: { accept: 'application/zip, application/json', 'content-type': 'application/json' },
    body: JSON.stringify({ name, current }),
    cache: 'no-store',
  });
  if (!res.ok) {
    const data = (await res.json().catch(() => ({}))) as { error?: string };
    throw new Error(data.error ? ts(data.error) : t('Could not download the backup'));
  }
  const url = URL.createObjectURL(await res.blob());
  save(url, name.replace(/\.db$/, '') + '.zip');
  window.setTimeout(() => URL.revokeObjectURL(url), 30_000);
}

function lastPick(): Picked | null {
  try {
    return JSON.parse(localStorage.getItem(LAST_PICK) || 'null') as Picked | null;
  } catch {
    return null;
  }
}

/** Ask what goes in and how long it stays; `go` starts it. */
function askMake(go: (p: Picked) => void): void {
  const body = el('form', 'mp-form');
  body.setAttribute('novalidate', '');
  void apiGet<{ history: boolean }>('/api/restore').then(
    ({ history }) => {
      const form = backupForm({ one: true, was: lastPick(), locked: false, hasHistory: history });
      body.append(form.el);
      const start = (): void => {
        const p = form.read();
        if (!p) return;
        // The password is never kept here, only that there was one.
        const { lock: _lock, ...rest } = p;
        localStorage.setItem(LAST_PICK, JSON.stringify(rest));
        Modal.close();
        go(p);
      };
      body.onsubmit = (e) => {
        e.preventDefault();
        start();
      };
      Modal.open({
        title: t('Back up now'),
        body,
        actions: [
          { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
          { label: t('Back up now'), cls: 'primary', run: start },
        ],
      });
    },
    (e: Error) => toast(e.message, 'err'),
  );
}

async function refresh(host: HTMLElement, fresh?: string): Promise<void> {
  const r = await apiGet<BackupList>('/api/backups');
  paint(host, r.backups, fresh);
}

export async function wireBackups(host: HTMLElement): Promise<void> {
  usePartStyles();
  useStyles('backups-css', CSS);
  wireRestore(host);
  const make = (btn: HTMLButtonElement, then?: (name: string) => void): void => {
    btn.onclick = () =>
      askMake(async (p) => {
        const since = performance.now();
        const state = busy(btn, t('Backing up…'));
        try {
          await apiPost('/api/backups/make', { settings: p.settings, mnemo: p.mnemo, vault: p.vault, history: p.history, lock: p.lock, days: p.keep_by === 'days' ? p.keep : null });
          let s = await apiGet<Status>('/api/backups');
          while (s.running) {
            await wait(600);
            s = await apiGet<Status>('/api/backups');
          }
          await settle(since);
          if (!s.made?.ok) throw new Error(ts(s.made?.error || '') || t('The backup failed'));
          state.done();
          paint(host, s.backups, s.made.file);
          if (s.made.warnings.length) toast(s.made.warnings.map(ts).join(' '), 'warn');
          else toast(t('Backup made'), 'ok');
          then?.(s.made.file);
        } catch (err) {
          state.reset();
          toast((err as Error).message || t('The backup failed'), 'err', 8000);
        }
      });
  };
  const now = host.querySelector<HTMLButtonElement>('#bkMake');
  if (now) make(now);
  const get = host.querySelector<HTMLButtonElement>('#bkMakeGet');
  if (get) make(get, askDownload);
  const delAll = host.querySelector<HTMLButtonElement>('#bkDelAll');
  if (delAll) delAll.onclick = () => askDelete(host, null);
  try {
    await refresh(host);
  } catch (err) {
    const box = host.querySelector<HTMLElement>('#bkList');
    if (box) box.innerHTML = `<div class="bk-empty">${esc((err as Error).message || t('Could not load backups'))}</div>`;
  }
}
