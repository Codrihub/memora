// Small vault UI primitives: context menu, undo toast, inline rename and dialogs.

import { el, esc, attr } from '../dom';
import { t } from '../i18n';
import { Modal } from '../modal';
import { notify } from '../toast';
import { SWATCH_COLORS } from '../icons';
import { colorPickHTML, wireColorPick } from '../ui/color-pick';
import { I, FOLDER_ICONS, folderGlyph, folderIconKey } from './icons';
import { openMenu as openSheetMenu } from '../control/ui';

const PHONE = '(max-width: 760px)';

export interface MenuItem {
  label: string;
  icon?: string;
  hint?: string;
  /** A second, quieter line under the label (the item then shows its icon in a tile). */
  desc?: string;
  danger?: boolean;
  disabled?: boolean;
  run?: () => void;
  sep?: boolean;
  /** A row of colour swatches (with "none" first and "Custom…" last) instead of a button. */
  swatch?: { value: string; pick: (color: string) => void; custom?: () => void };
}

let menuEl: HTMLElement | null = null;
let menuCleanup: (() => void) | null = null;

function closeMenu(): void {
  if (menuCleanup) menuCleanup();
  menuCleanup = null;
  menuEl?.remove();
  menuEl = null;
}

/** Open a menu at a point (mouse) or under an element (keyboard); `title` names what it acts on
 *  in the heading of the phone sheet. */
export function openMenu(items: MenuItem[], at: { x: number; y: number } | HTMLElement, title?: string): void {
  closeMenu();
  const prevFocus = document.activeElement as HTMLElement | null;
  // Phones get the app's bottom-sheet menu; a row of colour swatches has no place in it, so
  // such a menu keeps this popover.
  if (window.matchMedia(PHONE).matches && !items.some((it) => it.swatch)) {
    openSheetMenu(at instanceof HTMLElement ? at : prevFocus || document.body, items, { title });
    return;
  }
  const m = el('div', 'vx-menu');
  m.setAttribute('role', 'menu');
  for (const it of items) {
    if (it.sep) {
      m.appendChild(el('div', 'vx-menu-sep'));
      continue;
    }
    if (it.swatch) {
      const sw = it.swatch;
      const cur = (sw.value || '').toLowerCase();
      const row = el('div', 'vx-menu-sw');
      row.setAttribute('role', 'group');
      row.setAttribute('aria-label', it.label);
      const colors = ['', ...SWATCH_COLORS];
      row.innerHTML = `<span class="vx-menu-sw-l">${it.icon || ''}<span>${esc(it.label)}</span></span><span class="vx-menu-sw-row">${colors
        .map(
          (c) =>
            `<button type="button" class="vx-sw${c ? '' : ' none'}" role="menuitemradio" aria-checked="${c.toLowerCase() === cur}" data-c="${attr(c)}" aria-label="${attr(
              c ? c : t('No color'),
            )}" title="${attr(c ? c : t('No color'))}"${c ? ` style="--c:${attr(c)}"` : ''}></button>`,
        )
        .join('')}${
        sw.custom
          ? `<button type="button" class="vx-sw more${cur && !colors.includes(cur) ? ' on' : ''}" role="menuitem" data-more aria-label="${attr(t('Custom color…'))}" title="${attr(
              t('Custom color…'),
            )}"${cur && !colors.includes(cur) ? ` style="--c:${attr(cur)}"` : ''}></button>`
          : ''
      }</span>`;
      row.querySelectorAll<HTMLButtonElement>('button').forEach((b) => {
        b.onclick = (e) => {
          e.stopPropagation();
          closeMenu();
          if (b.dataset.more != null) sw.custom?.();
          else sw.pick(b.dataset.c || '');
        };
      });
      m.appendChild(row);
      continue;
    }
    const b = el(
      'button',
      'vx-menu-item' + (it.danger ? ' danger' : '') + (it.desc ? ' rich' : ''),
      it.desc
        ? `<span class="vx-menu-tile">${it.icon || ''}</span><span class="vx-menu-txt"><span class="vx-menu-label">${esc(it.label)}</span><small>${esc(it.desc)}</small></span>${
            it.hint ? `<kbd>${esc(it.hint)}</kbd>` : ''
          }`
        : `${it.icon || '<span class="vx-i"></span>'}<span class="vx-menu-label">${esc(it.label)}</span>${it.hint ? `<kbd>${esc(it.hint)}</kbd>` : ''}`,
    );
    b.setAttribute('role', 'menuitem');
    b.disabled = !!it.disabled;
    b.onclick = (e) => {
      e.stopPropagation();
      closeMenu();
      it.run?.();
    };
    m.appendChild(b);
  }
  document.body.appendChild(m);
  menuEl = m;
  let x: number;
  let y: number;
  if (at instanceof HTMLElement) {
    const r = at.getBoundingClientRect();
    x = r.left + 12;
    y = r.bottom + 2;
  } else {
    x = at.x;
    y = at.y;
  }
  const mw = m.offsetWidth;
  const mh = m.offsetHeight;
  x = Math.max(6, Math.min(x, window.innerWidth - mw - 6));
  y = y + mh > window.innerHeight - 6 ? Math.max(6, y - mh) : y;
  m.style.left = x + 'px';
  m.style.top = y + 'px';
  const buttons = Array.from(m.querySelectorAll<HTMLButtonElement>('button:not(:disabled)'));
  buttons[0]?.focus();

  const onKey = (e: KeyboardEvent): void => {
    const i = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      closeMenu();
      prevFocus?.focus();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      buttons[(i + 1) % buttons.length]?.focus();
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      buttons[(i - 1 + buttons.length) % buttons.length]?.focus();
    } else if (e.key === 'Tab') {
      closeMenu();
    }
  };
  const onDown = (e: Event): void => {
    if (!m.contains(e.target as Node)) closeMenu();
  };
  document.addEventListener('keydown', onKey, true);
  setTimeout(() => document.addEventListener('pointerdown', onDown, true), 0);
  window.addEventListener('blur', closeMenu);
  window.addEventListener('resize', closeMenu);
  menuCleanup = () => {
    document.removeEventListener('keydown', onKey, true);
    document.removeEventListener('pointerdown', onDown, true);
    window.removeEventListener('blur', closeMenu);
    window.removeEventListener('resize', closeMenu);
  };
}

/** Empty state: one icon, a short title, one sentence, at most one action. */
export function emptyState(icon: string, title: string, text: string, extra = ''): string {
  return `<div class="vx-empty">${icon}<b>${esc(title)}</b><p>${text}</p>${extra}</div>`;
}

export function undoToast(
  msg: string,
  undo: (() => void | Promise<void>) | null,
  kind: 'ok' | 'err' | 'info' = 'ok',
  ms = 7000,
): void {
  notify(msg, kind, ms, undo ? { label: t('Undo'), icon: I.undo, run: undo } : undefined);
}

/** Swap `target` for a text input; resolves the new value or null when cancelled. */
export function inlineEdit(target: HTMLElement, value: string): Promise<string | null> {
  return new Promise((resolve) => {
    const input = el('input', 'vx-rename') as HTMLInputElement;
    input.value = value;
    input.spellcheck = false;
    input.setAttribute('aria-label', t('New name'));
    const prev = target.innerHTML;
    target.innerHTML = '';
    target.appendChild(input);
    input.focus();
    input.select();
    let done = false;
    const finish = (v: string | null): void => {
      if (done) return;
      done = true;
      target.innerHTML = prev;
      resolve(v);
    };
    input.onkeydown = (e) => {
      e.stopPropagation();
      if (e.key === 'Enter') {
        e.preventDefault();
        finish(input.value.trim() || null);
      } else if (e.key === 'Escape') {
        e.preventDefault();
        finish(null);
      }
    };
    input.onblur = () => finish(input.value.trim() && input.value.trim() !== value ? input.value.trim() : null);
    input.onclick = (e) => e.stopPropagation();
    input.ondblclick = (e) => e.stopPropagation();
    input.onpointerdown = (e) => e.stopPropagation();
    input.draggable = false;
  });
}

/** Folder color and icon. */
export function folderLookDialog(
  folder: string,
  color: string,
  icon: string,
  save: (patch: { color?: string; icon?: string }) => void,
): void {
  const box = el('div', 'vx-look');
  const presets = Object.keys(FOLDER_ICONS);
  const known = icon ? folderIconKey(icon) : '';
  const emoji = icon && !known ? icon : '';
  box.innerHTML = `<div class="vx-look-prev"><span class="vx-look-ico"></span><b>${esc(folder.split('/').pop() || folder)}</b><small>${esc(folder)}</small></div>
  <div class="vx-look-label">${t('Color')}</div>${colorPickHTML('vxLookColor', color, { auto: true, presets: SWATCH_COLORS })}
  <div class="vx-look-label" style="margin-top:14px">${t('Icon')}</div><div class="vx-icons">${['', ...presets]
    .map(
      (k) =>
        `<button type="button" class="vx-iconpick${k === known || (!k && !icon) ? ' on' : ''}" data-i="${attr(k)}" title="${attr(k || t('default'))}" aria-label="${attr(t('Icon {name}', { name: k || t('default') }))}">${folderGlyph(k, false)}</button>`,
    )
    .join('')}</div>
  <label class="vx-look-emoji"><span>${t('Or any emoji')}</span><input type="text" maxlength="4" value="${attr(emoji)}" placeholder="${attr(t('e.g. 🚀'))}" aria-label="${attr(t('Emoji icon'))}"></label>`;
  const cur = { color: color || '', icon: icon || '' };
  const ico = box.querySelector<HTMLElement>('.vx-look-ico')!;
  const paint = (): void => {
    const c = cur.color || 'var(--muted)';
    ico.innerHTML = folderGlyph(cur.icon, false);
    ico.style.color = c;
    box.querySelectorAll<HTMLElement>('.vx-iconpick').forEach((b) => {
      b.classList.toggle('on', (b.dataset.i || '') === (cur.icon ? folderIconKey(cur.icon) : ''));
      b.style.color = c;
    });
  };
  const emojiIn = box.querySelector<HTMLInputElement>('.vx-look-emoji input')!;
  box.querySelectorAll<HTMLButtonElement>('.vx-iconpick').forEach((b) => {
    b.onclick = () => {
      cur.icon = b.dataset.i || '';
      emojiIn.value = '';
      paint();
    };
  });
  emojiIn.oninput = () => {
    cur.icon = emojiIn.value.trim();
    paint();
  };
  Modal.open({
    title: t('Folder look'),
    sub: t('Color and icon for the folder and its region in the brain'),
    body: box,
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      {
        label: t('Save'),
        cls: 'primary',
        run: () => {
          Modal.close();
          save({ color: cur.color, icon: cur.icon });
        },
      },
    ],
    onOpen: (b) => {
      wireColorPick(b, 'vxLookColor', (v) => {
        cur.color = v;
        paint();
      });
      paint();
    },
  });
}

/** Ask for a name. */
export function promptName(title: string, label: string, value: string, run: (v: string) => void): void {
  Modal.open({
    title,
    body: Modal.field(label, 'vxName', { value }),
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      {
        label: t('OK'),
        cls: 'primary',
        run: (body) => {
          const v = body.querySelector<HTMLInputElement>('#vxName')?.value.trim() || '';
          if (!v) return;
          Modal.close();
          run(v);
        },
      },
    ],
    onOpen: (body) => {
      const input = body.querySelector<HTMLInputElement>('#vxName');
      if (input) {
        input.onkeydown = (e) => {
          if (e.key === 'Enter') {
            e.preventDefault();
            const v = input.value.trim();
            if (!v) return;
            Modal.close();
            run(v);
          }
        };
      }
    },
  });
}
