// The note search ranking, as the server ranks (crates/core/src/search.rs), for the instant
// local hits shown while the server's answer is on its way. Pure: no DOM, no fetch.
//
// Query: plain words plus `#tag` / `tag:x` and `in:folder` / `folder:x` (`in:"two words"`).
// Locally only names and folders are known, so tag filters wait for the server.

export type MatchKind = 'name' | 'card' | 'lane' | 'heading' | 'path' | 'tag' | 'content';

export interface FindQuery {
  /** The text without filters, lower case, spaces collapsed. */
  phrase: string;
  words: string[];
  tags: string[];
  folders: string[];
}

const FILTER = /(?:^|\s)(?:(?:tag:|#)([\p{L}\p{N}_/-]+)|(?:in|folder):(?:"([^"]*)"?|(\S*)))/gu;

export function parseFind(raw: string): FindQuery {
  const q = raw.trim().toLowerCase();
  const out: FindQuery = { phrase: '', words: [], tags: [], folders: [] };
  for (const m of q.matchAll(FILTER)) {
    if (m[1] !== undefined) {
      const tag = m[1].replace(/^\/+|\/+$/g, '');
      if (tag && !out.tags.includes(tag)) out.tags.push(tag);
    } else {
      const f = (m[2] ?? m[3] ?? '').trim().replace(/^\/+|\/+$/g, '');
      if (f && !out.folders.includes(f)) out.folders.push(f);
    }
  }
  out.phrase = q.replace(FILTER, ' ').split(/\s+/).filter(Boolean).join(' ');
  for (const w of out.phrase.split(/[^\p{L}\p{N}_/-]+/u)) {
    if (w && !out.words.includes(w)) out.words.push(w);
  }
  if (!out.words.length && out.phrase) out.words.push(out.phrase);
  return out;
}

export interface LocalNote {
  path: string;
  /** File name without `.md`. */
  name: string;
  title?: string;
  mtime?: number;
}

export interface LocalHit<N extends LocalNote = LocalNote> {
  note: N;
  matched: MatchKind;
  tier: number;
}

const dirOf = (p: string): string => (p.includes('/') ? p.slice(0, p.lastIndexOf('/')) : '');

function nameTier(name: string, q: FindQuery): number {
  if (!name) return -1;
  if (name === q.phrase || name.replace(/[_-]/g, ' ') === q.phrase) return 0;
  if (name.startsWith(q.phrase)) return 1;
  if (name.includes(q.phrase)) return 2;
  if (q.words.every((w) => name.includes(w))) return 3;
  return -1;
}

/** Notes whose name, title or folder match `raw`, in the server's order for those tiers. */
export function rankLocal<N extends LocalNote>(notes: N[], raw: string, limit = 20, scope = ''): LocalHit<N>[] {
  const q = parseFind(raw);
  // Tags are not known here: the server answers those queries.
  if (q.tags.length || (!q.words.length && !q.folders.length)) return [];
  const sc = scope.replace(/^\/+|\/+$/g, '').toLowerCase();
  const out: LocalHit<N>[] = [];
  for (const n of notes) {
    const pl = n.path.toLowerCase();
    if (sc && sc !== 'root' && !pl.startsWith(sc + '/')) continue;
    const dir = dirOf(pl);
    if (!q.folders.every((f) => dir.includes(f) || (!dir && (f === 'root' || f === '/')))) continue;
    if (!q.words.length) {
      out.push({ note: n, matched: 'path', tier: 0 });
      continue;
    }
    const tiers = [nameTier(n.name.toLowerCase(), q), nameTier((n.title || '').toLowerCase(), q)].filter((x) => x >= 0);
    if (tiers.length) out.push({ note: n, matched: 'name', tier: Math.min(...tiers) });
    else if (dir && (dir.includes(q.phrase) || q.words.every((w) => dir.includes(w)))) out.push({ note: n, matched: 'path', tier: 4 });
  }
  out.sort(
    (a, b) =>
      a.tier - b.tier ||
      [...a.note.name].length - [...b.note.name].length ||
      (b.note.mtime || 0) - (a.note.mtime || 0) ||
      (a.note.path < b.note.path ? -1 : a.note.path > b.note.path ? 1 : 0),
  );
  return out.slice(0, limit);
}

/** Where to mark the query in `text`: the phrase, else each word; [start, end) pairs, sorted. */
export function markRanges(text: string, raw: string): [number, number][] {
  const q = parseFind(raw);
  const low = text.toLowerCase();
  // Lower-casing can change the length; then positions would not line up.
  if (!q.phrase || low.length !== text.length) return [];
  const at = low.indexOf(q.phrase);
  if (at >= 0) return [[at, at + q.phrase.length]];
  const out: [number, number][] = [];
  for (const w of q.words) {
    // Short words only where one begins: the `a` of a question is not every `a`.
    let i = low.indexOf(w);
    while (w.length < 3 && i > 0 && /[\p{L}\p{N}]/u.test(low[i - 1])) i = low.indexOf(w, i + 1);
    if (i >= 0 && (w.length > 1 || q.words.length === 1)) out.push([i, i + w.length]);
  }
  out.sort((a, b) => a[0] - b[0]);
  // Drop overlaps.
  return out.filter((r, i) => i === 0 || r[0] >= out[i - 1][1]);
}
