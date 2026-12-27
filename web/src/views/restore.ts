// Restoring a backup from Settings, Backups: pick one (a backup listed there, a file on this
// device or one on the server), open it with its password if it is locked, choose what comes
// back, confirm. The server prepares it, starts again and puts it in place; what it replaces
// is kept.

import { apiGet, apiPost } from '../api';
import { attr, el, esc, useStyles } from '../dom';
import { t, tn } from '../i18n';
import { ts } from '../i18n/server';
import { Modal } from '../modal';
import { toast } from '../toast';
import { icon } from '../ui/icons';
import { runTime } from '../ui/when';
import { moreHTML, PARTS, usePartStyles, wireMore, type Part, type PartId } from './backup-parts';
import { fmtBytes } from './storage';

/** Where a backup is taken from. */
export type Source = { from: 'auto' | 'server' | 'path'; name: string } | { from: 'file'; file: File };

interface About {
  made: number;
  version: string;
  parts: Part[];
}

interface Look {
  id: string;
  name: string;
  made: number | null;
  version: string | null;
  locked: boolean;
  parts: Part[];
  account: string | null;
  agents: number;
  chats: number;
  schedules: number;
  notes: number;
  keys: number;
  keys_open: number;
}

interface Job {
  state: 'working' | 'locked' | 'password' | 'open' | 'restarting' | 'failed';
  look?: Look;
  about?: About | null;
  error?: string;
}

interface Last {
  at: number;
  ok: boolean;
  error: string;
  name: string;
  parts: PartId[];
  notes: { added: number; replaced: number; moved: number; same: number; left: number; skipped: number };
  keys_lost: number;
  account: string | null;
  copy: string | null;
  kept: string | null;
  seen: boolean;
}

interface Now {
  last: Last | null;
  account: string | null;
  vault: string | null;
  history: boolean;
}

type Way = 'add' | 'replace' | 'exact';

const PATH = '/api/restore';
/** One piece of an upload; proxies refuse large requests. */
const PIECE = 8 * 1024 * 1024;

const CSS = `
.rst-from{list-style:none;margin:0;padding:0}
.rst-from>li{border-top:1px solid var(--line)}
.rst-from button{display:grid;grid-template-columns:20px minmax(0,1fr) 16px;gap:0 14px;align-items:center;width:100%;padding:14px 24px;border:0;background:none;font:inherit;text-align:start;color:var(--fg);cursor:pointer}
.rst-from button:hover{background:var(--hover)}
.rst-from button:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.rst-from .i{width:19px;height:19px;color:var(--muted)}
.rst-from .i:last-child{width:16px;height:16px}
[dir=rtl] .rst-from .i:last-child{transform:scaleX(-1)}
.rst-from b{display:block;font-size:14px;font-weight:550}
.rst-from small{display:block;margin-top:2px;font-size:12.5px;line-height:1.5;color:var(--muted)}
.rst-how{margin:0;padding-inline-start:20px;font-size:13px;line-height:1.6;color:var(--text-2,var(--fg))}
.rst-how li{margin:0 0 6px}
.rst-how li:last-child{margin:0}
.rst-last{display:flex;gap:12px;margin:0 24px 18px;padding:14px 16px;border-radius:12px;background:var(--surface-2);font-size:13px;line-height:1.55;color:var(--text-2,var(--fg))}
.rst-last>.i{flex:none;width:19px;height:19px;margin-top:1px;color:var(--accent)}
.rst-last.bad>.i{color:var(--warn,#d97706)}
.rst-last>div{flex:1;min-width:0}
.rst-last b{display:block;font-size:14px;font-weight:600;color:var(--fg)}
.rst-last p{margin:4px 0 0;overflow-wrap:anywhere}
.rst-last .btn{flex:none;align-self:flex-start}
.modal:has(.rst){width:min(580px,100%)}
.modal:has(.rst-next){animation:none}
.rst h4{margin:22px 0 8px;font-size:13px;font-weight:600;color:var(--fg)}
.rst>h4:first-child{margin-top:0}
.rst .bp+.ui-help{margin:8px 2px 0;font-size:12.5px;color:var(--muted)}
.rst>p{margin:0;font-size:13.5px;line-height:1.55;color:var(--text-2,var(--fg))}
.rst>p+p,.rst>ul+p,.rst>p+.ui-fld{margin-top:12px}
.rst .ui-fld{margin-top:18px}
.rst .bp input{margin-top:3px}
.rst .rst-say{display:flex;gap:10px;margin-top:14px;font-size:13px;line-height:1.55;color:var(--text-2,var(--fg))}
.rst-say .i{flex:none;width:17px;height:17px;margin-top:2px;color:var(--muted)}
.rst-say.warn .i{color:var(--warn,#d97706)}
.rst-does{margin:0;padding:0;list-style:none;border:1px solid var(--line);border-radius:12px}
.rst-does li{padding:12px 14px;border-top:1px solid var(--line);font-size:13px;line-height:1.5;color:var(--muted)}
.rst-does li:first-child{border-top:0}
.rst-does b{display:block;font-size:14px;font-weight:560;color:var(--fg)}
.rst-busy{display:flex;flex-direction:column;align-items:center;gap:14px;padding:26px 0 30px;text-align:center;font-size:13.5px;line-height:1.55;color:var(--text-2,var(--fg))}
.rst-busy b{display:block;font-size:15px;font-weight:600;color:var(--fg)}
.rst-spin{width:30px;height:30px;border-radius:50%;border:3px solid var(--line-strong);border-top-color:var(--accent);animation:rst-turn .8s linear infinite}
.rst-bar{width:min(280px,100%);height:6px;border-radius:3px;background:var(--line-strong);overflow:hidden}
.rst-bar i{display:block;height:100%;width:0;border-radius:3px;background:var(--accent);transition:width .2s}
.rst-end{display:flex;align-items:center;justify-content:space-between;gap:12px;margin-top:12px}
.bp-in .rst-end p{margin:0;min-width:0;overflow-wrap:anywhere}
.rst-end .btn{flex:none}
@keyframes rst-turn{to{transform:rotate(360deg)}}
@container stm (max-width:560px){.rst-from button{padding-inline:16px}.rst-last{margin-inline:16px;flex-wrap:wrap}.rst-last>div{flex-basis:calc(100% - 31px)}.rst-last .btn{margin-inline-start:31px}}
@media (prefers-reduced-motion:reduce){.rst-spin{animation-duration:2.4s}.rst-bar i{transition:none}}
`;

const wait = (ms: number): Promise<void> => new Promise((r) => window.setTimeout(r, ms));

/** The end of an opened backup in a list: its file name, and Restore. */
export const endHTML = (name: string): string =>
  `<div class="rst-end"><p dir="ltr">${esc(name)}</p><button type="button" class="btn sm" data-restore="${attr(name)}">${t('Restore')}</button></div>`;

export const restoreSectionHTML = (): string => `<div class="st-card" id="rsCard"><div class="st-ch"><h3>${t('Restore a backup')}</h3><p>${t(
  'Bring back everything or only some parts, also from another Memora. For a backup listed above, open it and press Restore.',
)}</p></div><div id="rsLast"></div>
  <ul class="rst-from"><li><button type="button" id="rsFile">${icon('download')}<span><b>${t('A file on this device')}</b><small>${t('A backup you downloaded, or copied from its folder.')}</small></span>${icon('chev-right')}</button></li>
    <li><button type="button" id="rsPath">${icon('folder')}<span><b>${t('A file on the server')}</b><small>${t('For a large one, or one on a drive connected to the server.')}</small></span>${icon('chev-right')}</button></li></ul>
  ${moreHTML('rsHow', t('How restoring works'))}</div>`;

const howHTML = (): string => `<ol class="rst-how"><li>${t('You pick a backup. If it is locked, you enter the password it was locked with.')}</li>
  <li>${t('Memora checks it and shows what is in it. You choose what comes back, and what happens to the notes that are there now.')}</li>
  <li>${t('You confirm with your Memora password. Nothing has changed until then.')}</li>
  <li>${t('Memora copies what is about to be replaced, starts again and puts the backup in place. This takes a moment, and agents reconnect by themselves.')}</li>
  <li>${t('What was replaced stays on the server: the settings and Mnemo as a backup in the list above, notes in a folder this page names.')}</li></ol>
  <p style="margin-top:12px">${t('On a new server: create an account, choose the notes folder, then restore here.')}</p>`;

function lastHTML(l: Last): string {
  const n = l.notes;
  const lines = l.ok
    ? [
        l.parts.map((p) => PARTS[p].name).join(', '),
        l.parts.includes('notes')
          ? t('Notes: {added} added, {replaced} replaced, {moved} moved away, {same} as they were.', { added: n.added, replaced: n.replaced, moved: n.moved, same: n.same + n.left })
          : '',
        n.skipped ? tn(n.skipped, '{n} file was not written: a link or a folder is in the way.', '{n} files were not written: a link or a folder is in the way.') : '',
        l.keys_lost ? tn(l.keys_lost, '{n} stored key could not be opened. Enter it again.', '{n} stored keys could not be opened. Enter them again.') : '',
      ]
    : [esc(ts(l.error))];
  if (l.copy) lines.push(t('The settings and Mnemo as they were are in the list above, marked as kept by a restore.'));
  if (l.kept) lines.push(t('The files it replaced are in {folder}.', { folder: `<code dir="ltr">${esc(l.kept)}</code>` }));
  return `<div class="rst-last${l.ok ? '' : ' bad'}" role="status">${icon(l.ok ? 'check' : 'alert')}<div><b>${
    l.ok ? t('Restored {when}', { when: esc(runTime(l.at)) }) : t('The restore did not finish')
  }</b>${lines
    .filter(Boolean)
    .map((x) => `<p>${x}</p>`)
    .join('')}</div><button type="button" class="btn sm" data-seen>${t('OK')}</button></div>`;
}

// ---------------- the dialog ----------------

/** One restore, from picking the backup to the restart. A closed dialog ends it. */
class Restore {
  private id = '';
  private look: Look | null = null;
  private now: Now | null = null;
  private steps = 0;
  /** Past the point where closing the dialog stops it. */
  private sure = false;
  private gone = false;
  private about: About | null = null;
  private picked: { parts: PartId[]; notes: Way; keep: boolean } | null = null;

  constructor(private source: Source) {}

  private step(title: string, html: string, actions: Parameters<typeof Modal.open>[0]['actions'] = []): HTMLElement {
    const body = el('form', `rst${this.steps++ ? ' rst-next' : ''}`);
    body.setAttribute('novalidate', '');
    body.innerHTML = html;
    body.onsubmit = (e) => {
      e.preventDefault();
      body.closest('.modal')?.querySelector<HTMLButtonElement>('.modal-foot .btn.primary')?.click();
    };
    Modal.open({ title, body, actions });
    const host = document.getElementById('modalHost')!;
    const watch = new MutationObserver(() => {
      if (host.contains(body)) return;
      watch.disconnect();
      if (host.childElementCount || this.sure) return;
      this.gone = true;
      if (this.id) void apiPost(`${PATH}/cancel`, { id: this.id }).catch(() => undefined);
    });
    watch.observe(host, { childList: true });
    return body;
  }

  private busy(title: string, what: string, more = '', bar = false): HTMLElement {
    return this.step(
      title,
      `<div class="rst-busy" role="status">${bar ? '<span class="rst-bar"><i></i></span>' : '<span class="rst-spin" aria-hidden="true"></span>'}<span><b>${what}</b><span data-more>${more}</span></span></div>`,
    );
  }

  private failed(e: unknown): void {
    if (this.gone) return;
    this.sure = false;
    this.step(t('Restore a backup'), `<p>${esc(ts((e as Error).message))}</p>`, [{ label: t('Close'), cls: 'primary', run: () => Modal.close() }]);
  }

  async start(): Promise<void> {
    try {
      this.now = await apiGet<Now>(PATH);
      if (this.source.from === 'file') await this.upload(this.source.file);
      if (!this.gone) await this.open();
    } catch (e) {
      this.failed(e);
    }
  }

  private async upload(file: File): Promise<void> {
    const body = this.busy(t('Restore a backup'), t('Uploading…'), fmtBytes(file.size), true);
    this.id = (await apiPost<{ id: string }>(`${PATH}/upload`)).id;
    const bar = body.querySelector<HTMLElement>('.rst-bar i')!;
    const more = body.querySelector<HTMLElement>('[data-more]')!;
    let at = 0;
    let tries = 0;
    while (at < file.size && !this.gone) {
      let r: Response | null = null;
      try {
        r = await fetch(`${PATH}/upload/${this.id}?at=${at}`, {
          method: 'POST',
          credentials: 'same-origin',
          headers: { 'content-type': 'application/octet-stream', accept: 'application/json' },
          body: file.slice(at, at + PIECE),
        });
      } catch {
        // The connection dropped: once more from where the server is.
      }
      const d = r ? ((await r.json().catch(() => ({}))) as { size?: number; error?: string }) : {};
      if (r?.ok && typeof d.size === 'number') {
        at = d.size;
        tries = 0;
      } else if (r && r.status < 500) {
        throw new Error(d.error ? ts(d.error) : t('The upload was refused ({status}).', { status: r.status }));
      } else if (++tries > 4) {
        throw new Error(t('The upload stopped. Check the connection, or copy the file to the server and restore it from there.'));
      } else await wait(1000 * tries);
      bar.style.width = `${(at / file.size) * 100}%`;
      more.textContent = t('{done} of {all}', { done: fmtBytes(at), all: fmtBytes(file.size) });
    }
  }

  /** Follow the server until it needs something. */
  private async follow(): Promise<Job> {
    for (;;) {
      const j = await apiGet<Job>(`${PATH}/job/${this.id}`);
      if (j.state !== 'working' || this.gone) return j;
      await wait(400);
    }
  }

  private async open(password?: string): Promise<void> {
    this.busy(t('Restore a backup'), t('Opening the backup…'), t('A large one takes a while.'));
    const s = this.source;
    const what = s.from === 'file' ? { from: 'upload', name: s.file.name } : { from: s.from, name: s.name };
    this.id = (await apiPost<{ id: string }>(`${PATH}/look`, { ...what, id: this.id || undefined, password })).id;
    const j = await this.follow();
    if (this.gone) return;
    if (j.state === 'open') {
      this.look = j.look!;
      this.choose();
    } else if (j.state === 'locked' || j.state === 'password') this.askLock(j);
    else this.failed(new Error(j.error || t('The backup could not be opened')));
  }

  private askLock(j: Job): void {
    const a = (this.about = j.about ?? this.about);
    const body = this.step(
      t('This backup is locked'),
      `<p>${a ? t('Made {when} with Memora {version}.', { when: esc(runTime(a.made)), version: esc(a.version) }) : ''} ${t('Enter the password it was locked with. It may be an older one than the password in use now.')}</p>
      <div class="ui-fld"><label for="rsLock">${t('Password of the backup')}</label><input id="rsLock" class="ui-input" type="password" autocomplete="off"${j.state === 'password' ? ' aria-invalid="true" aria-describedby="rsLockE"' : ''}>${
        j.state === 'password' ? `<span class="ui-help" id="rsLockE">${t('That is not the password of this backup.')}</span>` : ''
      }</div>`,
      [
        { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
        {
          label: t('Open'),
          cls: 'primary',
          run: () => {
            const pw = body.querySelector<HTMLInputElement>('#rsLock')!.value;
            if (pw) void this.open(pw).catch((e) => this.failed(e));
            else body.querySelector<HTMLInputElement>('#rsLock')!.focus();
          },
        },
      ],
    );
  }

  /** What a part of this backup holds, in numbers. */
  private holds(id: PartId): string {
    const l = this.look!;
    if (id === 'settings') return [l.account ? t('Account {name}', { name: esc(l.account) }) : '', tn(l.agents, '{n} agent', '{n} agents')].filter(Boolean).join(' · ');
    if (id === 'mnemo') return `${tn(l.chats, '{n} chat', '{n} chats')} · ${tn(l.schedules, '{n} schedule', '{n} schedules')}`;
    if (id === 'notes') return tn(l.notes, '{n} note', '{n} notes');
    return t('So you can go back to older versions of a note. They take the place of those here.');
  }

  private choose(error = ''): void {
    const l = this.look!;
    const now = this.now!;
    const was = this.picked;
    const files = (id: PartId): boolean => id === 'notes' || id === 'history';
    const row = (p: Part): string => {
      const shut = files(p.id) && !now.vault;
      const on = !shut && (was ? was.parts.includes(p.id) : true);
      return `<li class="pick"><label><input type="checkbox" name="part" value="${p.id}"${on ? ' checked' : ''}${shut ? ' disabled' : ''}><span><b>${PARTS[p.id].name}</b><small>${
        shut ? t('Choose the notes folder of this server first, in Settings, Notes folder.') : this.holds(p.id)
      }</small></span><em>${fmtBytes(p.size)}</em></label></li>`;
    };
    const radio = (name: string, value: string, on: boolean, title: string, text: string): string =>
      `<li class="pick"><label><input type="radio" name="${name}" value="${value}"${on ? ' checked' : ''}><span><b>${title}</b><small>${text}</small></span></label></li>`;
    const way = was?.notes ?? 'add';
    const facts = [l.made ? esc(runTime(l.made)) : '', l.version ? `Memora ${esc(l.version)}` : '', l.locked ? t('Locked') : ''].filter(Boolean).join(' · ');
    const lost = l.keys - l.keys_open;
    const account =
      now.account && l.account
        ? `<div data-for="settings"><h4>${t('Signing in afterwards')}</h4><ul class="bp">${radio('keep', '1', was?.keep ?? true, t('As now, with {name}', { name: esc(now.account) }), t('Your name and password stay as they are, and you stay signed in.'))}${radio(
            'keep',
            '',
            !(was?.keep ?? true),
            t('With the account from the backup, {name}', { name: esc(l.account) }),
            t('You need the password from the time of the backup.'),
          )}</ul></div>`
        : '';
    const body = this.step(
      t('Restore a backup'),
      `${error ? `<p class="rst-say warn" >${icon('alert')}<span>${esc(ts(error))}</span></p>` : ''}<h4>${t('What comes back')}</h4><ul class="bp">${l.parts.map(row).join('')}</ul>
      <p class="ui-help" >${facts ? t('Backup of {facts}', { facts }) : esc(l.name)}</p>
      <div data-for="notes"><h4>${t('The notes that are here now')}</h4><ul class="bp">${radio('notes', 'add', way === 'add', t('Stay as they are'), t('Only notes that are missing come back.'))}${radio(
        'notes',
        'replace',
        way === 'replace',
        t('Go back to the backup where they differ'),
        t('Missing notes come back, changed ones are replaced. Newer notes stay.'),
      )}${radio('notes', 'exact', way === 'exact', t('Become exactly the backup'), t('Notes the backup does not have are moved out of the notes folder too.'))}</ul></div>
      ${account}
      <p class="rst-say" data-for="settings">${icon('info')}<span>${t('The notes folder, address, port and backup plan of this server stay as they are.')}</span></p>
      ${
        lost > 0
          ? `<p class="rst-say warn">${icon('alert')}<span>${tn(
              lost,
              '{n} stored key cannot be opened here: this backup is from another server and is not locked, so the key to it is not inside. Enter it again after the restore.',
              '{n} stored keys cannot be opened here: this backup is from another server and is not locked, so the key to them is not inside. Enter them again after the restore.',
            )}</span></p>`
          : ''
      }`,
      [
        { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
        {
          label: t('Continue'),
          cls: 'primary',
          run: () => {
            const parts = [...body.querySelectorAll<HTMLInputElement>('[name=part]:checked')].map((i) => i.value as PartId);
            if (!parts.length) return toast(t('Choose what comes back'), 'warn');
            const one = (n: string): string | undefined => body.querySelector<HTMLInputElement>(`[name=${n}]:checked`)?.value;
            this.picked = { parts, notes: (one('notes') as Way) ?? 'add', keep: one('keep') !== '' };
            this.confirm();
          },
        },
      ],
    );
    const tell = (): void =>
      body.querySelectorAll<HTMLElement>('[data-for]').forEach((x) => {
        x.hidden = !body.querySelector<HTMLInputElement>(`[value=${x.dataset.for}]`)?.checked;
      });
    body.addEventListener('change', tell);
    tell();
  }

  private confirm(): void {
    const l = this.look!;
    const p = this.picked!;
    const says: Record<PartId, string> = {
      settings: p.keep || !l.account ? t('Replaced by those in the backup. You go on signing in as now.') : t('Replaced by those in the backup. You sign in as {name} afterwards.', { name: esc(l.account) }),
      mnemo: t('Its chats, models and schedules are replaced by those in the backup.'),
      notes: {
        add: t('Notes that are missing come back. The others stay as they are.'),
        replace: t('Missing notes come back, changed ones are replaced. Newer notes stay.'),
        exact: t('The notes folder becomes exactly the backup. Other notes are moved out of it.'),
      }[p.notes],
      history: t('Replaced by those in the backup.'),
    };
    const body = this.step(
      t('Restore now?'),
      `<ul class="rst-does">${p.parts.map((id) => `<li><b>${PARTS[id].name}</b>${says[id]}</li>`).join('')}</ul>
      <p>${t('Memora starts again for this. Agents are cut off for a moment, and a reply of {mnemo} that is being written stops. What is replaced is kept on the server.', { mnemo: 'Mnemo' })}</p>
      <div class="ui-fld"><label for="rsPw">${t('Your Memora password')}</label><input id="rsPw" class="ui-input" type="password" autocomplete="current-password"></div>`,
      [
        { label: t('Back'), cls: 'ghost', run: () => this.choose() },
        {
          label: t('Restore now'),
          cls: 'primary',
          run: async () => {
            const pw = body.querySelector<HTMLInputElement>('#rsPw')!;
            if (!pw.value) {
              pw.focus();
              return toast(t('Enter your Memora password'), 'warn');
            }
            try {
              const r = await apiPost<{ at: number }>(`${PATH}/start`, { id: this.id, parts: p.parts, notes: p.notes, keep_account: p.keep, current: pw.value });
              this.sure = true;
              await this.finish(r.at);
            } catch (e) {
              if (this.sure) return this.failed(e);
              toast((e as Error).message, 'err');
              pw.select();
            }
          },
        },
      ],
    );
    window.setTimeout(() => body.querySelector<HTMLInputElement>('#rsPw')?.focus(), 60);
  }

  /** Until the server is back and has said how it went. */
  private async finish(at: number): Promise<void> {
    this.busy(t('Restoring'), t('Getting the backup ready…'), t('Nothing has changed yet.'));
    // Without the shared helper: a 401 here is not the end of a session but of a restore.
    const ask = async <T>(path: string): Promise<{ status: number; data: T | null }> => {
      try {
        const r = await fetch(path, { credentials: 'same-origin', cache: 'no-store', headers: { accept: 'application/json' } });
        return { status: r.status, data: r.ok ? ((await r.json()) as T) : null };
      } catch {
        return { status: 0, data: null };
      }
    };
    for (;;) {
      const { status, data } = await ask<Job>(`${PATH}/job/${this.id}`);
      if (data?.state === 'open') {
        this.sure = false;
        return this.choose(data.error || t('The backup could not be prepared'));
      }
      if (data?.state === 'restarting' || !data) {
        if (status === 0 || data || status >= 400) break;
      }
      await wait(500);
    }
    this.busy(t('Restoring'), t('Putting it in place…'), t('Memora is starting again. Leave this page open.'));
    const from = Date.now();
    for (;;) {
      await wait(900);
      const { status, data } = await ask<Now>(PATH);
      if (status === 401) return location.replace('/login?r=' + encodeURIComponent('/settings/backups'));
      if (data?.last && data.last.at >= at) return location.reload();
      if (Date.now() - from > 60_000) {
        const more = document.querySelector<HTMLElement>('.rst [data-more]');
        if (more) more.textContent = t('It is taking a while. Many notes take minutes; if nothing happens, check the server.');
      }
    }
  }
}

export function restoreFrom(source: Source): void {
  usePartStyles();
  useStyles('restore-css', CSS);
  void new Restore(source).start();
}

/** Restore buttons in a list of backups. */
export function onRestore(e: Event, from: 'auto' | 'server'): boolean {
  const b = (e.target as HTMLElement).closest<HTMLElement>('[data-restore]');
  if (b) restoreFrom({ from, name: b.dataset.restore! });
  return !!b;
}

function askPath(): void {
  const body = el('form', 'rst');
  body.innerHTML = `<div class="ui-fld"><label for="rsP">${t('Path of the backup on the server')}</label><input id="rsP" class="ui-input" type="text" spellcheck="false" autocomplete="off" dir="ltr" placeholder="/mnt/usb/memora-backup.zip"><span class="ui-help">${t('Memora must be allowed to read it. In Docker, the path inside the container.')}</span></div>`;
  const go = (): void => {
    const input = body.querySelector<HTMLInputElement>('#rsP')!;
    const name = input.value.trim();
    if (name) restoreFrom({ from: 'path', name });
    else input.focus();
  };
  body.onsubmit = (e) => {
    e.preventDefault();
    go();
  };
  Modal.open({
    title: t('A file on the server'),
    body,
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      { label: t('Open'), cls: 'primary', run: go },
    ],
  });
}

export function wireRestore(host: HTMLElement): void {
  const card = host.querySelector<HTMLElement>('#rsCard');
  if (!card) return;
  usePartStyles();
  useStyles('restore-css', CSS);
  const how = card.querySelector<HTMLElement>('#rsHow')!;
  wireMore(how.previousElementSibling as HTMLElement, how, howHTML);
  card.querySelector<HTMLElement>('#rsPath')!.onclick = askPath;
  card.querySelector<HTMLElement>('#rsFile')!.onclick = () => {
    const input = el('input') as HTMLInputElement;
    input.type = 'file';
    input.accept = '.zip,.db,application/zip';
    input.onchange = () => {
      const file = input.files?.[0];
      if (file) restoreFrom({ from: 'file', file });
    };
    input.click();
  };
  void apiGet<Now>(PATH).then(
    ({ last }) => {
      const box = card.querySelector<HTMLElement>('#rsLast');
      if (!box || !last || last.seen) return;
      box.innerHTML = lastHTML(last);
      box.querySelector<HTMLElement>('[data-seen]')!.onclick = () => {
        box.innerHTML = '';
        void apiPost(`${PATH}/seen`).catch(() => undefined);
      };
    },
    () => undefined,
  );
}
