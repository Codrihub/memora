// Settings, Backups: automatic backups. One file with everything, on a schedule, in a folder on
// the server the owner picks.

import { apiGet, apiPost } from '../api';
import { on } from '../bus';
import { attr, el, esc, useStyles } from '../dom';
import { t, tn } from '../i18n';
import { ts } from '../i18n/server';
import { Modal } from '../modal';
import { toast } from '../toast';
import { switchHTML, useControlStyles } from '../control/ui';
import { CARDS_CSS, fact } from '../ui/cards';
import { useFormStyles } from '../ui/forms';
import { icon } from '../ui/icons';
import { cadenceWords, myZone, runTime, whenHTML, wireWhen, type Cadence } from '../ui/when';
import { backupForm, type KeepBy, type Picked } from './backup-form';
import { forGood, moreHTML, partsHTML, partsNow, partsOf, pinHTML, stayHTML, usePartStyles, wireMore, type PartId } from './backup-parts';
import { actsHTML, askPassword, onActs } from './backups';
import { endHTML, onRestore } from './restore';
import { fmtBytes, fmtSum } from './storage';

interface Plan {
  enabled: boolean;
  folder: string;
  cadence: Cadence;
  keep_by: KeepBy;
  keep: number;
  settings: boolean;
  mnemo: boolean;
  vault: boolean;
  history: boolean;
  next_run: number | null;
  last: { at: number; ok: boolean; file: string; size: number; error: string; warnings: string[] } | null;
}

interface View {
  plan: Plan | null;
  running: boolean;
  /** New backups are encrypted with a password of their own. */
  locked?: boolean;
  has_history: boolean;
  /** Where the file is that opens the stored keys; it is in no backup. */
  key_seal?: string;
  connected?: boolean;
  same_disk?: boolean;
  files?: { name: string; size: number; at: number; pinned?: boolean; until?: number | null }[];
}

const PATH = '/api/backups/auto';
let view: View | null = null;

/** Files shown before "Show more". */
const SHOWN = 5;
let allFiles = false;

const CSS = `
#sAuto{margin-bottom:16px}
.ab-h{display:flex;align-items:flex-start;justify-content:space-between;gap:20px}
.ab-h>div{min-width:0}
.ab-h .cc-sw{flex:none;margin-top:2px}
.ab-f3{padding:4px 24px 20px}
.mp-facts.ab-f3{grid-template-columns:repeat(3,minmax(0,1fr));gap:20px 24px}
.mp-facts.ab-f3>span:last-child{grid-column:span 2}
.ab-f3 b{white-space:normal;overflow-wrap:anywhere;text-wrap:balance}
.ab-say{display:flex;gap:10px;margin:0 24px 14px;font-size:13px;line-height:1.55;color:var(--text-2,var(--fg))}
.ab-say .i{flex:none;width:17px;height:17px;margin-top:1px;color:var(--muted)}
.ab-say.warn .i{color:var(--warn,#d97706)}
.ab-say code{overflow-wrap:anywhere}
.ab-more{margin:0;padding:12px 24px 16px;border-top:1px solid var(--line)}
.modal:has(#abF){max-width:580px}
.ab-pw{padding-top:18px;border-top:1px solid var(--line)}
.ab-pw .ui-help{display:block;margin-top:6px}
@container stm (max-width:560px){.mp-facts.ab-f3{grid-template-columns:repeat(2,minmax(0,1fr));padding:4px 16px 16px}.ab-say{margin-inline:16px}.ab-more{padding:12px 16px 14px}}
`;

export const autoBackupHTML = (): string => `<div id="sAuto"><div class="st-card"><div class="st-ch"><h3>${t('Automatic backups')}</h3><p>${t('Loading…')}</p></div></div></div>`;

/** A path that breaks after a slash, not inside a name. */
const pathHTML = (path: string): string => `<bdi dir="ltr">${esc(path).replace(/\//g, '/<wbr>')}</bdi>`;

const say = (kind: 'warn' | 'info', html: string): string => `<p class="ab-say ${kind}">${icon(kind === 'warn' ? 'alert' : 'info')}<span>${html}</span></p>`;

function filesHTML(p: Plan, files: NonNullable<View['files']>): string {
  if (!files.length) return '';
  const left = files.length - SHOWN;
  return `<div class="st-card"><div class="st-ch"><h3>${t('Backups in {folder}', { folder: pathHTML(p.folder) })}</h3><p>${t('Open one to see what is in it.')}</p></div>
    <ul class="bp-list">${(allFiles ? files : files.slice(0, SHOWN))
      .map(
        (f, i) =>
          `<li><button type="button" class="bp-row" data-file="${attr(f.name)}" aria-expanded="false" aria-controls="abIn${i}">${icon('chev-right', 'i bp-chev')}<span><b>${esc(runTime(f.at))}${pinHTML(f.pinned)}</b><small>${fmtBytes(f.size)}</small></span></button>${actsHTML(f.name, runTime(f.at))}<div class="bp-in" id="abIn${i}" hidden></div></li>`,
      )
      .join('')}</ul>${left > 0 && !allFiles ? `<p class="ab-more"><button type="button" class="btn sm" data-more>${t('Show {n} more', { n: left })}</button></p>` : ''}</div>`;
}

/** Which parts a plan leaves out, of those there are. */
const leftOut = (p: Plan | null): PartId[] =>
  p ? ([p.settings ? '' : 'settings', p.mnemo ? '' : 'mnemo', p.vault ? '' : 'notes', view?.has_history && !p.history ? 'history' : ''].filter(Boolean) as PartId[]) : [];

/** How many there are, and which stay. */
function keptHTML(p: Plan, n: number): string {
  if (p.keep_by === 'days') return `${n} · ${tn(p.keep, 'each for {n} day', 'each for {n} days')}`;
  return p.keep_by === 'always' ? `${n} · ${t('all of them')}` : t('{n} of {max}', { n, max: p.keep });
}

function paint(host: HTMLElement): void {
  if (!view) return;
  const p = view.plan;
  const intro = `<p>${t('One file, saved by itself to a folder you choose. You decide what goes in, when, and how long it stays. Pick a folder on another drive: if this disk breaks, the backup survives.')}</p>`;
  if (!p) {
    host.innerHTML = `<div class="st-card"><div class="st-ch"><h3>${t('Automatic backups')}</h3>${intro}</div>${moreHTML('abWhat', t('What can go in'))}<div class="bp-foot"><button type="button" class="btn primary" data-set>${t('Set it up')}</button></div></div>`;
  } else {
    const last = p.last;
    const files = view.files || [];
    const notes = [
      view.connected === false ? say('warn', t('The folder is not there right now. Is the drive connected?')) : last && !last.ok ? say('warn', t('The last one failed: {why}', { why: esc(ts(last.error)) })) : '',
      ...(last?.ok ? last.warnings.map((w) => say('warn', esc(ts(w)))) : []),
      view.same_disk ? say('warn', t('This folder is on the same disk as your notes. If that disk breaks, both are gone.')) : '',
      view.locked ? say('info', t('New backups are locked with their password. Keep it somewhere safe: without it nobody can open them, not even Memora.')) : view.key_seal ? say('info', t('Keep a copy of {file} somewhere apart from these backups. Without it, you enter the keys of your model providers and webhooks again after a restore.', { file: `<code>${pathHTML(view.key_seal)}</code>` })) : '',
    ];
    host.innerHTML = `<div class="st-card"><div class="st-ch ab-h"><div><h3>${t('Automatic backups')}</h3><p>${esc(cadenceWords(p.cadence))}</p></div>${switchHTML('abOn', p.enabled, t('Back up automatically'))}</div>
      <div class="mp-facts ab-f3">${fact(t('Next'), p.enabled && p.next_run ? esc(runTime(p.next_run)) : t('Off'))}${fact(t('Last'), view.running ? t('Backing up…') : last ? (last.ok ? esc(runTime(last.at)) : `<i class="mp-warn">${t('Failed')}</i> ${esc(runTime(last.at))}`) : t('None yet'))}${fact(t('Kept'), keptHTML(p, files.length))}${fact(t('Size of the newest'), files[0] ? fmtBytes(files[0].size) : '-')}${fact(t('Folder'), pathHTML(p.folder))}</div>
      ${notes.join('')}
      ${moreHTML('abWhat', t('What goes in'))}
      <div class="bp-foot"><button type="button" class="btn" data-set>${t('Edit')}</button><button type="button" class="btn primary" data-run${view.running ? ' disabled' : ''}>${view.running ? t('Backing up…') : t('Run now')}</button></div></div>${filesHTML(p, files)}`;
    host.querySelector<HTMLElement>('#abOn')!.onclick = () => turn(host, p);
    const more = host.querySelector<HTMLElement>('[data-more]');
    if (more)
      more.onclick = () => {
        allFiles = true;
        paint(host);
      };
  }
  host.querySelector<HTMLElement>('[data-set]')!.onclick = () => dialog(host);
  const box = host.querySelector<HTMLElement>('#abWhat')!;
  wireMore(box.previousElementSibling as HTMLElement, box, () =>
    partsNow().then((all) => {
      const no = leftOut(p);
      const goes = all.filter((x) => !no.includes(x.id));
      return `${partsHTML(goes, no)}<p>${t('Together {size} on the disk now. The file is packed and smaller.', { size: fmtSum(goes.map((x) => x.size)) })}</p>`;
    }),
  );
  host.querySelectorAll<HTMLElement>('[data-file]').forEach((b) => {
    const f = view!.files!.find((x) => x.name === b.dataset.file)!;
    const inside = b.closest('li')!.querySelector<HTMLElement>('.bp-in')!;
    const words = f.pinned || p?.keep_by === 'always' ? forGood() : f.until ? t('Kept until about {when}. Then a newer one takes its place.', { when: esc(runTime(f.until)) }) : t('Kept as it is while automatic backups are off.');
    inside.onclick = (e) => {
      if (onRestore(e, 'auto')) return;
      const pin = (e.target as HTMLElement).closest<HTMLButtonElement>('[data-pin]');
      if (!pin) return;
      pin.disabled = true;
      void apiPost<View>(`${PATH}/keep`, { name: f.name, on: !!pin.dataset.pin }).then(
        (v) => {
          view = v;
          paint(host);
          host.querySelector<HTMLElement>(`[data-file="${f.name}"]`)?.click();
        },
        (err: Error) => {
          pin.disabled = false;
          toast(err.message, 'err');
        },
      );
    };
    wireMore(b, inside, () => partsOf(f.name).then(({ parts, locked }) => {
        const no = (['settings', 'mnemo', 'notes', 'history'] as PartId[]).filter((id) => !parts.some((x) => x.id === id));
        return `${p?.keep_by === 'always' ? `<p class="bp-stay on">${icon('pin')}<span>${words}</span></p>` : stayHTML(words, !!f.pinned)}${partsHTML(parts, no)}${locked ? `<p>${t('Locked: opening it takes its password. Sizes are before packing.')}</p>` : ''}${endHTML(f.name)}`;
      }));
  });
  host.querySelector<HTMLElement>('.bp-list')?.addEventListener('click', (e) =>
    onActs(e, `${PATH}/delete`, (v: View) => {
      view = v;
      paint(host);
    }),
  );
  const run = host.querySelector<HTMLButtonElement>('[data-run]');
  if (run)
    run.onclick = async () => {
      run.disabled = true;
      try {
        await apiPost(`${PATH}/run`);
      } catch (e) {
        toast((e as Error).message, 'err');
      }
      await load(host);
    };
}

/** On or off, with the password: it decides where every note is copied to. */
function turn(host: HTMLElement, p: Plan): void {
  askPassword<View>({
    title: p.enabled ? t('Turn off') : t('Turn on'),
    text: p.enabled ? t('Off: nothing runs by itself. The backups that are there stay.') : view?.locked ? t('New backups are locked with their password. Keep it somewhere safe: without it nobody can open them, not even Memora.') : t('The file is not encrypted: whoever can open the folder can read your notes.'),
    action: p.enabled ? t('Turn off') : t('Turn on'),
    run: (current) => apiPost<View>(PATH, { current, enabled: !p.enabled, folder: p.folder }),
    fallback: t('The backup failed'),
    onDone: (v) => {
      view = v;
      paint(host);
    },
  });
}

async function load(host: HTMLElement): Promise<void> {
  try {
    view = await apiGet<View>(PATH);
    paint(host);
  } catch (e) {
    host.innerHTML = `<div class="st-card"><div class="st-ch"><h3>${t('Automatic backups')}</h3><p>${esc((e as Error).message)}</p></div></div>`;
  }
}

function dialog(host: HTMLElement): void {
  const p = view?.plan;
  const body = el('form', 'mp-form');
  body.setAttribute('novalidate', '');
  body.innerHTML = `<div class="ui-fld"><label for="abF">${t('Folder on the server')}</label><input id="abF" class="ui-input" type="text" spellcheck="false" autocomplete="off" dir="ltr" value="${attr(p?.folder || '')}" placeholder="/mnt/backup/memora"><span class="ui-help">${t('It has to exist and Memora must be allowed to write there. In Docker, mount it into the container first.')}</span></div>
    <div class="ui-fld"><span class="ui-lbl">${t('When')}</span>${whenHTML(p?.cadence || { every: 'day', days: [], at: 180, tz: myZone() })}</div>
    <span data-form></span>
    <div class="ui-fld ab-pw"><label for="abP">${t('Your Memora password')}</label><input id="abP" class="ui-input" type="password" autocomplete="current-password"><span class="ui-help">${t('Asked for because this decides where your notes are copied to.')}</span></div>`;
  const input = (sel: string): HTMLInputElement => body.querySelector<HTMLInputElement>(sel)!;
  const form = backupForm({ one: false, was: p ? (p as Picked) : null, locked: !!view?.locked, hasHistory: !!view?.has_history });
  body.querySelector('[data-form]')!.replaceWith(form.el);
  const when = wireWhen(body);
  const save = async (): Promise<void> => {
    const folder = input('#abF').value.trim();
    if (!folder) {
      toast(t('Enter the folder'), 'warn');
      return input('#abF').focus();
    }
    const cadence = when.read();
    const picked = cadence && form.read();
    if (!picked) return;
    const current = input('#abP').value;
    if (!current) {
      toast(t('Enter your Memora password'), 'warn');
      return input('#abP').focus();
    }
    try {
      view = await apiPost<View>(PATH, { ...picked, current, cadence, folder, enabled: p?.enabled ?? true });
      Modal.close();
      toast(t('Saved'), 'ok');
      paint(host);
    } catch (e) {
      toast((e as Error).message, 'err', 8000);
    }
  };
  body.onsubmit = (e) => {
    e.preventDefault();
    void save();
  };
  Modal.open({
    title: t('Automatic backups'),
    body,
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      { label: t('Save'), cls: 'primary', run: save },
    ],
  });
}

export function wireAutoBackup(section: HTMLElement): void {
  const host = section.querySelector<HTMLElement>('#sAuto');
  if (!host) return;
  useControlStyles();
  useStyles('cards-css', CARDS_CSS);
  usePartStyles();
  useStyles('autobackup-css', CSS);
  useFormStyles();
  void load(host);
  const off = on('automation', (what) => {
    if (!host.isConnected) off();
    else if (what === 'auto_backup') void load(host);
  });
}
