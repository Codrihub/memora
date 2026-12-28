// What an order is called: "Title, A to Z".

import { t } from '../i18n';
import type { Order, SortKey } from './sort-model';

const NAMES: Record<SortKey, string> = {
  updated: t('Last updated'),
  created: t('Created'),
  title: t('Title'),
  name: t('File name'),
  folder: t('Folder'),
  size: t('Size'),
};

/** "Newest first" and the other way round, for what is sorted. */
export const way = (k: SortKey, d: 1 | -1): string =>
  k === 'updated' || k === 'created' ? (d < 0 ? t('Newest first') : t('Oldest first')) : k === 'size' ? (d < 0 ? t('Largest first') : t('Smallest first')) : d < 0 ? t('Z to A') : t('A to Z');

export const sortName = (k: SortKey): string => NAMES[k];
/** "Title, A to Z". */
export const orderWords = (o: Order): string => `${NAMES[o.k]}, ${way(o.k, o.d)}`;
