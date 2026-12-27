// How many things wait on the pages the menus always list: Needs you and Outside Memora. The row
// stays when nothing waits, so there is one place to look; only its number goes.

export type Counted = 'needs' | 'outside';

const now: Record<Counted, number> = { needs: 0, outside: 0 };
const text = (n: number): string => (n > 99 ? '99+' : String(n));

export const countBadge = (page: Counted): string => `<span class="nav-n" data-count-of="${page}"${now[page] ? '' : ' hidden'}>${text(now[page])}</span>`;

/** The same on a rail icon: a dot, and the number in its tooltip. */
export const countDot = (page: Counted): string => `<span class="rail-dot wait" data-count-of="${page}"${now[page] ? '' : ' hidden'}></span>`;

export function setCount(page: Counted, n: number): void {
  now[page] = n;
  document.querySelectorAll<HTMLElement>(`[data-count-of=${page}]`).forEach((b) => {
    b.hidden = !n;
    b.textContent = text(n);
    const icon = b.closest<HTMLElement>('.rail-item');
    if (!icon) return;
    const name = (icon.dataset.name ||= icon.dataset.tip || '');
    icon.dataset.tip = n ? `${name} (${text(n)})` : name;
    icon.setAttribute('aria-label', icon.dataset.tip);
  });
}
