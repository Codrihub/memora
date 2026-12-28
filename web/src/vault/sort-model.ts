// The order notes and folders are shown in. A folder keeps its own on the server (the folder's
// `sort` and `order`), the folders below it follow, and `Root` is the order of every folder without
// one. Pure, so it is tested alone (scripts/sort-model.test.ts).

import type { NoteRef } from '../types';

export const SORT_KEYS = ['updated', 'created', 'title', 'name', 'folder', 'size'] as const;
export type SortKey = (typeof SORT_KEYS)[number];
export interface Order {
  k: SortKey;
  /** 1: A to Z, oldest or smallest first. */
  d: 1 | -1;
}

/** Newest and biggest first, names from A to Z. */
export const usual = (k: SortKey): Order => ({ k, d: k === 'updated' || k === 'created' || k === 'size' ? -1 : 1 });

type Meta = Record<string, { sort?: string; order?: string } | undefined>;

/** The order kept for `path` ('' is the top level): its own, or that of the nearest folder above. */
export function orderIn(meta: Meta, path: string): (Order & { from: string }) | null {
  for (let at = path; ; at = at.includes('/') ? at.slice(0, at.lastIndexOf('/')) : '') {
    const m = meta[at || 'Root'];
    const k = SORT_KEYS.find((x) => x === m?.sort);
    if (k) return { k, d: m!.order === 'desc' ? -1 : 1, from: at };
    if (!at) return null;
  }
}

const words = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
const dirOf = (p: string): string => (p.includes('/') ? p.slice(0, p.lastIndexOf('/')) : '');

/** Compare two notes; `title` is what a note is called on screen. */
export function byOrder(o: Order, title: (path: string) => string): (a: NoteRef, b: NoteRef) => number {
  const key: Record<SortKey, (a: NoteRef, b: NoteRef) => number> = {
    updated: (a, b) => (a.mtime || 0) - (b.mtime || 0),
    created: (a, b) => (a.created || a.mtime || 0) - (b.created || b.mtime || 0),
    size: (a, b) => (a.size || 0) - (b.size || 0),
    title: (a, b) => words.compare(title(a.path), title(b.path)),
    name: (a, b) => words.compare(a.name, b.name),
    folder: (a, b) => words.compare(dirOf(a.path), dirOf(b.path)),
  };
  return (a, b) => key[o.k](a, b) * o.d || words.compare(title(a.path), title(b.path)) || (a.path < b.path ? -1 : 1);
}

export interface FolderFacts {
  name: string;
  total: number;
  /** The latest change, and the newest note, in it or below it. */
  updated: number;
  created: number;
}

/** Compare two folders in the same order: by date, by how much they hold, else by name. */
export function foldersBy(o: Order): (a: FolderFacts, b: FolderFacts) => number {
  return (a, b) => {
    const n = o.k === 'updated' ? a.updated - b.updated : o.k === 'created' ? a.created - b.created : o.k === 'size' ? a.total - b.total : words.compare(a.name, b.name);
    return n * o.d || words.compare(a.name, b.name);
  };
}

/** The part of a list on `page` (from 1): `{from, to}` as people count, and how many pages there are. */
export function pageOf(total: number, page: number, size: number): { page: number; pages: number; from: number; to: number } {
  const pages = Math.max(1, Math.ceil(total / size));
  const at = Math.min(Math.max(1, page), pages);
  return { page: at, pages, from: total ? (at - 1) * size + 1 : 0, to: Math.min(total, at * size) };
}
