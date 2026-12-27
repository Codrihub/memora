// The Structure tab's open folders. Each opens and closes on its own: closing another one would move
// the rows under the pointer. An open folder's ancestors are open too, and come before it. Pure, so
// it is tested alone (scripts/structure-model.test.ts).

/** Every folder from just below `base` down to `path` itself; [] when `path` is not below `base`. */
export function prefixes(path: string, base = ''): string[] {
  if (!path || path === base) return [];
  if (base && !path.startsWith(base + '/')) return [];
  const rest = base ? path.slice(base.length + 1) : path;
  const out: string[] = [];
  let at = base;
  for (const seg of rest.split('/')) {
    if (!seg) return [];
    at = at ? at + '/' + seg : seg;
    out.push(at);
  }
  return out;
}

/** `p` is `folder` or below it ('' holds everything). */
export const inside = (p: string, folder: string): boolean => !folder || p === folder || p.startsWith(folder + '/');

export function isOpen(open: readonly string[], path: string): boolean {
  return open.includes(path);
}

/** Open `path` and the folders it is in; the others stay as they are. */
export function openFolderIn(open: readonly string[], path: string, base = ''): string[] {
  return [...open, ...prefixes(path, base).filter((p) => !open.includes(p))];
}

/** Close `path` and everything below it. */
export function closeFolderIn(open: readonly string[], path: string): string[] {
  return open.filter((p) => !inside(p, path));
}

export function toggleFolderIn(open: readonly string[], path: string, base = ''): string[] {
  return isOpen(open, path) ? closeFolderIn(open, path) : openFolderIn(open, path, base);
}

/** The saved folders that can be open below `base`: they exist, and so does the way to them. */
export function restoreOpen(saved: readonly string[], base: string, exists: (path: string) => boolean): string[] {
  const all = new Set(saved);
  return saved
    .filter((p) => p !== base && inside(p, base) && prefixes(p, base).every((x) => all.has(x) && exists(x)))
    .sort((a, b) => a.split('/').length - b.split('/').length);
}

/** What changed: folders to close (deepest first) and to open (top first). */
export function openDiff(from: readonly string[], to: readonly string[]): { close: string[]; open: string[] } {
  return {
    close: from.filter((p) => !to.includes(p)).reverse(),
    open: to.filter((p) => !from.includes(p)),
  };
}
