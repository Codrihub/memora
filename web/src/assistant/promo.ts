// A short note (also behind the account menu's Share Memora): if Memora is useful, please star
// it on GitHub. It stays, over reloads too, until one of its buttons answers it.

import { esc, useStyles } from '../dom';
import { t } from '../i18n';
import { icon } from '../ui/icons';
import { SERIF_FACES } from '../ui/serif';
import { toast } from '../toast';
import { mountTea } from './tea-art';

export const REPO_URL = 'https://github.com/Codrihub/memora';
export const SITE_URL = 'https://memora.codrihub.tech';

// v2: everyone sees the note once more after updating to 3.4.1.
const KEY = 'memora.promo.v2';

function seen(): boolean {
  try {
    return localStorage.getItem(KEY) === 'done';
  } catch {
    return true;
  }
}

function markSeen(): void {
  try {
    localStorage.setItem(KEY, 'done');
  } catch {
    /* storage blocked */
  }
}

/** Share Memora: the system sheet where there is one, else the link is copied. */
export async function shareMemora(): Promise<boolean> {
  // The website first, the source on GitHub with it.
  const text = `${t('Memora: a notes vault you host yourself, with an agent that tidies it.')}\nGitHub: ${REPO_URL}`;
  try {
    if (navigator.share) {
      await navigator.share({ title: 'Memora', text, url: SITE_URL });
      return true;
    }
    await navigator.clipboard.writeText(`${SITE_URL}\n${REPO_URL}`);
    toast(t('Link copied'), 'ok');
    return true;
  } catch {
    return false;
  }
}

/** Open the note on request (the account menu's Share Memora), seen before or not. */
export function openPromo(): void {
  document.querySelector('.mpr')?.remove();
  render(false);
}

/** Show the note until it is answered, a little after the app has opened. */
export function initPromo(): void {
  if (seen()) return;
  // Answered in another tab: gone here too.
  window.addEventListener('storage', () => {
    if (seen()) document.querySelector<HTMLElement>('.mpr.auto [data-off]')?.click();
  });
  window.setTimeout(() => show(0), 8_000);
}

function show(tries: number): void {
  if (seen() || document.querySelector('.mpr')) return;
  // Only in the signed-in app, after the welcome tour, never over a dialog: wait for a calm
  // moment (a few minutes at most).
  if (!document.getElementById('appShell') || document.querySelector('.modal-backdrop, [role=dialog][aria-modal=true], .wl-tour') || document.hidden || location.pathname === '/welcome') {
    if (tries < 20) window.setTimeout(() => show(tries + 1), 15_000);
    return;
  }
  render(true);
}

/** Draw the note: in the corner on wide screens, above the tab bar on phones. `auto`: it came by
 *  itself, so it steps aside where it would cover something (see the styles). */
function render(auto: boolean): void {
  useStyles('memora-promo', CSS);
  const box = document.createElement('aside');
  box.className = 'mpr';
  box.setAttribute('aria-label', t('A note from Memora'));
  box.classList.toggle('auto', auto);
  box.innerHTML = `<div class="mpr-tea" aria-hidden="true">
      <canvas></canvas>
      <svg viewBox="0 0 60 31"><path d="M5 2h39v9.5a13 13 0 0 1-13 13H18a13 13 0 0 1-13-13z"/><path d="M44 5h3.5a5.5 5.5 0 0 1 0 11H43.5M1 29.5h47"/></svg>
    </div>
    <div class="mpr-in">
      <b>${esc(t('Glad Memora is part of your day.'))}</b>
      <p>${esc(t('No rush. If it helps, maybe star or share it.'))}</p>
      <div class="mpr-a">
        <a class="btn sm primary" href="${REPO_URL}" target="_blank" rel="noopener" data-star>${icon('star')}<span>${esc(t('Star'))}</span></a>
        <button type="button" class="btn sm" data-share>${esc(t('Share'))}</button>
        <button type="button" class="btn ghost sm" data-off>${esc(t('No thanks'))}</button>
      </div>
    </div>`;
  const stop = mountTea(box.querySelector('canvas')!, box);
  const close = (): void => {
    markSeen();
    box.classList.add('out');
    window.setTimeout(() => {
      stop();
      box.remove();
    }, 220);
  };
  box.querySelector<HTMLElement>('[data-share]')!.onclick = () =>
    void shareMemora().then((ok) => {
      if (ok) close();
    });
  const yes = box.querySelector<HTMLElement>('[data-star]')!;
  const off = box.querySelector<HTMLElement>('[data-off]')!;
  yes.onclick = close;
  off.onclick = close;
  document.body.append(box);
  new ResizeObserver(() => {
    // Long words (or a narrow phone): the buttons close up before one drops to a second row.
    box.classList.remove('tight');
    box.classList.toggle('tight', off.offsetTop > yes.offsetTop + 8);
    // Notices at the bottom of the window stack above the note.
    document.documentElement.style.setProperty('--mpr-h', `${box.offsetHeight}px`);
  }).observe(box);
}

const CSS = `
${SERIF_FACES}
.mpr{position:fixed;inset-inline-end:20px;bottom:20px;z-index:80;display:flex;align-items:center;gap:12px;width:min(376px,calc(100vw - 40px));padding:12px 14px 11px 12px;border:1px solid var(--line-strong);border-radius:18px;
  background:var(--surface-0,var(--bg));color:var(--fg);box-shadow:0 16px 40px -22px rgba(15,23,42,.4);animation:mprIn .3s var(--ease-out,ease-out) both}
.mpr.out{animation:mprOut .2s ease-in both}
.mpr-tea{flex:none;width:60px}
.mpr-tea canvas{display:block;width:100%;height:56px}
.mpr-tea svg{display:block;width:100%;overflow:visible;fill:none;stroke:currentColor;stroke-width:1.8;stroke-linecap:round;stroke-linejoin:round}
/* The cup sits left of the middle of its box, under the star. */
.mpr-tea canvas{transform:translateX(-5.5px)}
.mpr-in{flex:1;min-width:0}
.mpr b{display:block;font:400 20px/1.12 "Memora Serif",Georgia,serif;letter-spacing:-.005em;text-wrap:balance}
.mpr p{margin:3px 0 8px;font-size:13px;line-height:1.4;color:var(--muted);text-wrap:pretty}
.mpr-a{display:flex;flex-wrap:wrap;gap:6px}
.mpr-a .btn .i{width:14px;height:14px}
.mpr-a .btn.ghost{padding-inline:8px;font-weight:450;color:var(--muted)}
.mpr.tight .mpr-a{gap:4px}
.mpr.tight .mpr-a .btn{padding-inline:9px}
.mpr.tight .mpr-a .btn.ghost{padding-inline:5px}
.mpr.tight .mpr-a .btn .i{display:none}
@media (min-width:1100px){:root:not([data-page=assistant],[data-page=brain],[data-page=graph],[data-page=canvas]) body:has(.mpr:not(.out)) .toasts{bottom:calc(var(--mpr-h,0px) + 32px)}}
/* Out of the way, not answered: Mnemo's message box, the maps, writing, and pages with a bar of their own. */
:root:is(.kb-open,:has(.modal-host:not(.hidden)),[data-page=assistant],[data-page=brain],[data-page=graph],[data-page=canvas],:has(#app .view:not(.hidden) :is(.vx-page.editing,.an-foot,.ap-save,.rv-f,.page-bar))) .mpr.auto{display:none}
@keyframes mprIn{from{opacity:0;transform:translateY(12px)}to{opacity:1;transform:none}}
@keyframes mprOut{to{opacity:0;transform:translateY(10px)}}
/* Phones: a card the width of the screen, just above the tab bar, so the bar stays in reach. */
@media (max-width:760px){
  .mpr{inset-inline:12px;bottom:calc(var(--tabbar) + var(--tb-pad) + var(--tb-gap) + 8px);width:auto}
  .mpr-a .btn{min-height:38px}
}
@media (prefers-reduced-motion:reduce){.mpr,.mpr.out{animation:none}}
`;
