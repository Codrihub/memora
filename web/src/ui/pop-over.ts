// A panel under a button, or from below on phones: the shell of the time and the date pickers. It
// looks like an open select (its styles come from there) and closes the same ways.

import { esc } from '../dom';
import { t } from '../i18n';
import { icon } from './icons';

export interface PopOver {
  pop: HTMLElement;
  sheet: boolean;
  /** Put it in its place again after its size changed. */
  place: () => void;
  close: (focus?: boolean) => void;
}

/** Open `html` under `btn`. Anything in it with `data-x` closes it. `anchor` finds the button again
 *  where the page behind is drawn anew while this is open; `end` lines up their far edges. */
export function openPopOver(btn: HTMLElement, cfg: { title: string; label: string; className: string; html: string; onClose: () => void; anchor?: () => HTMLElement | null; end?: boolean }): PopOver {
  const sheet = matchMedia('(max-width: 760px)').matches;
  const scrim = document.createElement('div');
  scrim.className = 'ui-sel-scrim' + (sheet ? ' dim' : '');
  const pop = document.createElement('div');
  pop.className = `ui-sel-pop ${cfg.className}${sheet ? ' sheet' : ''}`;
  pop.setAttribute('role', 'dialog');
  pop.setAttribute('aria-label', cfg.label);
  pop.innerHTML = `<div class="ui-sel-h"><i aria-hidden="true"></i><b>${esc(cfg.title)}</b><button type="button" class="ui-sel-x" data-x aria-label="${t('Close')}">${icon('close')}</button></div>${cfg.html}`;
  let open = true;
  const place = (): void => {
    if (sheet) return;
    const at = cfg.anchor ? cfg.anchor() : btn;
    if (!at?.isConnected) return close(false);
    const r = at.getBoundingClientRect();
    pop.style.maxHeight = '';
    const h = pop.offsetHeight;
    const below = innerHeight - r.bottom - 14;
    const top = h <= below ? r.bottom + 6 : r.top - 14 >= h ? r.top - 6 - h : Math.max(8, innerHeight - h - 8);
    pop.style.maxHeight = innerHeight - 16 + 'px';
    pop.style.top = top + 'px';
    pop.style.left = Math.max(8, Math.min(innerWidth - pop.offsetWidth - 8, cfg.end ? r.right - pop.offsetWidth : r.left)) + 'px';
  };
  const key = (e: KeyboardEvent): void => {
    if (e.key !== 'Escape' && !(e.key === 'Enter' && !(e.target as HTMLElement).closest('button'))) return;
    e.preventDefault();
    e.stopPropagation();
    close();
  };
  const scrolled = (e: Event): void => {
    if (!(e.target instanceof Node && pop.contains(e.target))) place();
  };
  function close(focus = true): void {
    if (!open) return;
    open = false;
    removeEventListener('keydown', key, true);
    removeEventListener('scroll', scrolled, true);
    removeEventListener('resize', place);
    const at = cfg.anchor?.() || btn;
    at.setAttribute('aria-expanded', 'false');
    pop.classList.remove('in');
    scrim.classList.remove('in');
    setTimeout(() => (pop.remove(), scrim.remove()), sheet ? 200 : 0);
    if (focus) at.focus();
    cfg.onClose();
  }
  scrim.onpointerdown = (e) => {
    e.preventDefault();
    close(!sheet);
  };
  pop.addEventListener('click', (e) => (e.target as HTMLElement).closest('[data-x]') && close());
  document.body.append(scrim, pop);
  btn.setAttribute('aria-expanded', 'true');
  place();
  addEventListener('keydown', key, true);
  addEventListener('scroll', scrolled, true);
  addEventListener('resize', place);
  if (sheet) requestAnimationFrame(() => [scrim, pop].forEach((x) => x.classList.add('in')));
  return { pop, sheet, place, close };
}
