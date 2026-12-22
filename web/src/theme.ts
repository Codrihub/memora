// Per-device theme choice; the inline script in index.page.ts applies it before first paint.

import { t } from './i18n';

export type ThemePref = 'dark' | 'light' | 'system';

const KEY = 'memora.theme';
const LIGHT_QUERY = '(prefers-color-scheme: light)';

let watching = false;

/** Missing or invalid means system. */
export function themePref(): ThemePref {
  try {
    const v = localStorage.getItem(KEY);
    if (v === 'dark' || v === 'light' || v === 'system') return v;
  } catch {
    /* storage can be unavailable in private mode */
  }
  return 'system';
}

function systemTheme(): 'dark' | 'light' {
  try {
    return window.matchMedia(LIGHT_QUERY).matches ? 'light' : 'dark';
  } catch {
    return 'dark';
  }
}

let barColor = '';

/** The colour a phone gives its status bar while a page has its own look ('' for the theme's). */
export function setBarColor(color: string): void {
  if (color === barColor) return;
  barColor = color;
  applyTheme();
}

export function applyTheme(): void {
  const pref = themePref();
  const theme = pref === 'system' ? systemTheme() : pref;
  document.documentElement.dataset.theme = theme;
  const meta = document.querySelector('meta[name="theme-color"]');
  if (meta) meta.setAttribute('content', barColor || (theme === 'light' ? '#f4f6fa' : '#070706'));
  if (!watching) {
    watching = true;
    try {
      window.matchMedia(LIGHT_QUERY).addEventListener('change', () => {
        if (themePref() === 'system') applyTheme();
      });
    } catch {
      /* old browsers without matchMedia listeners keep the boot value */
    }
  }
}

export function setThemePref(pref: ThemePref): void {
  const root = document.documentElement;
  root.classList.add('theme-anim');
  window.setTimeout(() => root.classList.remove('theme-anim'), 420);
  try {
    localStorage.setItem(KEY, pref);
  } catch {
    /* the choice still applies to this page */
  }
  applyTheme();
  window.dispatchEvent(new CustomEvent('memora:theme', { detail: pref }));
}

const ORDER: ThemePref[] = ['dark', 'light', 'system'];

export function cycleTheme(): ThemePref {
  const next = ORDER[(ORDER.indexOf(themePref()) + 1) % ORDER.length];
  setThemePref(next);
  return next;
}

export const THEME_LABEL: Record<ThemePref, string> = { dark: t('Dark'), light: t('Light'), system: t('System') };
export const THEME_ICON: Record<ThemePref, string> = { dark: 'moon', light: 'sun', system: 'monitor' };
