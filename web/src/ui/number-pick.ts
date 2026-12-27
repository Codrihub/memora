// A number picked from the usual ones, or typed: a choice like the others that turns into a text
// field for "Another number".

import { esc, useStyles } from '../dom';
import { t } from '../i18n';
import { icon } from './icons';
import { createSelect, type SelectOption } from './select';

interface NumberPick {
  el: HTMLElement;
  /** The number; null when what was typed is none. */
  read: () => number | null;
  /** The first options may say something else now. */
  refresh: () => void;
}

export function numberPick(cfg: {
  label: string;
  value: number;
  usual: number[];
  show: (n: number) => string;
  parse: (text: string) => number | null;
  /** Before the numbers, their values numbers too. */
  first?: () => SelectOption[];
  /** Another one was picked, or typed. */
  onChange?: () => void;
}): NumberPick {
  useStyles('number-pick-css', '.np small{flex:none;margin-inline-start:auto;font-size:12.5px;color:var(--muted)}.np .i{flex:none;width:16px;height:16px;color:var(--muted)}');
  const first = (): SelectOption[] => cfg.first?.() || [];
  const all = (): SelectOption[] => {
    const lead = first();
    const taken = new Set(lead.map((o) => Number(o.value)));
    const nums = [...new Set([...cfg.usual, cfg.value])].filter((n) => !taken.has(n)).sort((a, b) => a - b);
    return [...lead, ...nums.map((n) => ({ value: String(n), label: cfg.show(n) })), { value: 'own', label: t('Another number') }];
  };
  const own = document.createElement('input');
  own.className = 'ui-input';
  own.type = 'text';
  own.setAttribute('aria-label', cfg.label);
  own.oninput = () => cfg.onChange?.();
  const sel = createSelect({
    options: all(),
    value: String(cfg.value),
    label: cfg.label,
    className: 'np',
    render: (o) => `<span class="ui-sel-v">${esc(o?.label || '')}</span>${o?.hint ? `<small>${esc(o.hint)}</small>` : ''}${icon('chev-down')}`,
    onChange: (v) => {
      if (v !== 'own') return void window.setTimeout(() => cfg.onChange?.());
      own.placeholder = cfg.show(cfg.usual[0]);
      sel.el.replaceWith(own);
      own.focus();
      cfg.onChange?.();
    },
  });
  return {
    el: sel.el,
    read: () => (sel.value === 'own' ? cfg.parse(own.value) : Number(sel.value)),
    refresh: () => sel.setOptions(all(), sel.value),
  };
}
