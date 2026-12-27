// Tabs that never scroll sideways: while they fit they stay side by side, and when they do not, one
// button names the open tab and unfolds all of them below it, a tab per line.

import { el, esc, useStyles } from '../dom';
import { t } from '../i18n';
import { openDrop, type Drop } from './drop-list';
import { icon } from './icons';

const CSS = `
.tabf-b{display:none;align-items:center;gap:10px;box-sizing:border-box;width:100%;max-width:360px;height:44px;padding:0 12px 0 14px;border:1px solid var(--line-strong);border-radius:12px;background:var(--surface-1);
  color:var(--fg);font:inherit;font-size:14.5px;font-weight:600;text-align:start;cursor:pointer}
.tabf-b:hover{background:var(--hover)}
.tabf-b:focus-visible{outline:2px solid var(--accent);outline-offset:1px}
.tabf-b span{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.tabf-b .i{flex:none;width:17px;height:17px;color:var(--muted)}
.tabf-b>.i:last-child{transition:transform .24s cubic-bezier(.2,.8,.2,1)}
.tabf-b[aria-expanded=true]>.i:last-child{transform:rotate(180deg)}
.tabf-on{display:none!important}
.tabf-on+.tabf-b{display:flex}
@media (max-width:760px){.tabf-b{max-width:none;height:46px;font-size:15px}}
@media (prefers-reduced-motion:reduce){.tabf-b>.i:last-child{transition:none}}
`;

/** Fold `bar` (a tablist with its tabs inside) when its tabs are wider than the space it has.
 *  `icons` names each tab's icon, in order. A pick clicks the tab itself. */
export function foldTabs(bar: HTMLElement, icons: string[]): void {
  useStyles('tab-fold-css', CSS);
  const tabs = [...bar.querySelectorAll<HTMLElement>('[role=tab]')];
  const box = bar.parentElement;
  if (!box || !tabs.length) return;
  const b = el('button', 'tabf-b') as HTMLButtonElement;
  b.type = 'button';
  b.setAttribute('aria-haspopup', 'menu');
  b.setAttribute('aria-expanded', 'false');
  bar.after(b);

  const at = (): number =>
    Math.max(
      0,
      tabs.findIndex((x) => x.getAttribute('aria-selected') === 'true'),
    );
  const name = (x: HTMLElement): string => (x.textContent || '').trim();
  const paint = (): void => {
    const i = at();
    b.innerHTML = `${icon(icons[i])}<span>${esc(name(tabs[i]))}</span>${icon('chev-down')}`;
    b.setAttribute('aria-label', `${bar.getAttribute('aria-label') || t('Show')}: ${name(tabs[i])}`);
  };

  let drop: Drop | null = null;
  b.onclick = (e) => {
    if (drop) return drop.close();
    const cur = at();
    b.setAttribute('aria-expanded', 'true');
    drop = openDrop(
      b,
      bar.getAttribute('aria-label') || t('Show'),
      tabs.map((x, i) => ({ icon: icon(icons[i]), text: name(x), cur: i === cur, run: () => x.click() })),
      {
        byKey: e.detail === 0,
        button: () => b,
        onClose: () => {
          drop = null;
          b.setAttribute('aria-expanded', 'false');
        },
      },
    );
  };

  const fit = (): void => {
    if (!box.clientWidth) return;
    const had = bar.classList.contains('tabf-on');
    bar.classList.remove('tabf-on');
    const wide = bar.scrollWidth > bar.clientWidth + 1;
    bar.classList.toggle('tabf-on', wide);
    if (had && !wide) drop?.close(true);
  };
  paint();
  fit();
  const size = new ResizeObserver(() => {
    if (!b.isConnected) {
      size.disconnect();
      picked.disconnect();
      drop?.close(true);
    } else fit();
  });
  size.observe(box);
  const picked = new MutationObserver(paint);
  picked.observe(bar, { subtree: true, attributeFilter: ['aria-selected'] });
  void document.fonts?.ready.then(() => b.isConnected && fit());
}
