// Tabs under a page's heading: a quiet row of names, a line under the open one.

import { useStyles } from '../dom';

const CSS = `
.pg-tabs{flex:none;display:flex;gap:22px;margin:0 0 20px;border-bottom:1px solid var(--line)}
.pg-tab{display:inline-flex;align-items:center;gap:8px;height:40px;margin-bottom:-1px;padding:0 2px;border-bottom:2px solid transparent;font-size:14px;font-weight:550;color:var(--muted);transition:color .15s,border-color .15s}
.pg-tab:hover{color:var(--fg)}
.pg-tab[aria-selected=true]{color:var(--fg);border-color:var(--fg)}
.pg-tab:focus-visible{outline:2px solid var(--accent);outline-offset:2px;border-radius:4px}
.pg-tab .nav-n{margin:0}
`;

/** `tabs`: id and label (trusted HTML), `on` the open one. */
export function pageTabs(name: string, tabs: [string, string][], on: string): string {
  useStyles('page-tabs-css', CSS);
  return `<div class="pg-tabs" role="tablist" aria-label="${name}">${tabs
    .map(([id, label]) => `<button type="button" role="tab" class="pg-tab" data-tab="${id}" aria-selected="${id === on}" tabindex="${id === on ? 0 : -1}">${label}</button>`)
    .join('')}</div>`;
}

/** `go(id)` for a click, or the arrow keys, on another tab; the open one keeps the focus. */
export function wirePageTabs(host: HTMLElement, go: (id: string) => void): void {
  const all = Array.from(host.querySelectorAll<HTMLElement>('.pg-tab'));
  const pick = (b: HTMLElement): void => {
    if (b.getAttribute('aria-selected') === 'true') return;
    go(b.dataset.tab!);
    host.querySelector<HTMLElement>('.pg-tab[aria-selected=true]')?.focus({ preventScroll: true });
  };
  all.forEach((b, i) => {
    b.onclick = () => pick(b);
    b.onkeydown = (e) => {
      const step = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
      if (!step) return;
      e.preventDefault();
      pick(all[(i + (getComputedStyle(host).direction === 'rtl' ? -step : step) + all.length) % all.length]);
    };
  });
}
