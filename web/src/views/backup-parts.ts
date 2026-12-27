// What is in a backup, in the owner's words: the same four parts wherever backups are shown, with
// their sizes, and folded away until asked for.

import { apiGet } from '../api';
import { esc, useStyles } from '../dom';
import { t, tn } from '../i18n';
import { icon } from '../ui/icons';
import { fmtBytes } from './storage';

export type PartId = 'settings' | 'mnemo' | 'notes' | 'history';
export interface Part {
  id: PartId;
  size: number;
  files?: number;
  /** Of the notes folder: its notes and its images. The rest is the Trash and Memora's own. */
  notes?: { files: number; size: number };
  images?: { files: number; size: number };
}

export const PARTS: Record<PartId, { name: string; text: string }> = {
  settings: { name: t('Settings and agents'), text: t('Your account, agents and their keys, access rules, pins, server settings and the activity log.') },
  mnemo: { name: 'Mnemo', text: t('Its chats, what it knows about you, models and providers, schedules, webhooks and approvals.') },
  notes: { name: t('Notes and files'), text: t('Every note, board and picture in the notes folder, as plain files you can open without Memora.') },
  history: { name: t('Earlier versions of notes'), text: t('How each note was before, so you can go back to it. It can be the largest part.') },
};

/** The parts as they would go into a backup made now. */
export const partsNow = (): Promise<Part[]> => apiGet<{ parts: Part[] }>('/api/backups/parts').then((r) => r.parts);
/** What one of the automatic backups holds. */
export const partsOf = (name: string): Promise<{ parts: Part[]; locked?: boolean }> => apiGet(`/api/backups/auto/holds?name=${encodeURIComponent(name)}`);

export const PARTS_CSS = `
.bp{list-style:none;margin:0;padding:0;border:1px solid var(--line);border-radius:12px;overflow:hidden}
.bp>li,.bp>li>label{display:grid;grid-template-columns:20px minmax(0,1fr) auto;gap:0 12px;align-items:start}
.bp>li{padding:12px 14px}
.bp>li.pick{display:block;padding:0}
.bp>li>label{padding:12px 14px;cursor:pointer}
.bp>li>label:has(input:disabled){cursor:default}
.bp>li>label:not(:has(input:disabled)):hover{background:var(--hover)}
.bp>li+li{border-top:1px solid var(--line)}
.bp input{width:18px;height:18px;margin:1px 0 0;accent-color:var(--accent)}
.bp input:disabled{opacity:.55}
.bp .i{width:17px;height:17px;margin-top:2px;color:var(--accent)}
.bp .no .i{color:var(--muted)}
.bp b{display:block;font-size:14px;font-weight:560;line-height:1.45;color:var(--fg)}
.bp .no b{color:var(--text-2,var(--fg))}
.bp small{display:block;margin-top:2px;font-size:12.5px;line-height:1.5;color:var(--muted)}
.bp em{font-style:normal;font-size:12.5px;line-height:1.65;text-align:end;color:var(--muted);font-variant-numeric:tabular-nums;white-space:nowrap}
.bp em i{display:block;font-style:normal}
.bp-more{display:block;width:100%;border-top:1px solid var(--line)}
.bp-more>button{display:flex;align-items:center;gap:8px;width:100%;padding:13px 24px;border:0;background:none;font:inherit;font-size:13.5px;font-weight:550;color:var(--fg);text-align:start;cursor:pointer}
.bp-more>button:hover{background:var(--hover)}
.bp-more>button:focus-visible,.bp-row:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.bp-chev{flex:none;width:16px;height:16px;color:var(--muted);transition:transform .18s ease}
[aria-expanded=true]>.bp-chev{transform:rotate(90deg)}
.bp-in{padding:14px 24px 20px}
.bp-more>button[aria-expanded=true]{border-bottom:1px solid var(--line)}
.bp-in[hidden]{display:none}
.bp-in p{margin:0;font-size:13px;line-height:1.55;color:var(--muted)}
.bp-in .bp+p{margin-top:10px;overflow-wrap:anywhere}
.bp-stay{display:flex;align-items:center;gap:10px;margin:0 0 12px;padding:10px 12px;border-radius:12px;background:var(--surface-2);font-size:13px;line-height:1.5;color:var(--text-2,var(--fg))}
.bp-stay>.i{flex:none;width:17px;height:17px;color:var(--muted)}
.bp-stay.on>.i{color:var(--accent)}
.bp-stay>span{flex:1;min-width:0}
.bp-stay>.btn{flex:none}
.bp-pin{display:inline-flex;vertical-align:-3px;margin-inline-start:8px;color:var(--accent)}
.bp-pin .i{width:15px;height:15px}
@media (max-width:460px){.bp-stay{flex-wrap:wrap}.bp-stay>span{flex-basis:calc(100% - 30px)}.bp-stay>.btn{margin-inline-start:27px}}
.bp-list{list-style:none;margin:0;padding:0}
.bp-list>li{display:grid;grid-template-columns:minmax(0,1fr) auto;align-items:center;border-top:1px solid var(--line)}
.bp-row{display:flex;align-items:center;gap:10px;min-width:0;padding:14px 12px 14px 24px;border:0;background:none;font:inherit;text-align:start;color:inherit;cursor:pointer}
.bp-row:hover b{text-decoration:underline;text-decoration-color:var(--line-strong);text-underline-offset:3px}
.bp-row>span{min-width:0}
.bp-row b{display:block;font-size:14px;font-weight:550;color:var(--fg);overflow-wrap:anywhere}
.bp-row small{display:block;margin-top:2px;font-size:12.5px;color:var(--muted)}
.bp-acts{display:flex;align-items:center;gap:6px;padding-inline-end:24px}
.bp-list>li>.bp-in{grid-column:1/-1;padding-top:2px}
.bp-foot{display:flex;flex-wrap:wrap;justify-content:flex-end;gap:10px;padding:16px 24px;border-top:1px solid var(--line)}
@container stm (max-width:560px){
  .bp-more>button{padding-inline:16px}
  .bp-in{padding-inline:16px}
  .bp-row{padding-inline-start:16px}
  .bp-acts{padding-inline-end:12px}
  .bp-foot{padding:14px 16px}
  .bp-foot .btn{flex:1 1 auto;justify-content:center}
}
@media (prefers-reduced-motion:reduce){.bp-chev{transition:none}}
`;

/** Size and, for notes, how many files. */
const weight = (p: Part): string => `<em>${fmtBytes(p.size)}${p.id === 'notes' && p.files ? `<i>${tn(p.files, '{n} file', '{n} files', { n: p.files.toLocaleString() })}</i>` : ''}</em>`;

/** What the notes folder is made of, in sizes that add up to the one beside it. */
function madeOf(p: Part): string {
  if (!p.notes || !p.images) return '';
  // From the sizes as they are shown, so all three add up.
  const seen = (n: number): number => (p.size < 1048576 ? n : Math.round((n / 1048576) * 10) * 104857.6);
  const rest = seen(p.size) - seen(p.notes.size) - seen(p.images.size);
  const line = [
    `${tn(p.notes.files, '{n} note', '{n} notes', { n: p.notes.files.toLocaleString() })} ${fmtBytes(p.notes.size)}`,
    p.images.files ? `${tn(p.images.files, '{n} image', '{n} images', { n: p.images.files.toLocaleString() })} ${fmtBytes(p.images.size)}` : '',
    rest > 0 ? t('the Trash, the log of changes and other files {size}', { size: fmtBytes(rest) }) : '',
  ];
  return `<small>${line.filter(Boolean).join(' · ')}</small>`;
}

/** The parts of one backup; `without` names those it does not hold. */
export function partsHTML(parts: Part[], without: PartId[] = []): string {
  const row = (id: PartId, end: string, no = false, more = ''): string =>
    `<li${no ? ' class="no"' : ''}>${icon(no ? 'close' : 'check')}<span><b>${PARTS[id].name}</b><small>${PARTS[id].text}</small>${more}</span>${end}</li>`;
  return `<ul class="bp">${parts.map((p) => row(p.id, weight(p), false, madeOf(p))).join('')}${without.map((id) => row(id, `<em>${t('Not in it')}</em>`, true)).join('')}</ul>`;
}

/** How long a backup stays, and the way to keep it for good. */
export const stayHTML = (words: string, pinned: boolean): string =>
  `<div class="bp-stay${pinned ? ' on' : ''}">${icon(pinned ? 'pin' : 'clock')}<span>${words}</span><button type="button" class="btn sm" data-pin="${pinned ? '' : '1'}">${pinned ? t('Stop keeping it') : t('Always keep')}</button></div>`;
/** What a backup kept for good says. */
export const forGood = (): string => t('Always kept. It has no end date: nothing deletes it but you.');

/** A line that unfolds `inner`, or what `fill` finds the first time it is opened. */
export const moreHTML = (id: string, label: string): string =>
  `<div class="bp-more"><button type="button" aria-expanded="false" aria-controls="${id}">${icon('chev-right', 'i bp-chev')}<span>${label}</span></button><div class="bp-in" id="${id}" hidden></div></div>`;

/** Beside the date of a backup kept for good. */
export const pinHTML = (on?: boolean): string => (on ? `<span class="bp-pin" title="${t('Always kept')}">${icon('pin')}</span>` : '');

/** Wire a button that unfolds the box it controls; `fill` gives its content when first opened. */
export function wireMore(b: HTMLElement, box: HTMLElement, fill: () => string | Promise<string>): void {
  let drawn = false;
  b.onclick = async () => {
    const open = b.getAttribute('aria-expanded') !== 'true';
    b.setAttribute('aria-expanded', String(open));
    box.hidden = !open;
    if (!open || drawn) return;
    drawn = true;
    const got = fill();
    if (typeof got === 'string') return void (box.innerHTML = got);
    box.innerHTML = `<p>${t('Loading…')}</p>`;
    try {
      box.innerHTML = await got;
    } catch (e) {
      drawn = false;
      box.innerHTML = `<p>${esc((e as Error).message)}</p>`;
    }
  };
}

export const usePartStyles = (): void => useStyles('backup-parts-css', PARTS_CSS);
