// Ready-made tool lists that combine: an agent may get several at once, and gets the union of
// their tools and scopes. Pure logic with no imports, so it is tested under Node.

/** A ready-made list as the server defines it (`GET /api/keys/presets`); `tools: null` is every tool. */
export interface ToolPreset {
  name: string;
  tools: string[] | null;
  scopes: string[];
}

/** What a combination grants: `'*'` is every tool, new ones included. */
export interface MixPerms {
  scopes: string[];
  tools: string[] | '*';
}

/** The lists offered side by side, in order. All of them together is "All tools". */
export const MIX_NAMES: readonly string[] = ['reader', 'notes', 'kanban'];

const SCOPE_ORDER = ['mcp', 'read', 'write', 'admin'];

/** The chosen names that are offered, in their usual order. */
function known(defs: readonly ToolPreset[], chosen: Iterable<string>): string[] {
  const want = new Set(chosen);
  return MIX_NAMES.filter((n) => want.has(n) && defs.some((d) => d.name === n));
}

/** Every offered list is chosen: the agent gets every tool. */
export function isAllMix(defs: readonly ToolPreset[], chosen: Iterable<string>): boolean {
  const names = known(defs, chosen);
  return names.length === MIX_NAMES.length;
}

/** The permissions of the chosen lists together, or null when none is chosen. */
export function mixPerms(defs: readonly ToolPreset[], chosen: Iterable<string>): MixPerms | null {
  const names = known(defs, chosen);
  if (!names.length) return null;
  const picked = names.map((n) => defs.find((d) => d.name === n)!);
  const scopes = SCOPE_ORDER.filter((s) => picked.some((p) => p.scopes.includes(s)));
  if (names.length === MIX_NAMES.length || picked.some((p) => !Array.isArray(p.tools))) return { scopes, tools: '*' };
  const tools = [...new Set(picked.flatMap((p) => p.tools || []))].sort();
  return { scopes, tools };
}

/** The same permissions; `has` limits tool lists to the tools that exist here. */
export function samePerms(a: MixPerms, b: MixPerms, has: (tool: string) => boolean = () => true): boolean {
  const sa = new Set(a.scopes);
  if (sa.size !== new Set(b.scopes).size || !b.scopes.every((s) => sa.has(s))) return false;
  if (a.tools === '*' || b.tools === '*') return a.tools === b.tools;
  const ta = new Set(a.tools.filter(has));
  const tb = new Set(b.tools.filter(has));
  return ta.size === tb.size && [...tb].every((n) => ta.has(n));
}

/** The smallest combination that grants exactly `p`, or [] when none does. */
export function mixOf(defs: readonly ToolPreset[], p: MixPerms, has?: (tool: string) => boolean): string[] {
  const names = known(defs, MIX_NAMES);
  // Smallest first: Notes alone, not Reader + Notes, when both give the same.
  const subsets: string[][] = [];
  for (let m = 1; m < 1 << names.length; m++) subsets.push(names.filter((_, i) => m & (1 << i)));
  subsets.sort((x, y) => x.length - y.length);
  for (const s of subsets) {
    const q = mixPerms(defs, s);
    if (q && samePerms(q, p, has)) return s;
  }
  return [];
}

/** Left click: on when off, off when on. */
export function toggleMix(chosen: readonly string[], name: string): string[] {
  return chosen.includes(name) ? dropMix(chosen, name) : MIX_NAMES.filter((n) => n === name || chosen.includes(n));
}

/** Right click or Delete: always off. */
export function dropMix(chosen: readonly string[], name: string): string[] {
  return chosen.filter((n) => n !== name);
}

/** "Reader + Boards", from the lists' own labels. */
export function mixLabel(chosen: readonly string[], label: (name: string) => string): string {
  return MIX_NAMES.filter((n) => chosen.includes(n)).map(label).join(' + ');
}
