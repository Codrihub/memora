// One note search for every search box (palette, All notes, map finders, pickers): the server's
// ranking from /api/search, instant local name hits while it answers, and one shared result row.

import { apiGet } from './api';
import { esc, safeSnip, useStyles } from './dom';
import { t } from './i18n';
import { allNotes, isBoard, noteTitle, state } from './state';
import { icon } from './ui/icons';
import { markRanges, rankLocal, type MatchKind } from './find-rank';

export { parseFind, type MatchKind } from './find-rank';

export interface FoundNote {
  path: string;
  name: string;
  folder: string;
  /** HTML-escaped text around the match with `<b>` marks (render through `safeSnip`). */
  snippet?: string;
  matched?: MatchKind;
  /** The heading, or the card or lane of a board, that matched. */
  place?: { kind: string; text: string; lane?: string };
}

/** A section of the documentation. */
export interface FoundDoc {
  page: string;
  name: string;
  /** `/docs/<page>#<heading>`. */
  link: string;
  text: string;
}

export interface FindResult {
  /** The query as asked. */
  q: string;
  hits: FoundNote[];
  /** How many notes match in all (the server's count; the local count until it answers). */
  total: number;
  /** The server's answer; false for the instant local hits. */
  final: boolean;
  /** Words nobody wrote, with what they were taken for. */
  corrected?: [string, string][];
  docs?: FoundDoc[];
}

export interface FindOpts {
  /** Most hits (1-100, default 20). */
  limit?: number;
  /** Only notes inside this folder (and its sub folders). */
  folder?: string;
  /** Also the documentation. */
  docs?: boolean;
}

interface ServerResult {
  hits?: FoundNote[];
  total?: number;
  corrected?: [string, string][];
  docs?: FoundDoc[] | null;
}

const TTL = 20_000;
const MAX_CACHED = 40;
const cache = new Map<string, { at: number; tree: unknown; res: FindResult }>();

const keyOf = (q: string, o: FindOpts): string => JSON.stringify([q.trim(), o.limit || 20, o.folder || '', !!o.docs]);

/** The search box's query reduced to what the server sees (trimmed). */
export function findKey(q: string, o: FindOpts = {}): string {
  return keyOf(q, o);
}

/** A cached answer for `q`, when one is fresh. */
export function cachedFind(q: string, o: FindOpts = {}): FindResult | null {
  const c = cache.get(keyOf(q, o));
  return c && Date.now() - c.at < TTL && c.tree === state.tree ? c.res : null;
}

/** The server's ranked notes for `q` (cached for a short while; the tree reloading clears it). */
export async function findNotes(q: string, o: FindOpts = {}): Promise<FindResult> {
  const hit = cachedFind(q, o);
  if (hit) return hit;
  const limit = Math.max(1, Math.min(100, o.limit || 20));
  let url = '/api/search?q=' + encodeURIComponent(q.trim()) + '&limit=' + limit;
  if (o.folder) url += '&folder=' + encodeURIComponent(o.folder);
  if (o.docs) url += '&docs=1';
  const d = await apiGet<ServerResult>(url);
  const hits = (d.hits || []).filter((h) => h && typeof h.path === 'string');
  const res: FindResult = { q, hits, total: typeof d.total === 'number' ? d.total : hits.length, final: true, corrected: d.corrected || [], docs: d.docs || [] };
  cache.set(keyOf(q, o), { at: Date.now(), tree: state.tree, res });
  while (cache.size > MAX_CACHED) cache.delete(cache.keys().next().value as string);
  return res;
}

/** Instant hits from the loaded tree: names, titles and folders, in the server's order. */
export function localFind(q: string, o: FindOpts = {}): FindResult {
  const notes = allNotes().map((n) => ({ ...n, title: noteTitle(n.path) }));
  const hits = rankLocal(notes, q, o.limit || 20, o.folder || '').map(
    (h): FoundNote => ({ path: h.note.path, name: h.note.name, folder: h.note.folder, matched: h.matched }),
  );
  return { q, hits, total: hits.length, final: false };
}

export interface Finder {
  /** Search `q`: local hits at once (unless `instant` is false), the server's after a short pause. */
  run(q: string, instant?: boolean): void;
  /** Drop any answer still on its way. */
  cancel(): void;
}

/** A debounced, cancel-safe search box helper: `show` only ever gets answers for the latest query. */
export function finder(show: (r: FindResult) => void, o: FindOpts & { delay?: number } = {}): Finder {
  let seq = 0;
  let timer = 0;
  return {
    run(q: string, instant = true): void {
      const mine = ++seq;
      clearTimeout(timer);
      if (!q.trim()) return;
      const ready = cachedFind(q, o);
      if (ready) {
        // Never from inside the caller's own paint: answer on the next tick.
        void Promise.resolve().then(() => {
          if (mine === seq) show(ready);
        });
        return;
      }
      if (instant) show(localFind(q, o));
      timer = window.setTimeout(() => {
        findNotes(q, o).then(
          (r) => {
            if (mine === seq) show(r);
          },
          () => {
            // The server could not answer: keep the local hits, but say the list is final.
            if (mine === seq) show({ ...localFind(q, o), final: true });
          },
        );
      }, o.delay ?? 160);
    },
    cancel(): void {
      seq++;
      clearTimeout(timer);
    },
  };
}

/** `text` with the query marked. */
export function markQuery(text: string, q: string): string {
  const ranges = markRanges(text, q);
  if (!ranges.length) return esc(text);
  let out = '';
  let at = 0;
  for (const [a, b] of ranges) {
    out += esc(text.slice(at, a)) + '<mark>' + esc(text.slice(a, b)) + '</mark>';
    at = b;
  }
  return out + esc(text.slice(at));
}

/** Why a note matched, in a word. */
export function matchLabel(kind?: MatchKind): string {
  switch (kind) {
    case 'name':
      return t('Name');
    case 'card':
      return t('Card');
    case 'lane':
      return t('Lane');
    case 'heading':
      return t('Heading');
    case 'path':
      return t('Folder');
    case 'tag':
      return t('Tag');
    case 'content':
      return t('In text');
    default:
      return '';
  }
}

/** `Card in To do`. */
const whyOf = (h: FoundNote): string => (h.matched === 'card' && h.place?.lane ? t('Card in {lane}', { lane: h.place.lane }) : matchLabel(h.matched));

const dirOf = (p: string): string => (p.includes('/') ? p.slice(0, p.lastIndexOf('/')) : '');

const CSS = `
.fd-row.fd-row{display:flex;align-items:flex-start;gap:10px;min-width:0;text-align:start}
.fd-ico{flex:none;display:grid;place-items:center;width:18px;height:20px;color:var(--muted)}
.fd-ico .i{width:16px;height:16px;stroke-width:1.8}
.fd-main{flex:1;min-width:0;display:flex;flex-direction:column;gap:2px}
.fd-title{font-size:14px;font-weight:550;color:var(--fg);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.fd-sub{display:flex;align-items:center;gap:8px;min-width:0;font-size:12px;color:var(--muted)}
.fd-path{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.fd-why{flex:0 1 auto;min-width:0;max-width:60%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;padding:0 6px;border:1px solid var(--line);border-radius:6px;font-size:11px;line-height:17px;font-weight:600;color:var(--text-2,var(--muted))}
.fd-snip{font-size:12.5px;line-height:1.45;color:var(--text-2,var(--muted));overflow:hidden;display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical;overflow-wrap:anywhere}
.fd-row .fd-snip b,.fd-line .fd-snip b{color:var(--fg);font-weight:650}
/* A match is the accent colour, not a filled box, so a one-letter match does not look like a smudge. */
.fd-row.fd-row mark,.fd-line mark{background:none;color:var(--accent);font-weight:650;border-radius:0;padding:0}
.fd-line{display:flex;align-items:baseline;gap:8px;min-width:0;margin-top:2px;font-size:12px;color:var(--muted)}
.fd-line .fd-snip{flex:1;min-width:0;-webkit-line-clamp:1}
.fd-row>:last-child:not(.fd-main){align-self:center}
@media (max-width:760px){.fd-title{font-size:14.5px}.fd-snip{-webkit-line-clamp:1}}
`;

/** Load the shared row styles (once). */
export function useFindStyles(): void {
  useStyles('fd-css', CSS);
}

export interface RowOpts {
  /** Replaces the note or board icon (a map's color dot, say). */
  lead?: string;
  /** Extra markup after the folder line (tags). */
  extra?: string;
  /** Leave the snippet out. */
  noSnippet?: boolean;
}

/** The inside of one result row: icon, title with the match marked, folder path, why it matched
 *  and the snippet. The caller's element gets the class `fd-row` and handles clicks and keys. */
export function noteRowHtml(h: FoundNote, q: string, o: RowOpts = {}): string {
  useFindStyles();
  const dir = dirOf(h.path);
  const where = dir ? dir.split('/').join(' / ') : t('Top level');
  const why = whyOf(h);
  const lead = o.lead ?? `<span class="fd-ico">${icon(isBoard(h.path) ? 'kanban' : 'note')}</span>`;
  const snip = !o.noSnippet && h.snippet ? `<span class="fd-snip" dir="auto">${safeSnip(h.snippet)}</span>` : '';
  return `${lead}<span class="fd-main"><span class="fd-title" dir="auto">${markQuery(noteTitle(h.path) || h.name, q)}</span><span class="fd-sub"><span class="fd-path" dir="auto">${
    h.matched === 'path' ? markQuery(where, q) : esc(where)
  }</span>${why ? `<span class="fd-why">${esc(why)}</span>` : ''}${o.extra || ''}</span>${snip}</span>`;
}

/** One line for rows that keep their own look (the All notes list): why it matched and the snippet. */
export function matchLineHtml(h: FoundNote): string {
  useFindStyles();
  const why = whyOf(h);
  if (!why && !h.snippet) return '';
  return `<span class="fd-line">${why ? `<span class="fd-why">${esc(why)}</span>` : ''}${
    h.snippet ? `<span class="fd-snip" dir="auto">${safeSnip(h.snippet)}</span>` : ''
  }</span>`;
}
