// One navigation model for every menu: the sidebar (its rail of icons and the panels beside it),
// the account menu and the phone's bottom bar with its More sheet.

import { t } from '../i18n';
import type { Page } from '../state';

export interface NavGroup {
  id: 'workspace' | 'agents' | 'system';
  label: string;
  pages: Page[];
}

/** Every page, grouped as people think of them (the More sheet and the account menu). */
export const NAV_GROUPS: NavGroup[] = [
  { id: 'workspace', label: t('Workspace'), pages: ['home', 'vault', 'boards', 'tags', 'brain', 'needs', 'outside'] },
  { id: 'agents', label: t('Agents'), pages: ['assistant', 'schedules', 'logs', 'keys', 'approvals', 'relay'] },
  { id: 'system', label: t('System'), pages: ['webhooks', 'tools', 'access', 'settings', 'trash'] },
];

/** The icons of the sidebar's rail: the areas, then the two pages where things wait for the owner.
 *  A new page belongs in a panel, not here. */
export const RAIL: Page[] = ['home', 'vault', 'brain', 'assistant', 'keys', 'webhooks', 'needs', 'outside'];

export type PanelId = 'library' | 'mnemo' | 'agents' | 'webhooks';

/** The panels beside the rail: the pages listed at their top. Under them the Library has the pinned
 *  notes and the folders, Agents the agents themselves, Webhooks the webhooks. Mnemo's is its
 *  chat list; there the rail has Mnemo's own icons (sidebar.ts), in the same places. */
export const PANELS: Record<PanelId, { label: string; pages: Page[] }> = {
  library: { label: t('Library'), pages: ['vault', 'boards', 'tags', 'trash'] },
  mnemo: { label: t('Chats'), pages: [] },
  agents: { label: t('Agents'), pages: ['keys', 'approvals', 'relay', 'logs', 'access', 'tools'] },
  webhooks: { label: t('Webhooks'), pages: ['webhooks'] },
};

/** A page's name in a menu, where its own is too long for a row or says less than it could. */
export const MENU_LABEL: Partial<Record<Page, string>> = { outside: t('Outside Memora') };

/** The rail's icons that stand for a panel (Mnemo's opens Mnemo). */
export const PANEL_OF_ICON: Partial<Record<Page, PanelId>> = { vault: 'library', keys: 'agents', webhooks: 'webhooks' };

/** Every page the sidebar reaches. */
export const SIDEBAR_PAGES: Page[] = [...new Set<Page>([...RAIL, ...PANELS.library.pages, 'schedules', ...PANELS.agents.pages, 'settings'])];

/** Phones: the bottom bar's destinations; every other page is in More. */
export const TAB_PAGES: Page[] = ['home', 'vault', 'brain', 'boards'];

/** The page a nav entry stands for while `page` is open (Graph and Canvas are modes of Brain). */
export function navPage(page: Page): Page {
  return page === 'graph' || page === 'canvas' ? 'brain' : page;
}

/** The panel a page belongs to; null leaves the one on screen (Settings, Documentation). */
export function panelOf(page: Page): PanelId | null {
  if (page === 'settings' || page === 'docs') return null;
  if (['assistant', 'chats', 'mnemolog', 'schedules'].includes(page)) return 'mnemo';
  if (page === 'webhooks') return 'webhooks';
  return PANELS.agents.pages.includes(page) ? 'agents' : 'library';
}

/** The rail icon that lights up for a page. */
export function railPage(page: Page): Page {
  const p = navPage(page);
  if (RAIL.includes(p) || p === 'settings' || p === 'docs') return p;
  const panel = panelOf(p);
  return panel === 'agents' ? 'keys' : panel === 'mnemo' ? 'assistant' : 'vault';
}
