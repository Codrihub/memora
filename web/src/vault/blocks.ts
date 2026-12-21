// A note as a list of top-level blocks, for the Canvas editor. No DOM.
//
// Fidelity comes from never rebuilding what was not edited: every block keeps its exact source
// text (`src`), the line break after it (`eol`) and the blank lines after it (`gap`), so
// `serializeDoc(parseDoc(md)) === md` for any text. Only a block the editor changed gets new
// source, written by `writeBlock` from its parts; a block whose new content says the same as
// before keeps its old text byte for byte.
//
// Blocks follow the server's renderer (`render_body` in crates/core/src/vault.rs): one line is one
// paragraph, a list item is one line, quotes and tables run until a line that is not theirs.

import {
  type Atom,
  type Inline,
  inlineText,
  parseInline,
  sameInline,
  serializeInline,
} from './md-inline';

export type BlockKind = 'frontmatter' | 'heading' | 'paragraph' | 'item' | 'quote' | 'code' | 'table' | 'rule' | 'image' | 'embed' | 'raw';

export interface Block {
  id: number;
  kind: BlockKind;
  /** The block's text exactly as written, without the line break that ends its last line. */
  src: string;
  /** The line break after the last line: `\n`, `\r\n`, or '' at the end of a note without one. */
  eol: string;
  /** Blank (whitespace-only) lines after the block, exactly as written. */
  gap: string;
  /** Placed by the editor (new or moved): its neighbours get a blank line where Markdown needs one. */
  fresh?: boolean;
}

export interface Doc {
  /** Blank lines (and a byte order mark) before the first block. */
  lead: string;
  blocks: Block[];
  /** The line break new text is written with: the note's own. */
  eol: string;
}

let nextId = 1;
const make = (kind: BlockKind, src: string, eol: string, gap = '', fresh = false): Block => ({ id: nextId++, kind, src, eol, gap, ...(fresh ? { fresh } : {}) });

interface Line {
  text: string;
  eol: string;
}

function splitLines(md: string): Line[] {
  const parts = md.split('\n');
  const out: Line[] = [];
  parts.forEach((p, i) => {
    if (i === parts.length - 1) {
      if (p !== '') out.push({ text: p, eol: '' });
    } else if (p.endsWith('\r')) out.push({ text: p.slice(0, -1), eol: '\r\n' });
    else out.push({ text: p, eol: '\n' });
  });
  return out;
}

/** The line break a note mostly uses. */
export function eolOf(md: string): string {
  const crlf = (md.match(/\r\n/g) || []).length;
  const lf = (md.match(/\n/g) || []).length - crlf;
  return crlf > 0 && crlf >= lf ? '\r\n' : '\n';
}

// The renderer's line patterns.
const TABLE_SEP = /^\s*\|?[\s:]*-{2,}[\s:|-]*\|?\s*$/;
const ITEM_RE = /^([ \t]*)([-*+]|\d+[.)])([ \t]+)(.*)$/;
const HEAD_RE = /^([ \t]*)(#{1,6})([ \t]+)(.*)$/;
const HR_RE = /^\s*((-\s*){3,}|(\*\s*){3,}|(_\s*){3,})$/;
const HTML_RE = /^\s*<(?:[A-Za-z][\w-]*(?:[\s/>]|$)|!--|\/[A-Za-z])/;
const IMAGE_EXT = /\.(png|jpe?g|gif|webp|avif|bmp|ico)$/i;

const blank = (l: Line | undefined): boolean => !!l && l.text.trim() === '';
const isFence = (s: string): boolean => s.startsWith('```') || s.startsWith('~~~');

/** Whether the frontmatter lines can be shown as simple `key: value` rows. */
function simpleFrontmatter(lines: string[]): boolean {
  return lines.every((l) => /^[^\s:#-][^:]*:(?:\s.*|)$/.test(l));
}

/** The kind of a line that is exactly one image or embed (`![](…)`, `![[…]]`), else null. */
function soleMedia(line: string): 'image' | 'embed' | null {
  const t = line.trim();
  if (!t.startsWith('![')) return null;
  const n = parseInline(t);
  if (n.length !== 1) return null;
  if (n[0].t === 'img') return 'image';
  if (n[0].t === 'embed') return IMAGE_EXT.test(n[0].target.split(/[#?]/)[0]) ? 'image' : 'embed';
  return null;
}

/** Split Markdown into blocks. */
export function parseDoc(md: string): Doc {
  const eol = eolOf(md);
  let body = md;
  let lead = '';
  if (body.startsWith('\uFEFF')) {
    lead = '\uFEFF';
    body = body.slice(1);
  }
  const lines = splitLines(body);
  const blocks: Block[] = [];
  const n = lines.length;
  let i = 0;
  const push = (kind: BlockKind, from: number, to: number): void => {
    // Lines from..to (inclusive) make the block.
    let src = '';
    for (let k = from; k < to; k++) src += lines[k].text + lines[k].eol;
    src += lines[to].text;
    blocks.push(make(kind, src, lines[to].eol));
  };
  // Leading blank lines.
  while (i < n && blank(lines[i])) lead += lines[i].text + lines[i++].eol;
  // Frontmatter: `---` on the first line, closed by a later `---` line.
  if (i === 0 && n > 1 && lines[0].text.trimEnd() === '---') {
    let k = 1;
    while (k < n && lines[k].text.trimEnd() !== '---') k++;
    if (k < n) {
      push('frontmatter', 0, k);
      i = k + 1;
    }
  }
  while (i < n) {
    const line = lines[i].text;
    const s = line.trim();
    if (blank(lines[i])) {
      const b = blocks[blocks.length - 1];
      const g = lines[i].text + lines[i].eol;
      if (b) b.gap += g;
      else lead += g;
      i++;
      continue;
    }
    const start = i;
    if (isFence(s)) {
      const fence = s.slice(0, 3);
      i++;
      while (i < n && !lines[i].text.trim().startsWith(fence)) i++;
      if (i >= n) i = n - 1; // unclosed: runs to the end
      push('code', start, i);
      i++;
      continue;
    }
    if (line.includes('|') && i + 1 < n && TABLE_SEP.test(lines[i + 1].text)) {
      i += 2;
      while (i < n && lines[i].text.includes('|') && !blank(lines[i])) i++;
      push('table', start, i - 1);
      continue;
    }
    if (s.startsWith('>')) {
      while (i < n && lines[i].text.trim().startsWith('>')) i++;
      push('quote', start, i - 1);
      continue;
    }
    if (HR_RE.test(s)) {
      push('rule', i, i);
      i++;
      continue;
    }
    if (HEAD_RE.test(line)) {
      push('heading', i, i);
      i++;
      continue;
    }
    if (ITEM_RE.test(line)) {
      push('item', i, i);
      i++;
      continue;
    }
    if (s.startsWith('$$')) {
      // Display math: kept as written, up to the closing `$$`.
      const one = s.length > 2 && s.endsWith('$$');
      if (!one) {
        i++;
        while (i < n && !lines[i].text.trim().endsWith('$$')) i++;
        if (i >= n) i = n - 1;
      }
      push('raw', start, i);
      i++;
      continue;
    }
    if (HTML_RE.test(line) && !/^\s*<(https?|mailto):/i.test(line)) {
      while (i + 1 < n && !blank(lines[i + 1])) i++;
      push('raw', start, i);
      i++;
      continue;
    }
    const media = soleMedia(line);
    push(media || 'paragraph', i, i);
    i++;
  }
  return { lead, blocks, eol };
}

/** The note again: untouched blocks exactly as they were. */
export function serializeDoc(doc: Doc): string {
  // An empty paragraph is only a place for the caret: it writes nothing.
  const bs = doc.blocks.filter((b) => !(b.kind === 'paragraph' && b.src.trim() === ''));
  let out = doc.lead;
  bs.forEach((b, i) => {
    out += b.src;
    const next = bs[i + 1];
    if (!next) {
      out += b.eol + b.gap;
      return;
    }
    out += b.eol || doc.eol;
    out += b.gap || ((b.fresh || next.fresh || !b.eol) && needsBlank(b.kind, next.kind) ? doc.eol : '');
  });
  return out;
}

/** Between two blocks the editor put side by side: a blank line, except between list items. */
function needsBlank(a: BlockKind, b: BlockKind): boolean {
  return !(a === 'item' && b === 'item');
}

// ── block parts ──────────────────────────────────────────────────────────────────────────────

export interface ParaData {
  kind: 'paragraph';
  lead: string;
  inl: Inline[];
  trail: string;
}
export interface HeadingData {
  kind: 'heading';
  lead: string;
  level: number;
  sep: string;
  inl: Inline[];
  trail: string;
}
export type TaskMark = ' ' | 'x' | 'X';
export interface ItemData {
  kind: 'item';
  indent: string;
  marker: string;
  sep: string;
  task: TaskMark | null;
  tsep: string;
  inl: Inline[];
  trail: string;
}
export interface QuoteLine {
  /** The line as written (null for a new line). */
  raw: string | null;
  inl: Inline[];
}
export interface QuoteData {
  kind: 'quote';
  lines: QuoteLine[];
  /** `> [!note] Title` on the first line. */
  callout: string | null;
}
export interface CodeData {
  kind: 'code';
  open: string;
  fence: string;
  info: string;
  body: string;
  close: string | null;
}
export interface TableData {
  kind: 'table';
  /** Cells of every row (Markdown, `\|` already read as `|`); row 0 is the header. */
  rows: string[][];
  /** Each row as written (null for a new row), same order as `rows`. */
  raws: (string | null)[];
  sep: string;
}
export interface MediaData {
  kind: 'image' | 'embed';
  lead: string;
  trail: string;
  node: Atom;
}
export interface FmRow {
  key: string;
  value: string;
  /** The line as written (null when the row is new or changed). */
  raw: string | null;
}
export interface FmData {
  kind: 'frontmatter';
  open: string;
  close: string;
  /** null when the block is not simple `key: value` lines (then it is edited as written). */
  rows: FmRow[] | null;
  body: string;
}
export interface PlainData {
  kind: 'rule' | 'raw';
  src: string;
}
export type BlockData = ParaData | HeadingData | ItemData | QuoteData | CodeData | TableData | MediaData | FmData | PlainData;

const edges = (s: string): { lead: string; mid: string; trail: string } => {
  const lead = /^\s*/.exec(s)![0];
  const rest = s.slice(lead.length);
  const trail = /\s*$/.exec(rest)![0];
  return { lead, mid: rest.slice(0, rest.length - trail.length), trail };
};

/** Line text of a block without the `\r` of CRLF line breaks. */
const srcLines = (src: string): string[] => src.split('\n').map((l) => l.replace(/\r$/, ''));

/** Read a block into its parts. */
export function readBlock(b: Pick<Block, 'kind' | 'src'>): BlockData {
  const src = b.src;
  switch (b.kind) {
    case 'paragraph': {
      const e = edges(src);
      return { kind: 'paragraph', lead: e.lead, inl: parseInline(e.mid), trail: e.trail };
    }
    case 'heading': {
      const m = HEAD_RE.exec(src);
      if (!m) return { kind: 'paragraph', lead: '', inl: parseInline(src), trail: '' };
      const e = edges(m[4]);
      return { kind: 'heading', lead: m[1], level: m[2].length, sep: m[3], inl: parseInline(e.mid), trail: e.trail };
    }
    case 'item': {
      const m = ITEM_RE.exec(src);
      if (!m) return { kind: 'paragraph', lead: '', inl: parseInline(src), trail: '' };
      let rest = m[4];
      let task: TaskMark | null = null;
      let tsep = '';
      const tm = /^\[([ xX])\]([ \t]+|$)/.exec(rest);
      if (tm) {
        task = tm[1] as TaskMark;
        tsep = tm[2];
        rest = rest.slice(tm[0].length);
      }
      const e = edges(rest);
      return { kind: 'item', indent: m[1], marker: m[2], sep: m[3], task, tsep, inl: parseInline(e.mid), trail: e.trail };
    }
    case 'quote': {
      const lines = srcLines(src).map((l) => ({ raw: l, inl: parseInline(quoteText(l)) }));
      const first = lines[0] ? inlineText(lines[0].inl) : '';
      const cm = /^\[!([A-Za-z][\w-]*)\]/.exec(first);
      return { kind: 'quote', lines, callout: cm ? cm[1].toLowerCase() : null };
    }
    case 'code': {
      const ls = srcLines(src);
      const open = ls[0];
      const s = open.trim();
      const fence = s.slice(0, 3);
      const closed = ls.length > 1 && ls[ls.length - 1].trim().startsWith(fence);
      const body = ls.slice(1, closed ? -1 : undefined).join('\n');
      return { kind: 'code', open, fence, info: s.slice(3).replace(/^[`~]+/, '').trim(), body, close: closed ? ls[ls.length - 1] : null };
    }
    case 'table': {
      const ls = srcLines(src);
      const raws = [ls[0], ...ls.slice(2)];
      return { kind: 'table', rows: raws.map((l) => tableCells(l)), raws, sep: ls[1] || '' };
    }
    case 'image':
    case 'embed': {
      const e = edges(src);
      const n = parseInline(e.mid)[0];
      if (!n || !('raw' in n)) return { kind: 'raw', src };
      return { kind: b.kind, lead: e.lead, trail: e.trail, node: n };
    }
    case 'frontmatter': {
      const ls = srcLines(src);
      const inner = ls.slice(1, -1);
      const rows = simpleFrontmatter(inner)
        ? inner.map((l) => {
            const at = l.indexOf(':');
            return { key: l.slice(0, at).trim(), value: l.slice(at + 1).trim(), raw: l };
          })
        : null;
      return { kind: 'frontmatter', open: ls[0], close: ls[ls.length - 1], rows, body: inner.join('\n') };
    }
    default:
      return { kind: b.kind === 'rule' ? 'rule' : 'raw', src };
  }
}

/** A quote line without its `>` marker (and the one space after it). */
export function quoteText(line: string): string {
  return line.replace(/^\s*>[ ]?/, '');
}

/** Cells of a table row, as the renderer splits them: `|` inside `[[…]]` or code, or written `\|`, stays. */
export function tableCells(line: string): string[] {
  let t = line.trim();
  if (t.startsWith('|')) t = t.slice(1);
  if (t.endsWith('|') && !t.endsWith('\\|')) t = t.slice(0, -1);
  const cells: string[] = [];
  let cur = '';
  let link = 0;
  let code = false;
  for (let i = 0; i < t.length; i++) {
    const c = t[i];
    if (c === '\\' && t[i + 1] === '|') {
      cur += '|';
      i++;
      continue;
    }
    if (c === '`') code = !code;
    else if (!code && c === '[' && t[i + 1] === '[') {
      link++;
      cur += '[[';
      i++;
      continue;
    } else if (!code && link > 0 && c === ']' && t[i + 1] === ']') {
      link--;
      cur += ']]';
      i++;
      continue;
    } else if (c === '|' && link === 0 && !code) {
      cells.push(cur.trim());
      cur = '';
      continue;
    }
    cur += c;
  }
  cells.push(cur.trim());
  return cells;
}

/** A cell's Markdown with every `|` that would split it written `\|`. */
export function escapeCell(md: string): string {
  let out = '';
  let code = false;
  let link = 0;
  for (let i = 0; i < md.length; i++) {
    const c = md[i];
    if (c === '\\' && i + 1 < md.length) {
      out += c + md[i + 1];
      i++;
      continue;
    }
    if (c === '`') code = !code;
    else if (!code && c === '[' && md[i + 1] === '[') link++;
    else if (!code && link > 0 && c === ']' && md[i + 1] === ']') link--;
    out += c === '|' && !code && link === 0 ? '\\|' : c;
  }
  return out;
}

/** Escape what would make a paragraph line read as another block (heading, list, quote, fence, rule). */
export function escapeLineStart(md: string): string {
  if (/^#{1,6}[ \t]/.test(md)) return '\\' + md;
  if (/^[-*+][ \t]/.test(md)) return '\\' + md;
  const num = /^(\d+)([.)])[ \t]/.exec(md);
  if (num) return num[1] + '\\' + md.slice(num[1].length);
  if (md.startsWith('>')) return '\\' + md;
  if (isFence(md)) return '\\' + md;
  if (HR_RE.test(md)) return '\\' + md;
  return md;
}

/** Write block parts as Markdown (lines joined with `eol`). */
export function writeBlock(d: BlockData, eol = '\n'): string {
  switch (d.kind) {
    case 'paragraph': {
      const md = escapeLineStart(serializeInline(d.inl));
      return md ? d.lead + md + d.trail : '';
    }
    case 'heading':
      return d.lead + '#'.repeat(Math.min(6, Math.max(1, d.level))) + (d.sep || ' ') + serializeInline(d.inl) + d.trail;
    case 'item': {
      let md = serializeInline(d.inl);
      if (d.task === null && /^\[[ xX]\]([ \t]|$)/.test(md)) md = '\\' + md;
      const task = d.task !== null ? `[${d.task}]${d.tsep || ' '}` : '';
      return d.indent + d.marker + (d.sep || ' ') + task + md + (md ? d.trail : '');
    }
    case 'quote':
      return d.lines
        .map((l) => {
          if (l.raw !== null && sameInline(parseInline(quoteText(l.raw)), l.inl)) return l.raw;
          const md = serializeInline(l.inl);
          return md ? '> ' + md : '>';
        })
        .join(eol);
    case 'code': {
      const lines = d.body === '' ? [] : d.body.split(/\r?\n/);
      let fence = d.fence || '```';
      // A body line that would close the fence needs the other fence.
      if (lines.some((l) => l.trim().startsWith(fence))) fence = fence.startsWith('`') ? '~~~' : '```';
      const sameOpen = d.open && d.open.trim().slice(0, 3) === fence && d.open.trim().slice(3).replace(/^[`~]+/, '').trim() === d.info.trim();
      const open = sameOpen ? d.open : fence + d.info.trim();
      const close = d.close !== null && sameOpen ? d.close : (/^\s*/.exec(d.open)?.[0] || '') + fence;
      return [open, ...lines, close].join(eol);
    }
    case 'table': {
      const width = d.rows[0]?.length || 1;
      const sepOk = d.sep && tableCells(d.sep).length === width;
      const sep = sepOk ? d.sep : '| ' + Array.from({ length: width }, () => '---').join(' | ') + ' |';
      const row = (cells: string[], i: number): string => {
        const raw = d.raws[i];
        if (raw != null && sameCells(tableCells(raw), cells)) return raw;
        return '| ' + cells.map((c) => escapeCell(c)).join(' | ') + ' |';
      };
      const out = d.rows.map(row);
      return [out[0], sep, ...out.slice(1)].join(eol);
    }
    case 'image':
    case 'embed':
      return d.lead + d.node.raw + d.trail;
    case 'frontmatter': {
      if (!d.rows) return [d.open, ...(d.body ? d.body.split(/\r?\n/) : []), d.close].join(eol);
      const rows = d.rows.filter((r) => r.key.trim()).map((r) => (r.raw !== null ? r.raw : `${r.key.trim()}: ${r.value.trim()}`.trimEnd()));
      return [d.open || '---', ...rows, d.close || '---'].join(eol);
    }
    default:
      return d.src.split(/\r?\n/).join(eol);
  }
}

const sameCells = (a: string[], b: string[]): boolean => a.length === b.length && a.every((x, i) => x === b[i]);

/** The text a block shows, for counting and for the caret (no syntax). */
export function blockPlain(d: BlockData): string {
  switch (d.kind) {
    case 'paragraph':
    case 'heading':
    case 'item':
      return inlineText(d.inl);
    case 'quote':
      return d.lines.map((l) => inlineText(l.inl)).join('\n');
    case 'code':
      return d.body;
    default:
      return '';
  }
}

// ── edits ────────────────────────────────────────────────────────────────────────────────────

/** One new block (`src` read as `kind`, not parsed). */
export function newBlock(kind: BlockKind, src: string, eol = '\n'): Block {
  return make(kind, src, eol, '', true);
}

/** Parse Markdown into fresh blocks (for paste and insert). */
export function parseBlocks(md: string, eol = '\n'): Block[] {
  const d = parseDoc(md.split(/\r?\n/).join(eol));
  const bs = d.blocks.map((b) => ({ ...b, fresh: true }));
  if (bs.length) {
    const last = bs[bs.length - 1];
    last.eol = eol;
    last.gap = '';
  }
  return bs;
}

/** Put `src` in place of block `i` (it may read as several blocks, or as none). Returns the new blocks. */
export function replaceBlock(doc: Doc, i: number, src: string): Block[] {
  const old = doc.blocks[i];
  if (!old) return [];
  const inner = parseDoc(src);
  let bs = inner.blocks;
  // Same text and still the same kind of block: nothing to redo. The caller may have set
  // `old.src` already (a typed shortcut), so the text alone does not tell.
  const same = bs.length === 1 ? bs[0].kind === old.kind : !bs.length && old.kind === 'paragraph';
  if (src === old.src && same) return [old];
  // Blank lines typed before the text are dropped; nothing at all leaves an empty paragraph.
  if (!bs.length) bs = [make('paragraph', '', '')];
  // The parts keep the old block's place: its line break and the blank lines after it.
  const last = bs[bs.length - 1];
  bs.forEach((b) => {
    if (b !== last && !b.eol) b.eol = doc.eol;
    if (b.eol === '\n' && doc.eol === '\r\n') b.eol = '\r\n';
  });
  last.eol = old.eol;
  last.gap = old.gap;
  if (bs.length === 1 && bs[0].kind === old.kind) bs[0].id = old.id;
  if (old.fresh) bs.forEach((b) => (b.fresh = true));
  doc.blocks.splice(i, 1, ...bs);
  return bs;
}

/** Insert blocks after block `i` (-1: at the top). */
export function insertBlocks(doc: Doc, i: number, add: Block[]): void {
  if (!add.length) return;
  add.forEach((b) => (b.fresh = true));
  const prev = doc.blocks[i];
  const last = add[add.length - 1];
  if (!prev) {
    // At the top: the first block keeps its place right after the lead.
    last.eol = doc.blocks.length ? last.eol || doc.eol : '';
    last.gap = '';
    doc.blocks.splice(0, 0, ...add);
    return;
  }
  const isLast = i === doc.blocks.length - 1;
  if (isLast) {
    // The note's end (its final line break or none, its trailing blank lines) moves to the new last block.
    last.eol = prev.eol;
    last.gap = prev.gap;
    prev.gap = '';
  } else {
    last.eol = last.eol || doc.eol;
    last.gap = prev.gap;
  }
  doc.blocks.splice(i + 1, 0, ...add);
}

/** New blocks from Markdown, inserted after block `i`. */
export function insertMarkdown(doc: Doc, i: number, md: string): Block[] {
  const bs = parseBlocks(md, doc.eol);
  insertBlocks(doc, i, bs);
  return bs;
}

/** Remove block `i`; the note's end stays as it was. */
export function removeBlock(doc: Doc, i: number): Block | null {
  const b = doc.blocks[i];
  if (!b) return null;
  const prev = doc.blocks[i - 1];
  if (prev && i === doc.blocks.length - 1) {
    prev.eol = b.eol;
    prev.gap = b.gap;
  } else if (prev && b.gap.length > prev.gap.length) {
    // Keep the wider separation (a list's last item went: the blank line before the next block stays).
    prev.gap = b.gap;
  }
  doc.blocks.splice(i, 1);
  return b;
}

/** Move block `from` so it ends up at index `to` (in the list without it). */
export function moveBlock(doc: Doc, from: number, to: number): void {
  if (from === to || !doc.blocks[from]) return;
  const b = doc.blocks[from];
  const keep = { eol: b.eol, gap: b.gap };
  removeBlock(doc, from);
  const nb: Block = { ...b, eol: keep.eol || doc.eol, gap: '' };
  insertBlocks(doc, Math.min(to, doc.blocks.length) - 1, [nb]);
  // The moved block keeps its id so the editor can follow it.
  nb.id = b.id;
}

/** The indent one list level adds: the note's own (a tab, or its smallest space indent), else two spaces. */
export function indentUnit(doc: Doc): string {
  let min = 0;
  for (const b of doc.blocks) {
    if (b.kind !== 'item') continue;
    const ind = /^[ \t]*/.exec(b.src)![0];
    if (ind.includes('\t')) return '\t';
    if (ind.length && (!min || ind.length < min)) min = ind.length;
  }
  return min ? ' '.repeat(min) : '  ';
}

/** A list item one level in (`dir` 1) or out (-1). */
export function indentItem(d: ItemData, unit: string, dir: 1 | -1): ItemData {
  if (dir > 0) return { ...d, indent: d.indent + unit };
  if (d.indent.startsWith(unit)) return { ...d, indent: d.indent.slice(unit.length) };
  return { ...d, indent: d.indent.replace(/^(\t| {1,4})/, '') };
}

/** Tick or untick the task box of an item line, changing only that character. */
export function toggleTask(src: string): string {
  return src.replace(/^([ \t]*(?:[-*+]|\d+[.)])[ \t]+\[)([ xX])(\])/, (_m, a: string, c: string, z: string) => a + (c === ' ' ? 'x' : ' ') + z);
}

/** The next item after `d` (same indent and kind; numbers count up; a ticked task comes unticked). */
export function nextItem(d: ItemData, inl: Inline[] = []): ItemData {
  const num = /^(\d+)([.)])$/.exec(d.marker);
  return { ...d, marker: num ? `${Number(num[1]) + 1}${num[2]}` : d.marker, task: d.task === null ? null : ' ', inl, trail: '' };
}

// ── block types ──────────────────────────────────────────────────────────────────────────────

export type TurnInto = 'paragraph' | 'h1' | 'h2' | 'h3' | 'ul' | 'ol' | 'task' | 'quote' | 'code';

/** The Markdown of a text block (`lines`, one inline tree per line) turned into another type. */
export function turnInto(lines: Inline[][], to: TurnInto, eol = '\n', indent = ''): string {
  const mds = lines.map((l) => serializeInline(l));
  const one = mds.join(' ').trim();
  switch (to) {
    case 'paragraph':
      return mds.map((m) => escapeLineStart(m.trim())).join(eol);
    case 'h1':
    case 'h2':
    case 'h3':
      return '#'.repeat(Number(to[1])) + ' ' + one;
    case 'ul':
      return mds.map((m) => indent + '- ' + m.trim()).join(eol);
    case 'ol':
      return mds.map((m, i) => `${indent}${i + 1}. ${m.trim()}`).join(eol);
    case 'task':
      return mds.map((m) => indent + '- [ ] ' + m.trim()).join(eol);
    case 'quote':
      return mds.map((m) => (m.trim() ? '> ' + m.trim() : '>')).join(eol);
    case 'code':
      return ['```', ...lines.map((l) => inlineText(l)), '```'].join(eol);
  }
}

export interface Shortcut {
  to: TurnInto | 'rule';
  marker?: string;
}

/** A Markdown shortcut typed at the start of a paragraph (`prefix`: its text up to the caret). */
export function shortcutFor(prefix: string): Shortcut | null {
  const h = /^(#{1,3}) $/.exec(prefix);
  if (h) return { to: `h${h[1].length}` as TurnInto };
  if (/^[-*+] \[[ xX]?\] $/.test(prefix) || /^\[[ xX]?\] $/.test(prefix)) return { to: 'task' };
  const b = /^([-*+]) $/.exec(prefix);
  if (b) return { to: 'ul', marker: b[1] };
  const o = /^(\d{1,9})([.)]) $/.exec(prefix);
  if (o) return { to: 'ol', marker: o[1] + o[2] };
  if (prefix === '> ') return { to: 'quote' };
  if (prefix === '```' || prefix === '~~~') return { to: 'code', marker: prefix };
  if (/^(---|\*\*\*|___)$/.test(prefix)) return { to: 'rule' };
  return null;
}

/** The block a shortcut makes from the rest of the paragraph (`rest`: Markdown after the shortcut). */
export function shortcutSrc(sc: Shortcut, rest: string, eol = '\n'): string {
  switch (sc.to) {
    case 'h1':
    case 'h2':
    case 'h3':
      return '#'.repeat(Number(sc.to[1])) + ' ' + rest;
    case 'ul':
      return (sc.marker || '-') + ' ' + rest;
    case 'ol':
      return (sc.marker || '1.') + ' ' + rest;
    case 'task':
      return '- [ ] ' + rest;
    case 'quote':
      return rest ? '> ' + rest : '> ';
    case 'code': {
      const f = sc.marker === '~~~' ? '~~~' : '```';
      return [f, ...(rest ? [rest] : []), f].join(eol);
    }
    case 'rule':
      return '---';
    default:
      return rest;
  }
}

export type SlashKey = 'paragraph' | 'h1' | 'h2' | 'h3' | 'ul' | 'ol' | 'task' | 'quote' | 'code' | 'table' | 'rule' | 'mention';

/** The Markdown a "/" menu entry inserts (image, note links and boards are picked first, elsewhere). */
export function slashSrc(k: SlashKey, eol = '\n'): string {
  switch (k) {
    case 'paragraph':
      return '';
    case 'h1':
      return '# ';
    case 'h2':
      return '## ';
    case 'h3':
      return '### ';
    case 'ul':
      return '- ';
    case 'ol':
      return '1. ';
    case 'task':
      return '- [ ] ';
    case 'quote':
      return '> ';
    case 'code':
      return ['```', '```'].join(eol);
    case 'table':
      return ['| Column 1 | Column 2 |', '| --- | --- |', '|  |  |'].join(eol);
    case 'rule':
      return '---';
    case 'mention':
      return '@mnemo: ';
  }
}

/** A table with one more row (`at`: after which row; empty cells) or column. */
export function tableAdd(d: TableData, what: 'row' | 'col', at = d.rows.length - 1): TableData {
  if (what === 'row') {
    const width = d.rows[0]?.length || 1;
    const rows = [...d.rows.slice(0, at + 1), Array.from({ length: width }, () => ''), ...d.rows.slice(at + 1)];
    const raws = [...d.raws.slice(0, at + 1), null, ...d.raws.slice(at + 1)];
    return { ...d, rows, raws };
  }
  return { ...d, rows: d.rows.map((r) => [...r, '']), raws: d.raws.map(() => null), sep: '' };
}

/** Same parts (text blocks): the editor keeps the old source when an edit came back to it. */
export function sameData(a: BlockData, b: BlockData): boolean {
  if (a.kind !== b.kind) return false;
  if (a.kind === 'paragraph' && b.kind === 'paragraph') return sameInline(a.inl, b.inl);
  if (a.kind === 'heading' && b.kind === 'heading') return a.level === b.level && sameInline(a.inl, b.inl);
  if (a.kind === 'item' && b.kind === 'item')
    return a.indent === b.indent && a.marker === b.marker && a.task === b.task && sameInline(a.inl, b.inl);
  if (a.kind === 'quote' && b.kind === 'quote') return a.lines.length === b.lines.length && a.lines.every((l, i) => sameInline(l.inl, b.lines[i].inl));
  if (a.kind === 'code' && b.kind === 'code') return a.info === b.info && a.body === b.body;
  if (a.kind === 'table' && b.kind === 'table') return a.rows.length === b.rows.length && a.rows.every((r, i) => sameCells(r, b.rows[i]));
  if ((a.kind === 'image' || a.kind === 'embed') && a.kind === b.kind) return a.node.raw === (b as MediaData).node.raw;
  if (a.kind === 'frontmatter' && b.kind === 'frontmatter') {
    if (!a.rows || !b.rows) return !a.rows && !b.rows && a.body === b.body;
    return a.rows.length === b.rows.length && a.rows.every((r, i) => r.key === b.rows![i].key && r.value === b.rows![i].value);
  }
  if ((a.kind === 'raw' || a.kind === 'rule') && a.kind === b.kind) return a.src.replace(/\r\n/g, '\n') === (b as PlainData).src.replace(/\r\n/g, '\n');
  return false;
}
