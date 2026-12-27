// A list that unfolds right under what was tapped, every row starting at the same edge: the steps of
// a path on phones (vault/path-drop.ts) and tabs that do not fit side by side (tab-fold.ts).

import { attr, el, esc, useStyles } from '../dom';

const CSS = `
.dl{position:fixed;z-index:200;overflow:auto;overscroll-behavior:contain;padding:6px;border:1px solid var(--line-strong);border-radius:14px;background:var(--panel);
  animation:dl-in .26s cubic-bezier(.16,1,.3,1)}
.dl.out{opacity:0;clip-path:inset(0 0 100% 0 round 14px);transition:opacity .16s,clip-path .16s ease-in;pointer-events:none}
@keyframes dl-in{from{opacity:0;clip-path:inset(0 0 100% 0 round 14px)}to{opacity:1;clip-path:inset(0 0 0 0 round 14px)}}
.dl-r{display:flex;align-items:center;gap:11px;width:100%;min-height:46px;padding:8px 12px;border:0;border-radius:10px;background:none;
  color:var(--fg);font:inherit;font-size:15px;text-align:start;cursor:pointer;animation:dl-r .3s cubic-bezier(.16,1,.3,1) calc(var(--n) * 22ms) backwards}
@keyframes dl-r{from{opacity:0;transform:translateY(-6px)}}
.dl-r:is(:hover,:active,:focus-visible){background:var(--hover);outline:none}
.dl-r:focus-visible{box-shadow:inset 0 0 0 2px var(--accent)}
.dl-r.cur{background:var(--hover);font-weight:600}
.dl-i{display:grid;place-items:center;flex:none;width:18px;color:var(--muted)}
.dl-i svg{width:17px;height:17px}
.dl-t{flex:1;min-width:0;overflow-wrap:anywhere;line-height:1.35}
.dl-r small{flex:none;font-size:12.5px;color:var(--muted);font-variant-numeric:tabular-nums}
@media (min-width:761px){.dl-r{min-height:40px;font-size:14px}}
@media (prefers-reduced-motion:reduce){.dl,.dl-r{animation:none}.dl.out{transition:none}}
`;

export interface DropRow {
  /** Trusted markup. */
  icon: string;
  text: string;
  /** A quiet word or number at the end of the row. */
  end?: string;
  /** Where you are now: picking it only closes the list. */
  cur?: boolean;
  run: () => void;
}

export interface Drop {
  close: (now?: boolean) => void;
  /** What it hangs from was drawn again. */
  move: (from: HTMLElement) => void;
}

const GAP = 6;
const EDGE = 10;

/** Unfold `rows` under `from`; `button` gets the focus back. A tap on `from` itself is left to the caller. */
export function openDrop(from: HTMLElement, label: string, rows: DropRow[], opts: { byKey?: boolean; button: () => HTMLElement; onClose: () => void }): Drop {
  useStyles('drop-list-css', CSS);
  const off = new AbortController();
  const on = { signal: off.signal, capture: true };
  const pop = el('div', 'dl');
  pop.setAttribute('role', 'menu');
  pop.setAttribute('aria-label', label);
  pop.innerHTML = rows
    .map(
      (r, i) =>
        `<button type="button" role="menuitem" class="dl-r${r.cur ? ' cur' : ''}"${r.cur ? ' aria-current="true"' : ''} data-i="${attr(String(i))}" style="--n:${i}"><span class="dl-i">${r.icon}</span><span class="dl-t">${esc(r.text)}</span>${
          r.end ? `<small>${esc(r.end)}</small>` : ''
        }</button>`,
    )
    .join('');
  const r = from.getBoundingClientRect();
  const wide = window.innerWidth;
  // Phones: from edge to edge. Wider: as wide as what it hangs from, within reason.
  const w = wide <= 760 ? wide - 2 * EDGE : Math.min(Math.max(r.width, 240), 420, wide - 2 * EDGE);
  const rtl = getComputedStyle(from).direction === 'rtl';
  const left = wide <= 760 ? EDGE : Math.max(EDGE, Math.min(rtl ? r.right - w : r.left, wide - w - EDGE));
  const top = Math.round(r.bottom + GAP);
  Object.assign(pop.style, { width: `${w}px`, left: `${left}px`, top: `${top}px`, maxHeight: `${Math.max(160, window.innerHeight - top - 16)}px` });
  document.body.appendChild(pop);

  const close = (now = false): void => {
    if (off.signal.aborted) return;
    off.abort();
    const back = pop.contains(document.activeElement) ? opts.button() : null;
    opts.onClose();
    back?.focus({ preventScroll: true });
    if (now) return pop.remove();
    pop.classList.add('out');
    window.setTimeout(() => pop.remove(), 160);
  };

  const buttons = [...pop.querySelectorAll<HTMLButtonElement>('.dl-r')];
  const cur = Math.max(
    0,
    rows.findIndex((x) => x.cur),
  );
  pop.addEventListener('click', (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('.dl-r');
    if (!b) return;
    const row = rows[Number(b.dataset.i)];
    close(!row.cur);
    if (!row.cur) row.run();
  });
  document.addEventListener(
    'pointerdown',
    (e) => {
      const at = e.target as Node;
      if (!pop.contains(at) && !from.contains(at)) close();
    },
    on,
  );
  document.addEventListener(
    'keydown',
    (e) => {
      const i = buttons.indexOf(document.activeElement as HTMLButtonElement);
      const to = { ArrowDown: i + 1, ArrowUp: i < 0 ? buttons.length - 1 : i - 1, Home: 0, End: buttons.length - 1 }[e.key];
      if (e.key === 'Escape' || e.key === 'Tab') close();
      else if (to !== undefined) buttons[(to + buttons.length) % buttons.length].focus();
      else return;
      if (e.key !== 'Tab') e.preventDefault();
      e.stopPropagation();
    },
    on,
  );
  // The page moved under it, or is another page now.
  document.addEventListener('scroll', (e) => !pop.contains(e.target as Node) && close(), on);
  window.addEventListener('resize', () => close(true), on);
  window.addEventListener('popstate', () => close(true), on);
  if (opts.byKey) buttons[cur].focus();
  else buttons[cur].scrollIntoView({ block: 'nearest' });
  return { close, move: (next) => (from = next) };
}
