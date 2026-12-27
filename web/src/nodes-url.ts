// Addresses of notes (/node/<path>) and folders (/nodes/<path>): one encoder and one strict parser
// for both, so a link the app writes always reads back as the same path and nothing else.
// Pure (no DOM), so the rules are tested on their own (scripts/nodes-url.test.ts).

import type { Page } from './state';

// eslint-disable-next-line no-control-regex
const CONTROL = /[\u0000-\u001f\u007f]/;

/** Longest vault path an address may name. */
export const MAX_PATH = 1024;

/** A vault-relative path, or null when it is unsafe or malformed: no leading slash, backslash,
 *  drive letter, control character, empty segment, `.` or `..`. */
export function safeNodePath(raw: string): string | null {
  if (!raw || raw.length > MAX_PATH) return null;
  if (raw.startsWith('/') || raw.includes('\\') || CONTROL.test(raw) || /^[a-zA-Z]:/.test(raw)) return null;
  const parts = raw.split('/');
  for (const p of parts) {
    if (!p || p === '.' || p === '..' || CONTROL.test(p)) return null;
  }
  return parts.join('/');
}

/** Decode the path part of an address segment by segment. A segment that does not decode, or that
 *  decodes to a separator (an encoded `/`), makes the whole path unreadable (null). */
export function decodePath(rest: string): string | null {
  if (!rest || rest.length > MAX_PATH * 3) return null;
  const out: string[] = [];
  for (const s of rest.split('/')) {
    let d: string;
    try {
      d = decodeURIComponent(s);
    } catch {
      return null;
    }
    if (d.includes('/') || d.includes('\\')) return null;
    out.push(d);
  }
  return safeNodePath(out.join('/'));
}

const encodePath = (path: string): string => path.split('/').map(encodeURIComponent).join('/');

/** The address of the note at `path`. */
export function nodeUrl(path: string): string {
  return '/node/' + encodePath(path);
}

/** The address of `folder` on the Notes page (`''` is the top level: /nodes). */
export function folderUrl(folder: string): string {
  return folder ? '/nodes/' + encodePath(folder) : '/nodes';
}

/** The Notes page's tabs; the address names every tab but the default one. */
export type NotesView = 'nodes' | 'folders' | 'structure';

export function viewOf(v: string | null | undefined): NotesView {
  return v === 'folders' || v === 'nodes' ? v : 'structure';
}

/** `/nodes/<folder>` plus `?view=` for the Folders and Notes tabs. */
export function notesUrl(folder: string, view: NotesView = 'structure'): string {
  return folderUrl(folder) + (view === 'structure' ? '' : '?view=' + view);
}

export type NodesAddress =
  | { kind: 'node'; path: string }
  | { kind: 'folder'; path: string }
  | { kind: 'bad'; of: 'node' | 'folder'; label: string };

/** Read a /node/... or /nodes... pathname (trailing slashes already trimmed); null when it is
 *  neither. `bad` keeps a readable label of what was asked for (text only, never markup). */
export function parseNodesPath(pathname: string): NodesAddress | null {
  if (pathname === '/nodes') return { kind: 'folder', path: '' };
  const node = pathname.startsWith('/node/');
  const folder = pathname.startsWith('/nodes/');
  if (!node && !folder) return null;
  const rest = pathname.slice(node ? 6 : 7);
  const path = decodePath(rest);
  if (path) return { kind: node ? 'node' : 'folder', path };
  return { kind: 'bad', of: node ? 'node' : 'folder', label: readable(rest) };
}

/** A malformed address as text a person can read: decoded where it decodes, control characters
 *  dropped, cut to a sane length. */
export function readable(rest: string): string {
  let s = rest;
  try {
    s = decodeURIComponent(rest);
  } catch {
    /* keep it as typed */
  }
  // eslint-disable-next-line no-control-regex
  return s.replace(/[\u0000-\u001f\u007f]/g, '').slice(0, 300);
}

/** Whether a missing path names a note: it ends in `.md` (any case). Anything else reads as a folder. */
export function looksLikeNote(path: string): boolean {
  return /\.md$/i.test(path);
}

export interface Route {
  page: Page;
  /** Validated node path (not yet checked against the tree). */
  node?: string;
  /** Validated folder path from /nodes/<path> ('' is /nodes; not yet checked against the tree). */
  folder?: string;
  /** The Notes page's tab named by `?view=`. */
  view?: NotesView;
  /** The URL named a node or folder, but it was malformed or unsafe: what it looked like. */
  bad?: { of: 'node' | 'folder'; label: string };
  /** The URL matched no route. */
  unknown?: boolean;
}

export interface RouteMissing {
  /** A page of the app, a note, or a folder of the Notes page. */
  what: 'page' | 'note' | 'folder';
  /** The note or folder path (or what a malformed address looked like), or the page address. */
  label: string;
}

export type RouteTarget =
  | { kind: 'page'; page: Page }
  | { kind: 'node'; path: string }
  | { kind: 'folder'; path: string; view: NotesView }
  | { kind: 'missing'; missing: RouteMissing };

/** How a route meets the vault: `note` finds a note's real path, `folder` says whether a folder is there. */
export interface RouteFinders {
  note: (path: string) => string | null;
  folder: (path: string) => boolean;
}

/** What a parsed route shows. A note address that names a folder opens the folder, and the other way
 *  round; what is in neither leads to "not found": a note when it ends in .md, else a folder. */
export function resolveRoute(r: Route, pathname: string, find: RouteFinders): RouteTarget {
  if (r.unknown) return { kind: 'missing', missing: { what: 'page', label: pathname } };
  if (r.page !== 'vault') return { kind: 'page', page: r.page };
  if (r.bad) return { kind: 'missing', missing: { what: looksLikeNote(r.bad.label) ? 'note' : 'folder', label: r.bad.label || pathname } };
  const view = r.view || 'nodes';
  if (r.node != null) {
    const hit = find.note(r.node);
    if (hit) return { kind: 'node', path: hit };
    if (find.folder(r.node)) return { kind: 'folder', path: r.node, view: 'nodes' };
    return { kind: 'missing', missing: { what: looksLikeNote(r.node) ? 'note' : 'folder', label: r.node } };
  }
  const folder = r.folder || '';
  if (!folder || find.folder(folder)) return { kind: 'folder', path: folder, view };
  const hit = find.note(folder);
  if (hit) return { kind: 'node', path: hit };
  return { kind: 'missing', missing: { what: looksLikeNote(folder) ? 'note' : 'folder', label: folder } };
}
