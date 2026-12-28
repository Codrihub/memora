// What Mnemo may do without asking, from the most careful to the freest: one setting for every
// chat, picked beside the message box or in Settings.

import { attr, esc } from '../dom';
import { t } from '../i18n';
import { icon } from '../ui/icons';
import type { SelectOption } from '../ui/select';
import type { PermMode } from './api';

export const PERM_MODES: { v: PermMode; label: string; hint: string; icon: string }[] = [
  { v: 'read', label: t('Read only'), hint: t('Never changes notes'), icon: 'eye' },
  { v: 'ask', label: t('Ask first'), hint: t('Asks before every change'), icon: 'shield' },
  { v: 'big', label: t('Ask for big changes'), hint: t('Only small edits go ahead by themselves'), icon: 'review' },
  { v: 'free', label: t('Never ask'), hint: t('Notes change freely; sub-agents still ask'), icon: 'edit' },
  { v: 'auto', label: t('Full auto'), hint: t('Nothing asks, a few sub-agents included'), icon: 'bolt' },
];

export const permMode = (p: string | null | undefined): (typeof PERM_MODES)[number] => PERM_MODES.find((m) => m.v === p) || PERM_MODES[1];

export const permOptions = (): SelectOption[] => PERM_MODES.map((m) => ({ value: m.v, label: m.label, hint: m.hint, lead: `<span class="mn-perm-ld">${icon(m.icon)}</span>` }));

export const permChip = (p: string | null | undefined): string => {
  const m = permMode(p);
  return `${icon(m.icon)}<span class="mn-model-v" title="${attr(m.hint)}">${esc(m.label)}</span>`;
};
