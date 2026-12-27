// Needs you (/overview/needs): everything that waits for the owner, a line each, and under it what
// was put off, to bring back one by one. The Overview (home.ts) finds the items and shows the first.

import { $, attr, esc, useStyles } from '../dom';
import { systemHeader, useControlStyles } from '../control/ui';
import { hooks } from '../hooks';
import { t } from '../i18n';
import { icon } from '../ui/icons';
import { ROWS_CSS } from '../ui/rows';

export interface NeedRow {
  id: string;
  label: string;
  /** Trusted markup. */
  html: string;
  /** The same in plain words, for the buttons' names. */
  text: string;
  action: string;
  run: () => void;
}

export function renderNeedsShell(): void {
  useControlStyles();
  useStyles('rows-css', ROWS_CSS);
  useStyles('needs-page-css', CSS);
  const host = $('#view-needs');
  if (host.querySelector('#nyBody')) return;
  host.innerHTML = `<div class="cc ml-page"><a class="ml-back" href="/overview">${icon('chev-left')}${t('Overview')}</a>${systemHeader('needs', t('Needs you'), t('Things only you can decide'))}<div id="nyBody"><p class="ml-none">${t('Loading…')}</p></div></div>`;
  host.querySelector<HTMLAnchorElement>('.ml-back')!.onclick = (e) => {
    if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    hooks.go('home');
  };
}

let painted = '';

export function paintNeedsPage(list: NeedRow[], off: NeedRow[], later: (id: string) => void, back: (id: string) => void): void {
  const box = document.getElementById('nyBody');
  if (!box) return;
  const row = (x: NeedRow, first: boolean, put: boolean): string => `<li class="ml-r ny-r${put ? ' off' : ''}" data-id="${attr(x.id)}">
      <span class="ml-t"><b>${esc(x.label)}</b><span class="ny-x">${x.html}</span></span>
      <span class="ml-acts">${
        put
          ? `<button type="button" class="btn sm" data-back aria-label="${attr(`${t('Show again')}: ${x.text}`)}">${t('Show again')}</button>`
          : `<button type="button" class="btn sm ghost" data-later aria-label="${attr(t('Dismiss: {what}', { what: x.text }))}">${t('Later')}</button><button type="button" class="btn sm${first ? ' primary' : ''}" data-go>${esc(x.action)}</button>`
      }</span></li>`;
  const html = `${list.length ? `<ul class="ml">${list.map((x, i) => row(x, i === 0, false)).join('')}</ul>` : `<p class="ml-none">${t('Nothing needs you right now.')}</p>`}${
    off.length ? `<header class="ml-g"><h2>${t('{n} dismissed', { n: off.length })}</h2></header><ul class="ml">${off.map((x) => row(x, false, true)).join('')}</ul>` : ''
  }`;
  // Drawn on every action of an agent: the same list stays, with its focus.
  if (html === painted && box.dataset.drawn) return;
  painted = html;
  box.dataset.drawn = '1';
  box.innerHTML = html;
  box.onclick = (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('button');
    const id = b?.closest<HTMLElement>('[data-id]')?.dataset.id;
    if (!b || !id) return;
    if (b.hasAttribute('data-later')) later(id);
    else if (b.hasAttribute('data-back')) back(id);
    else list.find((x) => x.id === id)?.run();
  };
}

const CSS = `
.ny-r{grid-template-columns:minmax(0,1fr) auto;gap:14px 24px;padding:18px 20px}
.ny-x{font-size:13.5px;line-height:1.55;color:var(--muted);overflow-wrap:anywhere}
.ny-x b{font-size:inherit;font-weight:600;color:var(--fg)}
.ny-x small{display:block;margin-top:2px}
.ny-r.off .ml-t{opacity:.65}
.ny-r .btn.sm{height:36px;padding:0 14px}
@media (max-width:760px){
  .ny-r{grid-template-columns:minmax(0,1fr);padding:16px}
  .ny-r .btn.sm{flex:1 1 0;height:44px}
}
`;
