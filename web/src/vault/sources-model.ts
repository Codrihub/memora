// Where a note comes from: the `sources` list of its frontmatter, one source per line (a URL, a
// file or note path, or a few words). The server writes the same shape for agents
// (crates/core/src/vault/sources.rs).

/** What `sources` holds when an agent had to give one and gave none. */
const UNKNOWN = '-';

const isFence = (line: string): boolean => line.trimEnd() === '---';

/** The lines `[from, to)` of the field inside the frontmatter, or null. */
function field(lines: string[]): { from: number; to: number; end: number } | null {
  const end = isFence(lines[0]) ? lines.findIndex((l, i) => i > 0 && isFence(l)) : -1;
  if (end < 0) return null;
  const from = lines.findIndex((l, i) => i > 0 && i < end && /^sources\s*:/.test(l));
  if (from < 0) return { from: end, to: end, end };
  let to = from + 1;
  while (to < end && /^(\s|-)/.test(lines[to])) to++;
  return { from, to, end };
}

function unquote(raw: string): string {
  const s = raw.trim();
  if (s.length > 1 && s.startsWith('"') && s.endsWith('"')) return s.slice(1, -1).replace(/\\(.)/g, '$1');
  if (s.length > 1 && s.startsWith("'") && s.endsWith("'")) return s.slice(1, -1).replace(/''/g, "'");
  return s;
}

/** A note's sources: null when it says nothing about them, [] when it says they are not known. */
export function sourcesIn(text: string): string[] | null {
  const lines = text.split(/\r?\n/);
  const f = field(lines);
  if (!f || f.from === f.to) return null;
  const own = lines[f.from].slice(lines[f.from].indexOf(':') + 1).trim();
  const items = !own
    ? lines.slice(f.from + 1, f.to).flatMap((l) => /^\s*-\s+(.*)$/.exec(l)?.[1] ?? [])
    : own.startsWith('[') && own.endsWith(']')
      ? own.slice(1, -1).split(',')
      : [own];
  return items.map(unquote).filter((s) => s && s !== UNKNOWN);
}

/** A list item as YAML takes it: plain when that is safe, else quoted. */
function item(s: string): string {
  const plain = /^[\p{L}\p{N}/]/u.test(s) && !/: | #|:$|"/.test(s) && !/^(true|false|yes|no|on|off|null)$/i.test(s) && Number.isNaN(Number(s));
  return plain ? s : `"${s.replace(/\\/g, '\\\\').replace(/"/g, '\\"')}"`;
}

/** `text` with exactly these sources; without any the field goes. Nothing else changes. */
export function withSources(text: string, sources: string[]): string {
  const eol = /\r\n/.test(text) ? '\r\n' : '\n';
  const lines = text.split(/\r?\n/);
  const block = sources.length ? ['sources:', ...sources.map((s) => `  - ${item(s)}`)] : [];
  const f = field(lines);
  if (!f) return block.length ? ['---', ...block, '---', text].join(eol) : text;
  // Frontmatter that held nothing but the sources goes with them.
  if (!block.length && f.from === 1 && f.to === f.end) lines.splice(0, f.end + 1);
  else lines.splice(f.from, f.to - f.from, ...block);
  return lines.join(eol);
}

export type SourceKind = 'url' | 'note' | 'text';

/** What a source is: a web address, something that may be a note (`[[Name]]`, `Folder/Note.md`), or words. */
export function sourceKind(s: string): { kind: SourceKind; target: string } {
  if (/^https?:\/\/\S+$/i.test(s)) return { kind: 'url', target: s };
  const link = /^\[\[([^\]|#]+)[^\]]*\]\]$/.exec(s);
  if (link) return { kind: 'note', target: link[1].trim() };
  if (/\.md$/i.test(s) && !/\s{2}/.test(s)) return { kind: 'note', target: s };
  return { kind: 'text', target: s };
}
