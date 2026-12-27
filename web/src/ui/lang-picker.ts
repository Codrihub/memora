// The language picker: a searchable drop-down of every interface language (region code, the
// name in its own words and in English), plus Auto. Settings and the welcome tour open it.

import { sift } from '../sift';
import { esc, useStyles } from '../dom';
import { LANGS, langPref, t } from '../i18n';
import { icon } from './icons';

/** What a button shows for the current choice: "ID · Bahasa Indonesia", or Auto. */
export function langButtonHTML(code = langPref()): string {
  useStyles('lang-picker-css', CSS);
  const l = LANGS.find((x) => x.code === code);
  return l
    ? `<span class="lp-btn-f">${esc(l.flag)}</span><span class="lp-btn-l">${esc(l.label)}</span>${icon('chev-down', 'i lp-btn-c')}`
    : `<span class="lp-btn-f">${icon('monitor')}</span><span class="lp-btn-l">${esc(t('Auto (this device)'))}</span>${icon('chev-down', 'i lp-btn-c')}`;
}

const isPhone = (): boolean => window.matchMedia('(max-width: 760px)').matches;

/** The list that is open now, so a second click on its button closes it (one list at a time). */
let openMenu: { anchor: HTMLElement; close: () => void } | null = null;

/** A drop-down list under `anchor`: a search box (name in its own words, English name or code)
 *  over every language and Auto. Arrow keys move, Enter picks, Escape, Tab or a click outside
 *  closes; a second click on the same button closes it too. On phones it is a bottom sheet. */
export function openLangMenu(anchor: HTMLElement, current: string, pick: (code: string) => void): void {
  useStyles('lang-picker-css', CSS);
  const was = openMenu;
  was?.close();
  if (was?.anchor === anchor) return;
  const items = [
    { code: 'auto', flag: '', label: t('Auto (this device)'), english: 'auto', rtl: false },
    ...LANGS.map((l) => ({ code: l.code, flag: l.flag, label: l.label, english: l.english, rtl: !!l.rtl })),
  ];
  const box = document.createElement('div');
  box.className = 'lm';
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-label', t('Choose a language'));
  box.innerHTML = `<label class="lm-q">${icon('search')}<input type="search" placeholder="${esc(t('Search'))}" aria-label="${esc(t('Search'))}" autocomplete="off" spellcheck="false"></label>
    <div class="lm-l" role="listbox">${items
      .map(
        (x) =>
          `<button type="button" role="option" class="lm-o" data-lang="${esc(x.code)}" aria-selected="${x.code === current}"><b>${x.flag ? esc(x.flag) : icon('monitor')}</b><span${
            x.rtl ? ' dir="rtl"' : ''
          }>${esc(x.label)}</span>${x.code !== 'auto' && x.english !== x.label ? `<small>${esc(x.english)}</small>` : ''}${x.code === current ? icon('check', 'i lm-ck') : ''}</button>`,
      )
      .join('')}<p class="lm-none" hidden>${esc(t('No matches'))}</p></div>`;
  // Shown on phones only: the sheet's backdrop, a tap on it closes the sheet.
  const scrim = document.createElement('div');
  scrim.className = 'lm-scrim';
  document.body.append(scrim, box);
  const place = (): void => {
    if (isPhone()) {
      box.removeAttribute('style');
      return;
    }
    const r = anchor.getBoundingClientRect();
    const w = Math.min(Math.max(r.width, 340), window.innerWidth - 16);
    const left = Math.min(Math.max(8, r.left), window.innerWidth - w - 8);
    const below = window.innerHeight - r.bottom - 12;
    const h = Math.min(360, Math.max(below, r.top - 12));
    box.style.width = `${w}px`;
    box.style.left = `${left}px`;
    box.style.maxHeight = `${h}px`;
    if (below >= Math.min(260, h)) {
      box.style.top = `${r.bottom + 6}px`;
      box.style.bottom = '';
    } else {
      box.style.bottom = `${window.innerHeight - r.top + 6}px`;
      box.style.top = '';
    }
  };
  place();
  const q = box.querySelector<HTMLInputElement>('input')!;
  const opts = [...box.querySelectorAll<HTMLButtonElement>('.lm-o')];
  const none = box.querySelector<HTMLElement>('.lm-none')!;
  const shown = (): HTMLButtonElement[] => opts.filter((o) => !o.hidden);
  let at = Math.max(0, opts.findIndex((o) => o.dataset.lang === current));
  const mark = (): void => {
    const list = shown();
    list.forEach((o, i) => o.classList.toggle('on', i === at));
    list[at]?.scrollIntoView({ block: 'nearest' });
  };
  const close = (): void => {
    box.remove();
    scrim.remove();
    document.removeEventListener('pointerdown', outside, true);
    window.removeEventListener('resize', place);
    window.removeEventListener('scroll', follow, true);
    anchor.setAttribute('aria-expanded', 'false');
    if (openMenu?.close === close) openMenu = null;
  };
  // The page under it may scroll (Settings); keep the list on its button.
  const follow = (e: Event): void => {
    if (box.contains(e.target as Node)) return;
    if (anchor.isConnected) place();
    else close();
  };
  const choose = (code: string): void => {
    close();
    anchor.focus();
    if (code !== current) pick(code);
  };
  const outside = (e: Event): void => {
    const hit = e.target as Node;
    if (hit !== scrim && !box.contains(hit) && !anchor.contains(hit)) close();
  };
  scrim.onclick = close;
  q.oninput = () => {
    const fits = new Set(sift(items, q.value, (x) => [x.label, x.english, x.code, x.flag].join(' ')));
    items.forEach((x, i) => (opts[i].hidden = !fits.has(x)));
    none.hidden = shown().length > 0;
    at = 0;
    mark();
  };
  box.onkeydown = (e) => {
    const list = shown();
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (list.length) at = (at + (e.key === 'ArrowDown' ? 1 : list.length - 1)) % list.length;
      mark();
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const o = list[at];
      if (o) choose(o.dataset.lang!);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      close();
      anchor.focus();
    } else if (e.key === 'Tab') {
      close();
    }
    e.stopPropagation();
  };
  box.addEventListener('click', (e) => {
    const o = (e.target as HTMLElement).closest<HTMLElement>('[data-lang]');
    if (o) choose(o.dataset.lang!);
  });
  document.addEventListener('pointerdown', outside, true);
  window.addEventListener('resize', place);
  window.addEventListener('scroll', follow, true);
  openMenu = { anchor, close };
  anchor.setAttribute('aria-expanded', 'true');
  mark();
  // On phones the list shows first; the keyboard opens when the search is tapped.
  if (isPhone()) box.tabIndex = -1;
  (isPhone() ? box : q).focus({ preventScroll: true });
}

const CSS = `
/* The button that opens it. */
.lp-btn{display:inline-flex;align-items:center;gap:10px;height:40px;max-width:100%;padding:0 12px;border:1px solid var(--line-strong);border-radius:10px;background:var(--surface-0,var(--bg));
  color:var(--fg);font:inherit;font-size:14px;cursor:pointer;min-width:0}
.lp-btn:hover{border-color:var(--fg)}
.lp-btn:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.lp-btn-f{flex:none;display:inline-grid;place-items:center;min-width:26px;font-size:12px;font-weight:700;color:var(--muted)}
.lp-btn-f .i{width:15px;height:15px}
.lp-btn-l{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.lp-btn-c{flex:none;width:14px;height:14px;color:var(--muted);margin-inline-start:auto}
/* The drop-down list. */
.lm{position:fixed;z-index:120;display:flex;flex-direction:column;min-height:0;border:1px solid var(--line-strong);border-radius:12px;background:var(--surface-1);
  box-shadow:0 1px 2px rgba(0,0,0,.08),0 18px 40px -18px rgba(0,0,0,.45);overflow:hidden;animation:lm-in .14s ease-out}
@keyframes lm-in{from{opacity:0;transform:translateY(-4px)}}
.lm-q{flex:none;display:flex;align-items:center;gap:8px;height:42px;padding:0 12px;border-bottom:1px solid var(--line)}
.lm-q .i{flex:none;width:15px;height:15px;color:var(--muted)}
.lm-q input{flex:1;min-width:0;height:100%;border:0;outline:0;background:none;box-shadow:none;padding:0;color:var(--fg);font:inherit;font-size:14px}
.lm-q input::-webkit-search-cancel-button{display:none}
.lm-l{flex:1;min-height:0;overflow:auto;overscroll-behavior:contain;padding:4px}
.lm-o{display:flex;align-items:center;gap:10px;width:100%;min-height:38px;padding:6px 10px;border:0;border-radius:8px;background:none;color:var(--fg);font:inherit;font-size:13.5px;text-align:start;cursor:pointer}
.lm-o[hidden]{display:none}
.lm-o>b{flex:none;display:inline-grid;place-items:center;min-width:24px;font:600 11px/1 var(--mono,monospace);color:var(--muted)}
.lm-o>b .i{width:14px;height:14px}
.lm-o>span{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-weight:550}
.lm-o>small{flex:none;font-size:12px;color:var(--muted)}
.lm-o:hover,.lm-o.on{background:var(--hover)}
.lm-o[aria-selected=true]>span{color:var(--fg)}
.lm-ck{flex:none;width:15px;height:15px;margin-inline-start:auto;color:var(--primary,var(--accent))}
.lm-none{margin:0;padding:14px 10px;font-size:13px;color:var(--muted)}
.lm-scrim{display:none}
/* Phone: a bottom sheet of a fixed height, so it does not jump while the search narrows the list. */
@media (max-width:760px){
  .lm-scrim{display:block;position:fixed;inset:0;z-index:119;background:var(--scrim)}
  .lm{inset:auto 0 var(--kb-h,0px);height:min(72dvh,calc(100dvh - var(--kb-h,0px) - 48px));padding-bottom:var(--safe-b);
    border-width:1px 0 0;border-radius:var(--r) var(--r) 0 0;box-shadow:none;outline:none;animation:ds-sheet var(--dur-3) var(--ease-out)}
  :root.kb-open .lm{height:calc(100dvh - var(--kb-h,0px) - 48px);padding-bottom:0}
  .lm-q{height:54px;padding-inline:16px}
  .lm-q .i{width:18px;height:18px}
  .lm-q input{font-size:16px}
  .lm-l{padding:6px}
  .lm-o{min-height:48px;font-size:15px}
  .lm-o>small{flex:0 1 auto;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:13px}
}
`;
