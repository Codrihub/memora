import { SWATCH_COLORS as FOLDER_FALLBACK } from './icons.ts';
import { lang, t, tn } from './i18n';

/** Date locale that matches the interface language. */
function loc(): string {
  const l = lang();
  return l === 'id' ? 'id-ID' : l === 'zh' ? 'zh-CN' : 'en-US';
}

export function fmtTs(ts?: number | null): string {
  if (!ts) return '-';
  return new Date(Number(ts) * 1000).toLocaleString(loc(), {
    day: '2-digit',
    month: 'short',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

export function relTs(ts?: number | null): string {
  if (!ts) return '-';
  const s = Date.now() / 1000 - Number(ts);
  if (s < 60) return t('just now');
  if (s < 3600) return tn(Math.floor(s / 60), '{n} minute ago', '{n} minutes ago');
  if (s < 86400) return tn(Math.floor(s / 3600), '{n} hour ago', '{n} hours ago');
  if (s < 2592000) return tn(Math.floor(s / 86400), '{n} day ago', '{n} days ago');
  return new Date(Number(ts) * 1000).toLocaleDateString(loc(), { day: 'numeric', month: 'short', year: 'numeric' });
}

/** The clock time of something said: 14:05 today, Yesterday 14:05, 20 Nov, 14:05 before that
 *  (with the year once it is another one), written as the interface language writes it. */
export function clockTs(ts: number, now = Date.now()): string {
  const at = new Date(ts * 1000);
  const today = new Date(now);
  const day = (d: Date, back = 0): number => new Date(d.getFullYear(), d.getMonth(), d.getDate() - back).getTime();
  const locale = `${lang()}-u-ca-gregory-nu-latn`;
  const time: Intl.DateTimeFormatOptions = { hour: '2-digit', minute: '2-digit' };
  if (day(at) === day(today)) return at.toLocaleTimeString(locale, time);
  if (day(at) === day(today, 1)) return `${t('Yesterday')} ${at.toLocaleTimeString(locale, time)}`;
  const year: Intl.DateTimeFormatOptions = at.getFullYear() === today.getFullYear() ? {} : { year: 'numeric' };
  return at.toLocaleString(locale, { day: 'numeric', month: 'short', ...year, ...time });
}

export function dayLabel(ts?: number | null): string {
  return new Date(Number(ts) * 1000).toLocaleDateString(loc(), {
    weekday: 'short',
    day: 'numeric',
    month: 'short',
    year: 'numeric',
  });
}

/** A calendar day (`2026-12-25`) as people write it. */
export function shortDay(day: string): string {
  return new Date(`${day}T00:00:00`).toLocaleDateString(loc(), { day: 'numeric', month: 'short' });
}

export function trunc(value: unknown, n: number): string {
  const s = String(value == null ? '' : value);
  return s.length > n ? s.slice(0, n - 1) + '...' : s;
}

export function folderOf(p?: string | null): string {
  const parts = String(p || '').split('/');
  return parts.length > 1 ? parts[0] : 'Root';
}

export function noteName(p?: string | null): string {
  return String(p || '')
    .split('/')
    .pop()!
    .replace(/\.md$/, '');
}

export function stemTitle(stem: string): string {
  return stem.replace(/_/g, ' ').trim() || stem;
}

export function hashColor(s?: string | null): string {
  let h = 0;
  const v = String(s || '');
  for (let i = 0; i < v.length; i++) h = (h * 31 + v.charCodeAt(i)) >>> 0;
  return FOLDER_FALLBACK[h % FOLDER_FALLBACK.length];
}

export function debounce<A extends unknown[]>(fn: (...a: A) => void, ms: number): (...a: A) => void {
  let t: number | undefined;
  return (...a: A) => {
    clearTimeout(t);
    t = setTimeout(() => fn(...a), ms);
  };
}

/** Frontmatter `tags:` plus inline #tags, de-duplicated. */
export function parseTags(content?: string | null): string[] {
  const out = new Set<string>();
  const src = content || '';
  const fm = /(?:^|\n)tags\s*:\s*(.*)/i.exec(src);
  if (fm) {
    fm[1]
      .replace(/[\[\]'"]/g, ' ')
      .split(/[,\s]+/)
      .map((t) => t.replace(/^#/, '').trim())
      .filter(Boolean)
      .forEach((t) => out.add(t));
  }
  // The braces of a highlight hold a colour (`=={#60a5fa}`), not a tag.
  (src.replace(/==\{[^{}\n]*\}/g, '==').match(/(^|\s)#([A-Za-z0-9_][\w/-]{1,48})/g) || []).forEach((m) =>
    out.add(m.trim().replace(/^#/, '')),
  );
  return Array.from(out);
}

/** Targets of [[wikilink]], [[target|label]] and table-safe [[target\|label]] references. */
export function wikilinks(content?: string | null): string[] {
  const raw = String(content || '').match(/\[\[([^\]|]+)(?:\|[^\]]+)?\]\]/g) || [];
  return Array.from(
    new Set(
      raw
        .map((m) =>
          m
            .replace(/^\[\[|\]\]$/g, '')
            .split('|')[0]
            .replace(/\\$/, '')
            .trim(),
        )
        .filter(Boolean),
    ),
  );
}

export function fmtBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1048576) return `${(n / 1024).toFixed(n < 10240 ? 1 : 0)} KB`;
  // One digit after the point as long as it says something, the same on every page.
  if (n < 1073741824) return `${(n / 1048576).toFixed(n < 104857600 ? 1 : 0)} MB`;
  return `${(n / 1073741824).toFixed(1)} GB`;
}
