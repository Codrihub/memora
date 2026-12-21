// The Backups section of Settings: make a backup of the server's database now, list the
// ones kept in state/backups/ and download one (after the password). The same backups as
// `memora-cli db backup`; a restore still runs on the server, with Memora stopped.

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

const CSS = `
.bk-list{list-style:none;margin:0;padding:0}
.bk-list li{display:grid;grid-template-columns:minmax(0,1fr) auto;gap:4px 16px;align-items:center;padding:14px 24px;border-top:1px solid var(--line)}
.bk-list li:first-child{border-top:0}
.bk-when{font-size:14px;font-weight:550;color:var(--fg);min-width:0;overflow-wrap:anywhere}
.bk-meta{grid-column:1;display:flex;flex-wrap:wrap;gap:4px 12px;font-size:12.5px;color:var(--muted)}
.bk-meta span{display:inline-flex;align-items:center;gap:5px}
.bk-meta .ic{width:14px;height:14px}
.bk-list .btn{grid-column:2;grid-row:1 / span 2;height:36px}
.bk-empty{padding:18px 24px;font-size:13px;color:var(--muted)}
.bk-pw{margin-top:14px}
@container stm (max-width:560px){
  .bk-list li{grid-template-columns:minmax(0,1fr);padding:14px 16px}
  .bk-list .btn{grid-column:1;grid-row:auto;justify-self:start;margin-top:6px}
}
`;

export function backupSectionHTML(): string {
  return `<div class="st-card">
    <div class="st-row inl">
      <div class="st-l"><b>${t('Back up now')}</b><small>${t(
        'A copy of the server database (accounts, agent keys, activity log) and of Mnemo (chats, providers, models). The newest {n} are kept on the server.',
        { n: '10' },
      )}</small></div>
      <div class="st-c end"><button class="btn primary" id="bkMake" type="button">${icon('archive')}${t('Back up now')}</button></div>
    </div></div>
  <div class="st-card"><div class="st-ch"><h3>${t('Backups on the server')}</h3></div>
    <div id="bkList"><div class="bk-empty">${t('Loading…')}</div></div></div>
  <div class="st-card"><div class="st-row full"><div class="st-l"><b>${t('Restoring a backup')}</b><small>${t(
    'A restore runs on the server with Memora stopped: run {cmd}. The key seal is never part of a backup made here, so a downloaded copy cannot open stored agent keys.',
    { cmd: '<code>memora-cli db restore &lt;file&gt;</code>' },
  )}</small></div></div></div>`;
}

function when(secs: number): string {
  return new Date(secs * 1000).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
}

function rowHTML(b: BackupRow): string {
  const meta = [
    `<span>${fmtBytes(b.size + (b.mnemo_size || 0))}</span>`,
    b.mnemo ? `<span>${icon('mnemo')}${t('Mnemo included')}</span>` : '',
    b.kind === 'pre-restore' ? `<span>${icon('refresh')}${t('Kept by a restore')}</span>` : '',
  ].join('');
  return `<li><span class="bk-when">${esc(when(b.modified))}</span>
    <span class="bk-meta">${meta}</span>
    <button class="btn" type="button" data-bk="${esc(b.name)}" aria-label="${esc(t('Download the backup of {when}', { when: when(b.modified) }))}">${icon('download')}${t('Download')}</button></li>`;
}

function paint(host: HTMLElement, list: BackupRow[]): void {
  const box = host.querySelector<HTMLElement>('#bkList');
  if (!box) return;
  box.innerHTML = list.length
    ? `<ul class="bk-list">${list.map(rowHTML).join('')}</ul>`
    : `<div class="bk-empty">${t('No backups yet.')}</div>`;
  box.querySelectorAll<HTMLButtonElement>('[data-bk]').forEach((btn) => {
    btn.onclick = () => askDownload(btn.dataset.bk || '');
  });
}

/** The password, then the zip of the backup and its Mnemo copy. */
function askDownload(name: string): void {
  Modal.open({
    title: t('Download backup'),
    body: `<p>${esc(
      t('The file holds password hashes, sealed agent keys and Mnemo chats. Keep it somewhere private.'),
    )}</p><div class="bk-pw">${Modal.field(t('Your Memora password'), 'bkPw', { type: 'password' })}</div>`,
    onOpen: (body) => {
      const pw = body.querySelector<HTMLInputElement>('#bkPw');
      pw?.setAttribute('autocomplete', 'current-password');
      pw?.focus();
    },
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      {
        label: t('Download'),
        cls: 'primary',
        run: async (body) => {
          const pw = body.querySelector<HTMLInputElement>('#bkPw')!;
          if (!pw.value) {
            toast(t('Enter your Memora password'), 'warn');
            pw.focus();
            return;
          }
          try {
            await download(name, pw.value);
            Modal.close();
          } catch (err) {
            toast((err as Error).message || t('Could not download the backup'), 'err');
            pw.select();
          }
        },
      },
    ],
  });
}

async function download(name: string, current: string): Promise<void> {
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
  const blob = await res.blob();
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = name.replace(/\.db$/, '') + '.zip';
  document.body.append(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(a.href), 30_000);
}

export async function wireBackups(host: HTMLElement): Promise<void> {
  useStyles('backups-css', CSS);
  const make = host.querySelector<HTMLButtonElement>('#bkMake');
  if (make) {
    make.onclick = async () => {
      make.disabled = true;
      try {
        const r = await apiPost<Made>('/api/backups', {});
        paint(host, r.backups);
        if (r.warnings?.length) toast(r.warnings.map(ts).join(' '), 'warn');
        else toast(r.mnemo ? t('Backup made, with Mnemo') : t('Backup made'), 'ok');
        if (r.removed) toast(tn(r.removed, 'Removed {n} older backup', 'Removed {n} older backups', { n: r.removed }), 'info');
      } catch (err) {
        toast((err as Error).message || t('The backup failed'), 'err');
      } finally {
        make.disabled = false;
      }
    };
  }
  try {
    const r = await apiGet<BackupList>('/api/backups');
    paint(host, r.backups);
  } catch (err) {
    const box = host.querySelector<HTMLElement>('#bkList');
    if (box) box.innerHTML = `<div class="bk-empty">${esc((err as Error).message || t('Could not load backups'))}</div>`;
  }
}
