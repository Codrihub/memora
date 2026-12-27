// On phones row buttons sit at the right edge, so the button is centred and shown only while scrolling up.

import { t } from '../i18n';
import { useStyles } from '../dom';
import { state } from '../state';
import { onNavigate } from '../router';

const SHOW_AT = 480;
const PHONE_LINGER = 2200;

const CSS = `
/* Solid, so nothing shows through; the ring tells how far down the page is. */
.totop{position:absolute;right:24px;bottom:calc(24px + var(--toasts-h,0px));z-index:30;width:44px;height:44px;display:grid;place-items:center;padding:0;border:0;border-radius:50%;
  --tt-bg:#1f1f1d;--tt-ring:rgba(255,255,255,.16);--tt-sh:0 8px 22px -8px rgba(0,0,0,.75);
  background:var(--tt-bg);color:var(--fg);box-shadow:var(--tt-sh);cursor:pointer;
  opacity:0;visibility:hidden;transform:translateY(12px) scale(.92);pointer-events:none;
  transition:opacity .2s var(--ease),transform .24s var(--ease-out),bottom .24s var(--ease-out),visibility 0s linear .24s,background .15s,color .15s}
:root[data-theme=light] .totop{--tt-bg:#fff;--tt-ring:rgba(15,23,42,.13);--tt-sh:0 8px 22px -10px rgba(15,23,42,.38)}
#app:has(.view:not(.hidden) .page-bar) .totop{display:none}
.totop.on{opacity:1;visibility:visible;transform:none;pointer-events:auto;
  transition:opacity .2s var(--ease),transform .24s var(--ease-out),visibility 0s,background .15s,color .15s}
.totop svg{grid-area:1/1}
.totop .tt-r{width:44px;height:44px;fill:none;stroke-width:2;transform:rotate(-90deg)}
.totop .tt-r circle{stroke:var(--tt-ring)}
.totop .tt-r circle+circle{stroke:var(--primary);stroke-linecap:round;stroke-dasharray:var(--p,0) 1}
.totop .tt-a{width:18px;height:18px;transition:transform .2s var(--ease-out)}
@media (hover:hover){
  .totop:hover{background:var(--fg);color:var(--bg)}
  .totop:hover .tt-a{transform:translateY(-2px)}
}
.totop:active{transform:scale(.94)}
.totop:focus-visible{outline:2px solid var(--accent);outline-offset:3px}
/* Beside the floating Mnemo button, when that sits in the same corner. */
@media (min-width:761px){body:has(.mnf-dock:not([hidden],.left)) .totop{right:88px}}
/* Phones: in the middle, clear of the buttons at the end of each row. */
@media (max-width:760px){
  .totop{left:0;right:0;margin:0 auto;bottom:calc(var(--tabbar) + var(--tb-gap,10px) + var(--tb-pad,0px) + 10px + var(--toasts-h,0px))}
}
@media (prefers-reduced-motion:reduce){.totop,.totop.on,.totop .tt-a{transform:none;transition:opacity .1s,visibility 0s}}
`;

let btn: HTMLButtonElement | null = null;
let views: HTMLElement | null = null;
let current: HTMLElement | null = null;
let watch = 0;
let raf = 0;
let lastTop = 0;
let upward = false;
let linger = 0;

const reduced = (): boolean => window.matchMedia('(prefers-reduced-motion: reduce)').matches;
const phone = (): boolean => window.matchMedia('(max-width: 760px)').matches;

function trackDirection(top: number): void {
  const dy = top - lastTop;
  if (Math.abs(dy) < 8) return;
  lastTop = top;
  upward = dy < 0;
  window.clearTimeout(linger);
  if (upward)
    linger = window.setTimeout(() => {
      upward = false;
      queue();
    }, PHONE_LINGER);
}

function visible(el: HTMLElement): boolean {
  if (!el.isConnected) return false;
  const cv = (el as HTMLElement & { checkVisibility?: (o: object) => boolean }).checkVisibility;
  if (cv) return cv.call(el, { visibilityProperty: true, checkOpacity: true });
  return el.offsetParent !== null && getComputedStyle(el).visibility !== 'hidden';
}

function isPageScroller(el: HTMLElement): boolean {
  if (!views || el.closest('[data-no-totop]')) return false;
  return el.clientHeight >= views.clientHeight * 0.5 && el.clientWidth >= views.clientWidth * 0.45;
}

function covered(): boolean {
  if (document.body.style.overflow === 'hidden') return true;
  const pm = document.getElementById('profileMenu');
  if (pm && !pm.classList.contains('hidden')) return true;
  if (document.getElementById('app')?.classList.contains('side-open')) return true;
  for (const d of document.querySelectorAll<HTMLElement>('[aria-modal="true"]')) if (visible(d)) return true;
  return false;
}

/** A chat with Mnemo has none (`data-no-totop`): it opens at its end, so the button would always
 *  be there. */
function fallback(): HTMLElement | null {
  return views?.querySelector<HTMLElement>(':scope > .view:not(.hidden, [data-no-totop])') || null;
}

function sync(): void {
  if (!btn) return;
  if (current && !visible(current)) current = null;
  const sc = current || fallback();
  const down = !!sc && sc.scrollTop > SHOW_AT;
  const on = down && (!phone() || upward) && !state.editing && !covered();
  if (sc && on) btn.style.setProperty('--p', String(Math.min(1, sc.scrollTop / Math.max(1, sc.scrollHeight - sc.clientHeight))));
  if (btn.classList.contains('on') !== on) {
    btn.classList.toggle('on', on);
    btn.tabIndex = on ? 0 : -1;
    btn.setAttribute('aria-hidden', on ? 'false' : 'true');
  }
  // Poll while scrolled down: a dialog may open or close.
  if (down && !watch) watch = window.setInterval(sync, 400);
  else if (!down && watch) {
    window.clearInterval(watch);
    watch = 0;
  }
}

function queue(): void {
  cancelAnimationFrame(raf);
  raf = requestAnimationFrame(sync);
}

/** For layered pages (e.g. Nodes list vs reader). */
export function setToTopScroller(el: HTMLElement | null): void {
  current = el;
  queue();
}

export function initToTop(): void {
  if (btn) return;
  const main = document.getElementById('main');
  views = document.getElementById('views');
  if (!main || !views) return;
  useStyles('totop-css', CSS);
  btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'totop';
  btn.tabIndex = -1;
  btn.setAttribute('aria-hidden', 'true');
  btn.setAttribute('aria-label', t('Back to top'));
  btn.title = t('Back to top');
  btn.innerHTML = `<svg class="tt-r" viewBox="0 0 44 44" aria-hidden="true"><circle cx="22" cy="22" r="20.5"/><circle cx="22" cy="22" r="20.5" pathLength="1"/></svg>
    <svg class="tt-a" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 19V5M6 11l6-6 6 6"/></svg>`;
  btn.onclick = () => {
    const sc = current || fallback();
    if (!sc) return;
    upward = false;
    sc.scrollTo({ top: 0, behavior: reduced() ? 'auto' : 'smooth' });
    // The button goes away under the pointer: keep focus in the page.
    views?.focus({ preventScroll: true });
  };
  main.appendChild(btn);
  views.addEventListener(
    'scroll',
    (e) => {
      const t = e.target;
      if (t instanceof HTMLElement && t !== current && isPageScroller(t)) {
        current = t;
        lastTop = t.scrollTop;
      }
      if (t === current && t instanceof HTMLElement) trackDirection(t.scrollTop);
      queue();
    },
    { capture: true, passive: true },
  );
  onNavigate(() => {
    current = null;
    upward = false;
    lastTop = 0;
    queue();
  });
  window.addEventListener('resize', queue, { passive: true });
}
