// What a backup is made of, how long it stays and its password: the same questions for automatic
// backups and for one made now. Nothing is picked beforehand; what was picked last time is.

import { attr, el, useStyles } from '../dom';
import { lang, t, tn } from '../i18n';
import { toast } from '../toast';
import { icon } from '../ui/icons';
import { numberPick } from '../ui/number-pick';
import { PARTS, partsNow, type Part, type PartId } from './backup-parts';
import { fmtBytes, fmtSum } from './storage';

export type KeepBy = 'count' | 'days' | 'always';

export interface Picked {
  settings: boolean;
  mnemo: boolean;
  /** The notes and files. */
  vault: boolean;
  history: boolean;
  keep_by: KeepBy;
  keep: number;
  /** Left out it stays as it is; empty means no password. */
  lock?: string;
}

const ORDER: [PartId, keyof Picked][] = [
  ['settings', 'settings'],
  ['mnemo', 'mnemo'],
  ['notes', 'vault'],
  ['history', 'history'],
];
const COUNTS = [3, 7, 14, 30, 90];
const DAYS = [7, 14, 30, 90, 365];
const LOCK_MIN = 12;

const CSS = `
.bf-h{display:flex;align-items:baseline;justify-content:space-between;gap:12px}
.bf-h button{all:unset;cursor:pointer;font-size:12.5px;font-weight:550;color:var(--muted);text-decoration:underline;text-decoration-color:var(--line-strong);text-underline-offset:3px}
.bf-h button:hover{color:var(--fg)}
.bf-h button:focus-visible{outline:2px solid var(--accent);outline-offset:2px;border-radius:4px}
.bf-sum{margin:8px 2px 0;font-size:12.5px;line-height:1.5;color:var(--muted)}
.bf-sum:empty{display:none}
.bf-in{padding:0 14px 14px 46px}
.bf-in[hidden]{display:none}
.bf-lock{display:grid;gap:8px;padding:0 14px 14px 46px}
.bf-lock[hidden]{display:none}
.bf-lock .ui-help{margin:0}
.bf-lock input.ui-input{width:100%;height:42px;margin:0}
@media (max-width:460px){.bf-in,.bf-lock{padding-inline-start:14px}}
`;

const radio = (name: string, value: string, on: boolean, title: string, text: string, inside = ''): string =>
  `<li class="pick"><label><input type="radio" name="${name}" value="${value}"${on ? ' checked' : ''}><span><b>${title}</b><small>${text}</small></span></label>${inside}</li>`;

/** How long backups stay. `one` is a single backup, which has no others to be counted with. */
export function keepField(one: boolean, was: { by: KeepBy; n: number } | null): { el: HTMLElement; read: () => { by: KeepBy; n: number } | null; onChange: (f: () => void) => void } {
  useStyles('backup-form-css', CSS);
  const box = el('ul', 'bp');
  const slot = (id: string): string => `<div class="bf-in" data-n="${id}" hidden></div>`;
  box.innerHTML = `${one ? '' : radio('keep', 'count', was?.by === 'count', t('The newest ones'), '', slot('count'))}${radio('keep', 'days', was?.by === 'days', t('For a number of days'), '', slot('days'))}${radio(
    'keep',
    'always',
    was?.by === 'always',
    one ? t('Until I delete it') : t('Until I delete them'),
    one ? t('It has no end date.') : t('None is ever deleted for you, so watch the room on the drive.'),
  )}`;
  let changed = (): void => undefined;
  const pick = (id: 'count' | 'days', usual: number[], start: number): ReturnType<typeof numberPick> => {
    const p = numberPick({
      label: id === 'count' ? t('How many') : t('How many days'),
      value: was?.by === id ? was.n : start,
      usual,
      show: (n) => (id === 'count' ? String(n) : tn(n, '{n} day', '{n} days')),
      parse: (v) => (/^\d{1,4}$/.test(v.trim()) && Number(v) > 0 ? Number(v) : null),
      onChange: () => tell(),
    });
    box.querySelector(`[data-n=${id}]`)?.append(p.el);
    return p;
  };
  const count = one ? null : pick('count', COUNTS, COUNTS[1]);
  const days = pick('days', DAYS, DAYS[2]);
  const by = (): KeepBy | undefined => box.querySelector<HTMLInputElement>('[name=keep]:checked')?.value as KeepBy | undefined;
  const say = (id: string, text: string): void => {
    const small = box.querySelector<HTMLInputElement>(`[value=${id}]`)?.parentElement?.querySelector('small');
    if (small) small.textContent = text;
  };
  const tell = (): void => {
    box.querySelectorAll<HTMLElement>('[data-n]').forEach((x) => (x.hidden = x.dataset.n !== by()));
    const c = count?.read();
    say('count', c && by() === 'count' ? (c === 1 ? t('Only the newest one stays: each new backup replaces it.') : t('The newest {n} stay. When another one is made, the oldest is deleted.', { n: c })) : t('When another one is made, the oldest is deleted.'));
    const d = days.read();
    say(
      'days',
      one
        ? d && by() === 'days'
          ? t('It is deleted on {date}.', { date: new Date(Date.now() + d * 86_400_000).toLocaleDateString(lang(), { dateStyle: 'medium' }) })
          : t('It is deleted by itself after that.')
        : t('Each one is deleted when it is that old. The newest one always stays.'),
    );
    changed();
  };
  box.addEventListener('change', tell);
  tell();
  return {
    el: box,
    read: () => {
      const k = by();
      if (!k) {
        toast(t('Choose how long to keep it'), 'warn');
        return null;
      }
      const n = k === 'always' ? 1 : (k === 'count' ? count! : days).read();
      if (!n) toast(t('Enter a number'), 'warn');
      return n ? { by: k, n } : null;
    },
    onChange: (f) => {
      changed = f;
    },
  };
}

export function backupForm(o: { one: boolean; was: Picked | null; locked: boolean; hasHistory: boolean }): { el: HTMLElement; read: () => Picked | null } {
  useStyles('backup-form-css', CSS);
  const { was } = o;
  const ids = ORDER.filter(([id]) => id !== 'history' || o.hasHistory);
  const box = el('div');
  box.style.display = 'contents';
  box.innerHTML = `<div class="ui-fld"><span class="ui-lbl bf-h">${t('What goes in')}<button type="button" data-all></button></span>
      <ul class="bp">${ids
        .map(
          ([id, key]) =>
            `<li class="pick"><label><input type="checkbox" name="${id}"${was?.[key] ? ' checked' : ''}><span><b>${PARTS[id].name}</b><small>${PARTS[id].text}</small></span><em data-size="${id}"></em></label></li>`,
        )
        .join('')}</ul><p class="bf-sum" data-sum></p></div>
    <div class="ui-fld"><span class="ui-lbl">${o.one ? t('How long to keep it') : t('How long to keep them')}</span><span data-keep></span></div>
    <div class="ui-fld"><span class="ui-lbl">${t('Password')}</span><ul class="bp">${radio('lock', '', !!was && !o.locked, t('No password'), t('Whoever gets the file can read it. The stored keys of model providers and webhooks are left out.'))}${radio(
      'lock',
      '1',
      !!was && o.locked,
      t('With a password'),
      t('Everything is encrypted, note names too. The stored keys go in, so a restore brings back all of it.'),
      `<div class="bf-lock" data-lock hidden><input class="ui-input" id="bfL" type="password" autocomplete="new-password" aria-label="${attr(t('Password of the backup'))}" placeholder="${attr(o.locked ? t('Leave empty to keep the one you have') : t('Password of the backup'))}"><input class="ui-input" id="bfL2" type="password" autocomplete="new-password" aria-label="${attr(t('Once more'))}" placeholder="${attr(t('Once more'))}"><span class="ui-help">${t('At least 12 characters; a few words are good. Memora cannot recover it, so write it down away from the backups.')}${o.one ? '' : ` ${t('Older backups keep the password they were made with.')}`}</span></div>`,
    )}</ul></div>`;
  const input = (sel: string): HTMLInputElement | null => box.querySelector<HTMLInputElement>(sel);
  const keep = keepField(o.one, was ? { by: was.keep_by, n: was.keep } : null);
  box.querySelector('[data-keep]')!.replaceWith(keep.el);
  const parts = (): HTMLInputElement[] => ids.map(([id]) => input(`[name=${id}]`)!);
  const all = box.querySelector<HTMLButtonElement>('[data-all]')!;
  let sizes: Part[] = [];
  const tell = (): void => {
    all.textContent = parts().every((x) => x.checked) ? t('Select none') : t('Select all');
    const on = sizes.filter((x) => input(`[name=${x.id}]`)?.checked);
    box.querySelector('[data-sum]')!.textContent = on.length ? t('Together {size} on the disk now. The file is packed and smaller.', { size: fmtSum(on.map((x) => x.size)) }) : '';
    box.querySelector<HTMLElement>('[data-lock]')!.hidden = !input('[name=lock][value="1"]')!.checked;
  };
  all.onclick = () => {
    const on = !parts().every((x) => x.checked);
    for (const x of parts()) x.checked = on;
    tell();
  };
  box.addEventListener('change', tell);
  tell();
  void partsNow().then(
    (got) => {
      sizes = got;
      for (const x of got) {
        const at = box.querySelector(`[data-size=${x.id}]`);
        if (at) at.textContent = fmtBytes(x.size);
      }
      tell();
    },
    () => undefined,
  );
  const miss = (what: string, at?: HTMLElement | null): null => {
    toast(what, 'warn');
    at?.focus();
    return null;
  };
  return {
    el: box,
    read: () => {
      if (!parts().some((x) => x.checked)) return miss(t('Choose what goes in'), parts()[0]);
      const k = keep.read();
      if (!k) return null;
      const locks = input('[name=lock]:checked');
      if (!locks) return miss(t('Choose with or without a password'), input('[name=lock]'));
      const lock = input('#bfL')!;
      if (locks.value && (lock.value || !o.locked)) {
        if ([...lock.value].length < LOCK_MIN) return miss(t('The password of the backups takes at least {n} characters', { n: LOCK_MIN }), lock);
        if (lock.value !== input('#bfL2')!.value) return miss(t('The two passwords are not the same'), input('#bfL2'));
      }
      const on = (id: PartId): boolean => !!input(`[name=${id}]`)?.checked;
      return {
        settings: on('settings'),
        mnemo: on('mnemo'),
        vault: on('notes'),
        history: on('history'),
        keep_by: k.by,
        keep: k.n,
        lock: locks.value ? lock.value || undefined : '',
      };
    },
  };
}

/** The line on how to keep one, and the way to change it. */
export const stayUntil = (words: string, always: boolean): string =>
  `<div class="bp-stay${always ? ' on' : ''}">${icon(always ? 'pin' : 'clock')}<span>${words}</span><button type="button" class="btn sm" data-stay>${t('Change')}</button></div>`;
