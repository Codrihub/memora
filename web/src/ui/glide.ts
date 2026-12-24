// Changes of layout that glide: the browser takes a picture before and after and moves between the
// two, so text wraps once instead of on every frame. Without support for it, or with reduced
// motion, the change simply happens.

import { useStyles } from '../dom';

const MS = 320;
const EASE = 'cubic-bezier(.2,.8,.2,1)';

/** What floats over the page keeps its place above the moving parts. */
const FLOATING: [string, string][] = [
  ['.vx-pop,.vx-sheet', 'gl-pop'],
  ['.mnf-dock', 'gl-mnemo'],
  ['.totop', 'gl-top'],
  ['.mpr', 'gl-promo'],
  ['#toasts', 'gl-toasts'],
  ['#tabbar', 'gl-tabs'],
];
/** Bare text beside the page: it fades in place instead of crossing it. */
const TEXT = ['gl-text', 'gl-facts'];

const CSS = `
::view-transition-group(*){animation-duration:${MS}ms;animation-timing-function:${EASE}}
${['root', ...FLOATING.map((f) => f[1])].map((n) => `::view-transition-old(${n}){display:none}\n::view-transition-new(${n}){animation:none}`).join('\n')}
${TEXT.map(
  (n) => `::view-transition-group(${n}){animation:none}
::view-transition-old(${n}):not(:only-child){display:none}
::view-transition-new(${n}){animation:gl-show ${MS}ms ease-out both}
::view-transition-old(${n}):only-child{animation:gl-out ${MS / 2}ms linear both}
:root[data-gl=swipe]::view-transition-new(${n}):not(:only-child){animation:none}`,
).join('\n')}
::view-transition-image-pair(*){overflow:clip}
::view-transition-old(gl-page),::view-transition-new(gl-page){width:100%;height:100%;object-fit:none;object-position:0 0;mix-blend-mode:normal}
/* The old text is gone before the new one shows, over the page's own colour: never both at once. */
::view-transition-group(gl-page){background:var(--gl-page);border-radius:var(--gl-round)}
::view-transition-image-pair(gl-page){border-radius:inherit}
::view-transition-old(gl-page){animation:gl-out ${Math.round(MS * 0.28)}ms linear both}
::view-transition-new(gl-page){animation:gl-show ${Math.round(MS * 0.62)}ms ease-out ${Math.round(MS * 0.22)}ms both}
/* Swiping: one page pushes the other out of the frame. */
:root[data-gl=swipe]::view-transition-old(gl-page){animation:gl-away ${MS}ms ${EASE} both}
:root[data-gl=swipe]::view-transition-new(gl-page){animation:gl-in ${MS}ms ${EASE} both}
::view-transition-new(gl-side):only-child{animation:gl-in ${MS}ms ${EASE} both,gl-show ${MS}ms linear both}
::view-transition-old(gl-side):only-child{animation:gl-in ${Math.round(MS * 0.75)}ms cubic-bezier(.4,0,.2,1) reverse both,gl-out ${Math.round(MS * 0.75)}ms linear both}
@keyframes gl-out{to{opacity:0}}
@keyframes gl-show{from{opacity:0}}
@keyframes gl-in{from{transform:translateX(calc(var(--gl-from,1)*100%))}to{transform:none}}
@keyframes gl-away{to{transform:translateX(calc(var(--gl-from,1)*-100%))}}
`;

let running: ViewTransition | null = null;
/** The parts named for the glide at work. */
let named: HTMLElement[] = [];

function end(): void {
  running = null;
  named.forEach((el) => (el.style.viewTransitionName = ''));
  named = [];
}

function move(kind: 'glide' | 'swipe', change: () => void, page: HTMLElement, from: 'left' | 'right', more: [HTMLElement | null, string][]): void {
  if (!document.startViewTransition || window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
    change();
    return;
  }
  useStyles('glide-css', CSS);
  running?.skipTransition();
  end();
  const seen = (sel: string): HTMLElement | null => [...document.querySelectorAll<HTMLElement>(sel)].find((el) => el.offsetWidth > 0) ?? null;
  const parts: [HTMLElement | null, string][] = [[page, 'gl-page'], ...more, [seen('.vx-facts'), 'gl-facts'], ...FLOATING.map(([sel, n]): [HTMLElement | null, string] => [seen(sel), n])];
  for (const [el, n] of parts) {
    if (!el) continue;
    el.style.viewTransitionName = n;
    named.push(el);
  }
  const root = document.documentElement;
  const look = getComputedStyle(page);
  root.dataset.gl = kind;
  root.style.setProperty('--gl-from', from === 'left' ? '-1' : '1');
  root.style.setProperty('--gl-page', look.backgroundColor);
  root.style.setProperty('--gl-round', look.borderRadius);
  const vt = document.startViewTransition(change);
  running = vt;
  // A skipped picture (a hidden tab, a newer glide) is not an error: the change was made.
  vt.ready.catch(() => undefined);
  void vt.finished
    .catch(() => undefined)
    .then(() => {
      if (running === vt) end();
    });
}

/** Run `change` while `page` makes room for `side`, which comes from (or leaves to) `from`; `card`
 *  is false for bare text without a panel around it. */
export function glide(change: () => void, page: HTMLElement, side: HTMLElement, from: 'left' | 'right', card: boolean): void {
  move('glide', change, page, from, [[side, card ? 'gl-side' : 'gl-text']]);
}

/** Run `change`, which puts something else in `page`: the new comes in from `from` and pushes the
 *  old out. `side` stays where it is. */
export function swipe(change: () => void, page: HTMLElement, side: HTMLElement | null, from: 'left' | 'right'): void {
  move('swipe', change, page, from, [[side, 'gl-text']]);
}
