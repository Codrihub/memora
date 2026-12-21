// The Structure tab's open branch: an accordion per level, so at most one folder is open at each
// depth and the open folders always form one chain (A, A/B, A/B/C). Pure, so it is tested alone
// (scripts/structure-model.test.ts).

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

const inside = (p: string, folder: string): boolean => p === folder || p.startsWith(folder + '/');

export function isOpen(branch: readonly string[], path: string): boolean {
  return branch.includes(path);
}

/** Open `path`: its ancestors stay open, any open sibling at any level closes with all it holds. */
export function openBranch(_branch: readonly string[], path: string, base = ''): string[] {
  return prefixes(path, base);
}

/** Close `path` and everything below it. */
export function closeBranch(branch: readonly string[], path: string): string[] {
  return branch.filter((p) => !inside(p, path));
}

export function toggleBranch(branch: readonly string[], path: string, base = ''): string[] {
  return isOpen(branch, path) ? closeBranch(branch, path) : openBranch(branch, path, base);
}

/** The deepest open folder ('' when none): enough to rebuild the whole branch. */
export function deepest(branch: readonly string[]): string {
  return branch.length ? branch[branch.length - 1] : '';
}

/** Rebuild a saved branch below `base`, stopping at the first folder that no longer exists. */
export function restoreBranch(saved: string, base: string, exists: (path: string) => boolean): string[] {
  const out: string[] = [];
  for (const p of prefixes(saved, base)) {
    if (!exists(p)) break;
    out.push(p);
  }
  return out;
}

/** What changed between two branches: folders to close (deepest first) and to open (top first). */
export function branchDiff(from: readonly string[], to: readonly string[]): { close: string[]; open: string[] } {
  return {
    close: from.filter((p) => !to.includes(p)).reverse(),
    open: to.filter((p) => !from.includes(p)),
  };
}
