// The Backups section of Settings: make a backup of the server's database now, list the
// ones kept in state/backups/, download one or both in one go, and delete one or all
// (downloading and deleting ask for the owner's password).
// The same backups as `memora-cli db backup`; a restore still runs on the server, with
// Memora stopped.

import { apiGet, apiPost } from '../api';
import { esc, useStyles } from '../dom';
import { Modal } from '../modal';
import { toast } from '../toast';
import { icon } from '../ui/icons';
import { t, tn } from '../i18n';
import { ts } from '../i18n/server';
import { fmtBytes } from './storage';

interface BackupRow {
  name: string;
  size: number;
  modified: number;
  kind: 'backup' | 'pre-restore';
  mnemo: boolean;
  mnemo_size: number | null;
  key_seal: boolean;
}

interface BackupList {
  keep: number;
  backups: BackupRow[];
}

interface Made extends BackupList {
  name: string;
  mnemo: boolean;
  warnings: string[];
  removed: number;
}

/** What to download: a backup by name, or a new one made after the password. */
type Target = { name: string } | { fresh: true };

/** The shortest time a button shows its busy state, so a fast backup still reads as work. */
const MIN_BUSY_MS = 650;
/** How long a button shows "Done" before going back to its label. */
const DONE_MS = 1600;

const CSS = `
.bk-acts{display:flex;justify-content:flex-end;align-items:center;gap:10px;flex-wrap:wrap}
.bk-acts .btn{position:relative}
.bk-acts .btn .ic,.bk-acts .btn .bk-spin,.bk-acts .btn .bk-ok{flex:none}
.bk-spin{width:15px;height:15px;border-radius:50%;border:2px solid currentColor;border-right-color:transparent;
  animation:bk-turn .7s linear infinite;box-sizing:border-box}
.bk-ok{display:inline-flex;animation:bk-pop .42s cubic-bezier(.2,1.4,.4,1)}
.bk-ok .ic{width:16px;height:16px}
.btn.bk-busy{cursor:progress}
@keyframes bk-turn{to{transform:rotate(360deg)}}
@keyframes bk-pop{0%{transform:scale(.3);opacity:0}100%{transform:scale(1);opacity:1}}
.bk-list{list-style:none;margin:0;padding:0}
.bk-list li{display:grid;grid-template-columns:minmax(0,1fr) auto;gap:4px 16px;align-items:center;padding:14px 24px;
  border-top:1px solid var(--line);background:transparent}
.bk-list li:first-child{border-top:0}
.bk-list li.bk-new{animation:bk-in .5s cubic-bezier(.2,.8,.2,1) both,bk-mark 2.4s ease-out .3s both}
.bk-list li.bk-new .bk-tag{animation:bk-tag 3s ease-out both}
@keyframes bk-in{from{opacity:0;transform:translateY(-12px)}to{opacity:1;transform:none}}
@keyframes bk-mark{from{background:color-mix(in srgb,var(--accent) 12%,transparent)}to{background:transparent}}
@keyframes bk-tag{0%,70%{opacity:1}100%{opacity:0}}
.bk-tag{font-weight:600;color:var(--accent)}
.bk-when{font-size:14px;font-weight:550;color:var(--fg);min-width:0;overflow-wrap:anywhere}
.bk-meta{grid-column:1;display:flex;flex-wrap:wrap;gap:4px 12px;font-size:12.5px;color:var(--muted)}
.bk-meta span{display:inline-flex;align-items:center;gap:5px}
.bk-meta .ic{width:14px;height:14px}
.bk-row-acts{grid-column:2;grid-row:1 / span 2;display:flex;align-items:center;gap:6px}
.bk-row-acts .btn{height:36px}
.bk-del{width:36px;padding:0;justify-content:center;color:var(--muted)}
.bk-del:hover,.bk-del:focus-visible{color:var(--danger,#d64545)}
.bk-head{display:flex;align-items:center;justify-content:space-between;gap:12px}
.bk-del-all{height:32px;font-size:13px;color:var(--muted)}
.bk-del-all:hover,.bk-del-all:focus-visible{color:var(--danger,#d64545)}
.bk-del-all[hidden]{display:none}
.bk-fade{animation:bk-in .4s ease-out both}
.bk-empty{padding:18px 24px;font-size:13px;color:var(--muted)}
.bk-pw{margin-top:14px}
@container stm (max-width:560px){
  .bk-acts{justify-content:stretch}
  .bk-acts .btn{flex:1 1 auto;justify-content:center}
  .bk-list li{grid-template-columns:minmax(0,1fr);padding:14px 16px}
  .bk-row-acts{grid-column:1;grid-row:auto;margin-top:6px}
}
@media (max-width:760px){
  /* Phones: the date and size on the left, Download and Delete as icon buttons on the right. */
  .bk-list li{grid-template-columns:minmax(0,1fr) auto;padding:12px 8px 12px 16px}
  .bk-row-acts{grid-column:2;grid-row:1 / span 2;margin-top:0;gap:2px}
  .bk-row-acts .btn{width:40px;height:40px;padding:0;justify-content:center}
  .bk-row-acts .btn>span{display:none}
  .bk-empty{padding:16px}
}
@media (prefers-reduced-motion:reduce){
  .bk-spin{animation-duration:1.6s}
  .bk-ok,.bk-list li.bk-new,.bk-list li.bk-new .bk-tag,.bk-fade{animation:none}
}
`;

export function backupSectionHTML(): string {
  return `<div class="st-card">
    <div class="st-row">
      <div class="st-l"><b>${t('Back up now')}</b><small>${t(
        'A copy of the server database (accounts, agent keys, activity log) and of Mnemo (chats, providers, models). The newest {n} are kept on the server.',
        { n: '10' },
      )}</small></div>
      <div class="st-c bk-acts">
        <button class="btn" id="bkMakeGet" type="button">${icon('download')}<span>${t('Back up and download')}</span></button>
        <button class="btn primary" id="bkMake" type="button">${icon('archive')}<span>${t('Back up now')}</span></button>
      </div>
    </div></div>
  <div class="st-card"><div class="st-ch bk-head"><h3>${t('Backups on the server')}</h3>
    <button class="btn ghost bk-del-all" id="bkDelAll" type="button" hidden>${icon('trash')}<span>${t('Delete all')}</span></button></div>
    <div id="bkList" aria-live="polite"><div class="bk-empty">${t('Loading…')}</div></div></div>
  <div class="st-card"><div class="st-row full"><div class="st-l"><b>${t('Restoring a backup')}</b><small>${t(
    'A restore runs on the server with Memora stopped: run {cmd}. The key seal is never part of a backup made here, so a downloaded copy cannot open stored agent keys.',
    { cmd: '<code>memora-cli db restore &lt;file&gt;</code>' },
  )}</small></div></div></div>`;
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
  return new Date(secs * 1000).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
}

function rowHTML(b: BackupRow, fresh: boolean): string {
  const meta = [
    fresh ? `<span class="bk-tag">${t('New')}</span>` : '',
    `<span>${fmtBytes(b.size + (b.mnemo_size || 0))}</span>`,
    b.mnemo ? `<span>${icon('mnemo')}${t('Mnemo included')}</span>` : '',
    b.kind === 'pre-restore' ? `<span>${icon('refresh')}${t('Kept by a restore')}</span>` : '',
  ].join('');
  const at = when(b.modified);
  return `<li data-name="${esc(b.name)}"${fresh ? ' class="bk-new"' : ''}><span class="bk-when">${esc(at)}</span>
    <span class="bk-meta">${meta}</span>
    <span class="bk-row-acts">
      <button class="btn" type="button" data-bk="${esc(b.name)}" aria-label="${esc(t('Download the backup of {when}', { when: at }))}">${icon('download')}<span>${t('Download')}</span></button>
      <button class="btn ghost bk-del" type="button" data-bk-del="${esc(b.name)}" data-when="${esc(at)}" aria-label="${esc(t('Delete the backup of {when}', { when: at }))}" title="${esc(t('Delete'))}">${icon('trash')}</button>
    </span></li>`;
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
    ? `<ul class="bk-list">${list.map((b) => rowHTML(b, b.name === fresh)).join('')}</ul>`
    : `<div class="bk-empty bk-fade">${t('No backups yet.')}</div>`;
  box.querySelectorAll<HTMLButtonElement>('[data-bk]').forEach((btn) => {
    btn.onclick = () => askDownload(host, { name: btn.dataset.bk || '' });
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
function askPassword<T>(o: PasswordAsk<T>): void {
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

/** The password, then the zip: of a backup on the server, or of a new one made first. */
function askDownload(host: HTMLElement, target: Target, onDone?: (name: string) => void, onCancel?: () => void): void {
  const fresh = 'fresh' in target;
  askPassword({
    title: fresh ? t('Back up and download') : t('Download backup'),
    text: PRIVATE(),
    action: fresh ? t('Back up and download') : t('Download'),
    run: (pw) => download(target, pw),
    fallback: t('Could not download the backup'),
    onDone: (name) => {
      onDone?.(name);
      if (fresh) void refresh(host, name).catch(() => {});
    },
    onCancel,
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

/** Download the zip; returns the backup's name. */
async function download(target: Target, current: string): Promise<string> {
  const body = 'fresh' in target ? { new: true, current } : { name: target.name, current };
  const res = await fetch('/api/backups/download', {
    method: 'POST',
    credentials: 'same-origin',
    headers: { accept: 'application/zip, application/json', 'content-type': 'application/json' },
    body: JSON.stringify(body),
    cache: 'no-store',
  });
  if (!res.ok) {
    const data = (await res.json().catch(() => ({}))) as { error?: string };
    throw new Error(data.error ? ts(data.error) : t('Could not download the backup'));
  }
  const name = res.headers.get('x-memora-backup') || ('name' in target ? target.name : 'memora-backup.db');
  const blob = await res.blob();
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = name.replace(/\.db$/, '') + '.zip';
  document.body.append(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(a.href), 30_000);
  return name;
}

async function refresh(host: HTMLElement, fresh?: string): Promise<void> {
  const r = await apiGet<BackupList>('/api/backups');
  paint(host, r.backups, fresh);
}

export async function wireBackups(host: HTMLElement): Promise<void> {
  useStyles('backups-css', CSS);
  const make = host.querySelector<HTMLButtonElement>('#bkMake');
  if (make) {
    make.onclick = async () => {
      const since = performance.now();
      const state = busy(make, t('Backing up…'));
      try {
        const r = await apiPost<Made>('/api/backups', {});
        await settle(since);
        state.done();
        paint(host, r.backups, r.name);
        if (r.warnings?.length) toast(r.warnings.map(ts).join(' '), 'warn');
        else toast(r.mnemo ? t('Backup made, with Mnemo') : t('Backup made'), 'ok');
        if (r.removed) toast(tn(r.removed, 'Removed {n} older backup', 'Removed {n} older backups', { n: r.removed }), 'info');
      } catch (err) {
        state.reset();
        toast((err as Error).message || t('The backup failed'), 'err');
      }
    };
  }
  const makeGet = host.querySelector<HTMLButtonElement>('#bkMakeGet');
  if (makeGet) {
    makeGet.onclick = () => {
      const state = busy(makeGet, t('Backing up…'));
      askDownload(
        host,
        { fresh: true },
        () => {
          state.done();
          toast(t('Backup made and downloaded'), 'ok');
        },
        state.reset,
      );
    };
  }
  const delAll = host.querySelector<HTMLButtonElement>('#bkDelAll');
  if (delAll) delAll.onclick = () => askDelete(host, null);
  try {
    await refresh(host);
  } catch (err) {
    const box = host.querySelector<HTMLElement>('#bkList');
    if (box) box.innerHTML = `<div class="bk-empty">${esc((err as Error).message || t('Could not load backups'))}</div>`;
  }
}
