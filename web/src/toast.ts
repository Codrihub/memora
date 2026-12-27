// App-wide notification stack. Errors stay until dismissed; a toast with a `group` is updated in place.
// It hangs from the bottom right with a mouse and from the top on tablets and phones (ui/components.ts).

import { $, el, esc } from './dom';
import { icon } from './ui/icons';
import { t, tn } from './i18n';

type ToastKind = 'ok' | 'warn' | 'err' | 'info';

interface ToastAction {
  label: string;
  icon?: string;
  run: () => void | Promise<void>;
}

interface ToastOptions {
  group?: string;
  /** Markup for the icon slot (an agent avatar), instead of the kind's icon. */
  iconHtml?: string;
}

const ICON: Record<ToastKind, string> = { ok: 'check', warn: 'alert', err: 'alert', info: 'info' };
const KEEP = 12;
/** A message longer than this gives its action a line of its own. */
const LONG = 64;

interface Live {
  node: HTMLElement;
  until: number;
  timer: number;
  left: number;
  sticky: boolean;
  /** Shown over a chat too. */
  keep: boolean;
  group?: string;
}

/** Newest first. */
const live: Live[] = [];
let paused = false;
let expanded = false;

const reduced = (): boolean => window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;

function host(): HTMLElement {
  return $('#toasts');
}

/** How many show before the rest are stowed: a phone has room for two. */
const visible = (): number => (window.matchMedia('(max-width: 760px)').matches ? 2 : 3);

/** The stack hangs from the top edge (the stylesheet decides, per screen and page). */
const atTop = (): boolean => getComputedStyle(host()).getPropertyValue('--toast-y').trim() === '-1';

/** Time to read a message, longer when there is an action to decide on. */
const readMs = (msg: string, action?: ToastAction): number => Math.min(12000, 2400 + msg.length * 55 + (action ? 2000 : 0));

/** FLIP animation from the previous positions. */
function flip(before: Map<HTMLElement, number>): void {
  if (reduced()) return;
  for (const t of live) {
    const prev = before.get(t.node);
    if (prev == null) continue;
    const dy = prev - t.node.getBoundingClientRect().top;
    if (!dy) continue;
    t.node.style.transition = 'none';
    t.node.style.transform = `translateY(${dy}px)`;
    requestAnimationFrame(() => {
      t.node.style.transition = '';
      t.node.style.transform = '';
    });
  }
}

function positions(): Map<HTMLElement, number> {
  return new Map(live.map((t) => [t.node, t.node.getBoundingClientRect().top]));
}

function arm(t: Live, ms: number): void {
  window.clearTimeout(t.timer);
  if (t.sticky) return;
  t.left = ms;
  t.until = Date.now() + ms;
  if (!paused) t.timer = window.setTimeout(() => dismiss(t.node), ms);
}

/** `--toasts-h` lets the scroll-to-top button rise above a stack at the bottom. */
function layout(): void {
  const box = host();
  if (!box.classList) return;
  const max = visible();
  const extra = Math.max(0, live.length - max);
  if (!extra) expanded = false;
  live.forEach((t, i) => t.node.classList.toggle('stowed', !expanded && i >= max));
  let more = box.querySelector<HTMLButtonElement>('.t-more');
  if (extra && !more) {
    more = el('button', 't-more') as HTMLButtonElement;
    more.type = 'button';
    more.onclick = () => {
      const before = positions();
      expanded = !expanded;
      layout();
      // A long list opens at its newest end.
      box.scrollTop = atTop() ? -box.scrollHeight : box.scrollHeight;
      flip(before);
    };
    box.prepend(more);
  }
  if (more) {
    if (!extra) more.remove();
    else {
      more.textContent = expanded ? t('Show fewer') : t('+{n} more', { n: extra });
      more.setAttribute('aria-expanded', String(expanded));
      more.setAttribute('aria-label', expanded ? t('Show only the latest notifications') : tn(extra, 'Show {n} more notification', 'Show {n} more notifications'));
    }
  }
  box.classList.toggle('expanded', expanded);
  // Measured after the stowed ones are gone from the flow.
  const h = live.length && !atTop() ? Math.ceil(box.getBoundingClientRect().height) : 0;
  document.documentElement.style.setProperty('--toasts-h', h ? h + 12 + 'px' : '0px');
}

function dismiss(node: HTMLElement, fast = false): void {
  const i = live.findIndex((t) => t.node === node);
  if (i < 0) return;
  const [t] = live.splice(i, 1);
  window.clearTimeout(t.timer);
  const before = positions();
  node.classList.add(fast ? 'out-fast' : 'out');
  node.style.pointerEvents = 'none';
  window.setTimeout(
    () => {
      node.remove();
      layout();
      flip(before);
    },
    reduced() ? 0 : fast ? 160 : 260,
  );
}

export function dismissGroup(group: string): void {
  const t = live.find((x) => x.group === group);
  if (t) dismiss(t.node, true);
}

export function groupAlive(group: string): boolean {
  return live.some((x) => x.group === group);
}

/** Swipe a toast away: to either side, or up when the stack hangs from the top. */
function swipe(node: HTMLElement): void {
  let x0 = 0;
  let y0 = 0;
  let axis: 'x' | 'y' | '' = '';
  let off = 0;
  let id = -1;
  const move = (d: number): void => {
    node.style.transform = `translate${axis === 'y' ? 'Y' : 'X'}(${d}px)`;
  };
  node.addEventListener('pointerdown', (e) => {
    if ((e.target as HTMLElement).closest('button')) return;
    id = e.pointerId;
    x0 = e.clientX;
    y0 = e.clientY;
    axis = '';
    off = 0;
    node.setPointerCapture(id);
    node.style.transition = 'none';
  });
  node.addEventListener('pointermove', (e) => {
    if (e.pointerId !== id) return;
    const dx = e.clientX - x0;
    const dy = e.clientY - y0;
    if (!axis) {
      if (Math.max(Math.abs(dx), Math.abs(dy)) < 6) return;
      axis = Math.abs(dy) > Math.abs(dx) && !expanded && atTop() ? 'y' : 'x';
    }
    off = axis === 'y' ? Math.min(0, dy) : dx;
    move(off);
    node.style.opacity = String(1 - Math.min(0.9, Math.abs(off) / (axis === 'y' ? 90 : 220)));
  });
  const end = (e: PointerEvent): void => {
    if (e.pointerId !== id) return;
    id = -1;
    node.style.transition = '';
    if (e.type === 'pointerup' && Math.abs(off) > (axis === 'y' ? 28 : 70)) {
      move(off + Math.sign(off) * 120);
      node.style.opacity = '0';
      dismiss(node, true);
    } else {
      node.style.transform = '';
      node.style.opacity = '';
    }
  };
  node.addEventListener('pointerup', end);
  node.addEventListener('pointercancel', end);
}

function fill(node: HTMLElement, msg: string, kind: ToastKind, action?: ToastAction, opts?: ToastOptions): void {
  node.className = 'toast ' + kind + (opts?.iconHtml ? ' has-av' : '') + (action && msg.length > LONG ? ' tall' : '');
  node.innerHTML = `<span class="t-ico">${opts?.iconHtml || icon(ICON[kind] || 'info')}</span><span class="t-msg">${esc(msg)}</span>${
    action ? `<button type="button" class="t-act">${action.icon || ''}${esc(action.label)}</button>` : ''
  }<button type="button" class="t-x" aria-label="${t('Dismiss')}" title="${t('Dismiss')}">${icon('close')}</button>`;
  // Errors interrupt; the rest is read out politely by the stack's live region.
  if (kind === 'err') node.setAttribute('role', 'alert');
  else node.removeAttribute('role');
  node.querySelector<HTMLButtonElement>('.t-x')!.onclick = () => dismiss(node, true);
  const act = node.querySelector<HTMLButtonElement>('.t-act');
  if (act && action) {
    act.onclick = async () => {
      act.disabled = true;
      dismiss(node, true);
      await action.run();
    };
  }
}

/** A chat is on screen: nothing pops up over it. Only what is lost otherwise still shows: something
 *  that failed, and the way to undo what was just done. */
let hushed = false;
const matters = (kind: ToastKind, action?: ToastAction): boolean => kind === 'err' || action?.label === t('Undo');

export function hushToasts(on: boolean): void {
  if (hushed === on) return;
  hushed = on;
  if (on) for (const x of [...live]) if (!x.keep) dismiss(x.node, true);
}

export function notify(msg: string, kind: ToastKind = 'ok', ms = 4200, action?: ToastAction, opts?: ToastOptions): void {
  const keep = matters(kind, action);
  if (hushed && !keep) return;
  const box = host();
  if (!box.classList) return;
  const sticky = kind === 'err';
  const showFor = Math.max(ms, readMs(msg, action));
  const before = positions();
  const same = opts?.group ? live.find((x) => x.group === opts.group) : undefined;
  if (same) {
    live.splice(live.indexOf(same), 1);
    live.unshift(same);
    same.sticky = sticky;
    same.keep = keep;
    fill(same.node, msg, kind, action, opts);
    box.appendChild(same.node);
    if (!reduced()) {
      same.node.classList.remove('bump');
      void same.node.offsetWidth;
      same.node.classList.add('bump');
    }
    layout();
    flip(before);
    arm(same, showFor);
    return;
  }
  const node = el('div', 'toast');
  fill(node, msg, kind, action, opts);
  box.appendChild(node);
  const t: Live = { node, until: 0, timer: 0, left: showFor, sticky, keep, group: opts?.group };
  live.unshift(t);
  swipe(node);
  while (live.length > KEEP) {
    const old = [...live].reverse().find((x) => !x.sticky) || live[live.length - 1];
    live.splice(live.indexOf(old), 1);
    window.clearTimeout(old.timer);
    old.node.remove();
  }
  layout();
  flip(before);
  arm(t, showFor);
}

export function toast(msg: string, kind: ToastKind = 'ok', ms = 4200): void {
  notify(msg, kind, ms);
}

/** Stop every countdown and remember what was left of it. */
function pause(): void {
  if (paused) return;
  paused = true;
  for (const t of live) {
    window.clearTimeout(t.timer);
    if (!t.sticky) t.left = Math.max(600, t.until - Date.now());
  }
}

function resume(): void {
  if (!paused) return;
  paused = false;
  for (const t of live) arm(t, Math.max(1200, t.left));
}

// Toasts wait while the stack is hovered, touched or focused, and while the tab is in the background.
let wired = false;
export function initToasts(): void {
  if (wired) return;
  const box = host();
  if (!box.classList) return;
  wired = true;
  box.addEventListener('pointerenter', pause);
  box.addEventListener('focusin', pause);
  box.addEventListener('focusout', resume);
  box.addEventListener('pointerleave', (e) => {
    // A finger leaves on every tap: only a mouse folds the list again.
    if (expanded && e.pointerType === 'mouse') {
      const before = positions();
      expanded = false;
      layout();
      flip(before);
    }
    resume();
  });
  document.addEventListener('visibilitychange', () => (document.hidden ? pause() : resume()));
  window.addEventListener('resize', () => layout(), { passive: true });
}
