// The bell in the top bar: the main switch of the agent pop-ups. Agents silenced one by one in
// Settings stay silent when it is turned back on.

import { $ } from '../dom';
import { on } from '../bus';
import { t } from '../i18n';
import { setToastsOff, toastPrefs } from '../storage';
import { toast } from '../toast';
import { icon } from './icons';

const stateText = (): string => (toastPrefs.off ? t('Agent pop-ups are off') : t('Agent pop-ups are on'));

function paint(): void {
  const b = $('#bellBtn');
  b.innerHTML = icon(toastPrefs.off ? 'bellOff' : 'bell');
  b.title = stateText();
  b.setAttribute('aria-checked', String(!toastPrefs.off));
}

export function initBell(): void {
  $('#bellBtn').onclick = () => {
    setToastsOff(!toastPrefs.off);
    toast(stateText(), 'ok', 1800);
  };
  on('toasts', paint);
  paint();
}
