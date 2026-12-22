// A short note (also behind the account menu's Share Memora): if Memora is useful, please star
// it on GitHub. It stays, over reloads too, until one of its buttons answers it.

import { esc, useStyles } from '../dom';
import { t } from '../i18n';
import { icon } from '../ui/icons';
import { toast } from '../toast';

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
    if (seen()) document.querySelector<HTMLElement>('.mpr.auto')?.remove();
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
  box.innerHTML = `<b>${esc(t('Enjoying Memora?'))}</b>
    <p>${esc(t('If Memora is useful to you, please support the project with a star on GitHub. It only takes a second and helps more people find it.'))}</p>
    <div class="mpr-a">
      <button type="button" class="btn" data-off>${esc(t('No thanks'))}</button>
      <a class="btn primary" href="${REPO_URL}" target="_blank" rel="noopener" data-star>${icon('star')}<span>${esc(t('Give it a star'))}</span></a>
    </div>
    <button type="button" class="mpr-share" data-share>${esc(t('Share Memora'))}</button>`;
  const close = (): void => {
    markSeen();
    box.classList.add('out');
    window.setTimeout(() => box.remove(), 220);
  };
  box.querySelector<HTMLElement>('[data-off]')!.onclick = close;
  box.querySelector<HTMLElement>('[data-star]')!.onclick = close;
  box.querySelector<HTMLElement>('[data-share]')!.onclick = () =>
    void shareMemora().then((ok) => {
      if (ok) close();
    });
  document.body.append(box);
  // Notices at the bottom of the window stack above the note.
  new ResizeObserver(() => document.documentElement.style.setProperty('--mpr-h', `${box.offsetHeight}px`)).observe(box);
}

const CSS = `
.mpr{position:fixed;inset-inline-end:20px;bottom:20px;z-index:80;width:min(360px,calc(100vw - 40px));padding:20px 20px 12px;border:1px solid var(--line-strong);border-radius:16px;
  background:var(--surface-0,var(--bg));color:var(--fg);box-shadow:0 22px 50px -20px rgba(15,23,42,.4);animation:mprIn .3s var(--ease-out,ease-out) both}
.mpr.out{animation:mprOut .2s ease-in both}
.mpr>b{display:block;font-size:16px;font-weight:620}
.mpr>p{margin:6px 0 16px;font-size:13.5px;line-height:1.55;color:var(--muted)}
.mpr-a{display:flex;flex-wrap:wrap;gap:8px}
.mpr-a .btn{flex:1 1 auto;justify-content:center;height:40px}
.mpr-a .btn .i{width:15px;height:15px}
.mpr-share{display:block;min-height:32px;margin:6px auto 0;padding:4px 10px;border:0;border-radius:8px;background:none;font:inherit;font-size:12.5px;color:var(--muted);cursor:pointer}
.mpr-share:hover{color:var(--fg);background:var(--hover)}
@media (min-width:1100px){:root:not([data-page=assistant],[data-page=brain],[data-page=graph],[data-page=canvas]) body:has(.mpr:not(.out)) .toasts{bottom:calc(var(--mpr-h,0px) + 32px)}}
/* Out of the way, not answered: Mnemo's message box, the maps, writing, and pages with a bar of their own. */
:root:is(.kb-open,[data-page=assistant],[data-page=brain],[data-page=graph],[data-page=canvas],:has(#app .view:not(.hidden) :is(.vx-page.editing,.an-foot,.ap-save))) .mpr.auto{display:none}
@keyframes mprIn{from{opacity:0;transform:translateY(12px)}to{opacity:1;transform:none}}
@keyframes mprOut{to{opacity:0;transform:translateY(10px)}}
/* Phones: a card the width of the screen, just above the tab bar, so the bar stays in reach. */
@media (max-width:760px){
  .mpr{inset-inline:12px;bottom:calc(var(--tabbar) + var(--tb-pad) + var(--tb-gap) + 8px);width:auto}
  .mpr-a .btn{height:44px}
  .mpr-share{min-height:40px}
}
@media (prefers-reduced-motion:reduce){.mpr,.mpr.out{animation:none}}
`;
