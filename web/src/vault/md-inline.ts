// Inline Markdown of a note (one line of text) as a small tree, and back. No DOM: the Canvas
// editor turns its editable elements into these trees and the tests run on them directly.
//
// Parsing follows the server's renderer (`inline_md` in crates/core/src/vault.rs) pass by pass,
// so a line reads the same in the Canvas editor as in the reader:
//   code spans and backslash escapes → `==highlights==` → `![[embeds]]` → `![images](…)` → `[links](https://…)`
//   → `[[wikilinks]]` → bare web addresses → `**bold**` → `~~strike~~` → `*italic*`.
// `#tags` and `@mentions` are plain text to the renderer; here they become chips.
//
// Writing back is canonical: formatting is flattened to runs of text with marks, then nested in a
// fixed order (highlight, link, strike, italic, bold), so any tree the editor produces has one spelling the
// parser reads back as the same tree. Text is written as typed, and escaped only where it would
// otherwise read as syntax.

import { HL_RE, hlOpens } from '../ui/highlight';

export type Inline =
  | { t: 'text'; v: string }
  | { t: 'strong'; c: Inline[] }
  | { t: 'em'; c: Inline[] }
  | { t: 'del'; c: Inline[] }
  | { t: 'code'; v: string }
  /** `==text==`; `spec` is what its braces hold (`blue`, `blue: why`), '' without any. */
  | { t: 'hl'; spec: string; c: Inline[] }
  /** `bare`: a web address on its own, written as its text. */
  | { t: 'link'; href: string; tail: string; bare?: boolean; c: Inline[] }
  | { t: 'wiki'; target: string; alias: string | null; raw: string }
  | { t: 'embed'; target: string; opt: string | null; raw: string }
  | { t: 'img'; alt: string; src: string; title: string | null; raw: string }
  | { t: 'tag'; name: string; raw: string }
  | { t: 'mention'; name: string; raw: string };

export type Atom = Extract<Inline, { raw: string }>;

/** Characters a backslash escapes (the server's renderer drops the backslash before these). */
export const ESCAPABLE = '\\`*_[]#~-+.)>!=';

const EMBED_RE = /!\[\[([^\]|]+?)\\?(?:\|([^\]]*))?\]\]/g;
const IMG_RE = /!\[([^\]]*)\]\(\s*(?:<([^)]*?)>|([^)]*?))(?:\s+"([^"]*)")?\s*\)/g;
const LINK_RE = /\[([^\]]+)\]\((https?:\/\/[^)\s]+)([^)]*)\)/g;
const WIKI_RE = /\[\[([^\]|]+?)\\?(?:\|([^\]]+))?\]\]/g;
/** A web address in running text, maybe in `<…>`; see `bareUrl` for where it ends. */
const URL_RE = /<?https?:\/\/(?:[^\s<>*\u0000\uE000-\uE00F]|\u0000E\d+\u0000)+>?/gi;
const BOLD_RE = /\*\*([^*]+)\*\*/g;
const DEL_RE = /~~([^~]+)~~/g;
/** A `#tag`: a letter, digit or `_`, then those, `/` or `-` (the server's `re_tag`). */
const TAG_RE = /#([\p{L}\p{M}\p{N}_\p{Pc}][\p{L}\p{M}\p{N}_\p{Pc}/-]*)/uy;
/** `@name` or `@name:` (an agent, `@mnemo:` asks Mnemo). */
const MENTION_RE = /@([\p{L}\p{N}_][\p{L}\p{N}_.-]*)(:?)/uy;

// Markers in the working string (private use characters; input holding any is kept as plain text).
const S_OPEN = '\uE000';
const S_CLOSE = '\uE001';
const E_OPEN = '\uE002';
const E_CLOSE = '\uE003';
const D_OPEN = '\uE004';
const D_CLOSE = '\uE005';
const L_CLOSE = '\uE006';
const H_CLOSE = '\uE007';
const RESERVED = /[\u0000\uE000-\uE00F]/;
const PH = /\u0000([CEH])(\d+)\u0000/g;

type Parked = { t: 'linkopen'; href: string; tail: string; bare?: boolean } | { t: 'hlopen'; spec: string } | { t: 'lit'; v: string } | Atom;

const isWordChar = (c: string | undefined): boolean => !!c && /[\p{L}\p{N}]/u.test(c);

/** The address at the start of `s`, without the punctuation of the sentence around it (the
 *  server's `bare_url_len`). A closing bracket stays when it was opened inside. */
function bareUrl(s: string): string {
  let u = s.split(/"|~~/)[0];
  for (;;) {
    const c = u.slice(-1);
    const open = { ')': '(', ']': '[', '}': '{' }[c];
    const trailing = open ? u.split(c).length > u.split(open).length : c !== '' && ".,;:!?'…，。、；：！？）」』】".includes(c);
    if (!trailing) return u;
    u = u.slice(0, -1);
  }
}

/** Parse one line of inline Markdown. */
export function parseInline(s: string): Inline[] {
  if (!s) return [];
  if (RESERVED.test(s)) return [{ t: 'text', v: s }];
  const codes: string[] = [];
  const escs: string[] = [];
  const frags: Parked[] = [];
  // 1. Code spans and backslash escapes, left to right (a backslash inside code is literal).
  let w = '';
  for (let i = 0; i < s.length; ) {
    const c = s[i];
    if (c === '\\' && i + 1 < s.length && ESCAPABLE.includes(s[i + 1])) {
      escs.push(s[i + 1]);
      w += `\u0000E${escs.length - 1}\u0000`;
      i += 2;
      continue;
    }
    if (c === '`') {
      const j = s.indexOf('`', i + 1);
      if (j > i + 1) {
        codes.push(s.slice(i + 1, j));
        w += `\u0000C${codes.length - 1}\u0000`;
        i = j + 1;
        continue;
      }
    }
    w += c;
    i++;
  }
  // Placeholders back to the source they stood for (for link targets and atoms' raw text).
  const source = (x: string): string =>
    x.replace(PH, (_m, k: string, n: string) => {
      const i = Number(n);
      if (k === 'C') return '`' + codes[i] + '`';
      if (k === 'E') return '\\' + escs[i];
      const f = frags[i];
      return !f ? '' : 'raw' in f ? f.raw : f.t === 'lit' ? f.v : '';
    });
  const park = (f: Parked): string => {
    frags.push(f);
    return `\u0000H${frags.length - 1}\u0000`;
  };
  let hlEnd = 0;
  w = w.replace(HL_RE, (m: string, spec: string | undefined, text: string, at: number, all: string) => {
    if (!hlOpens(all, at, hlEnd) || /\s$/.test(text)) return m;
    hlEnd = at + m.length;
    return park({ t: 'hlopen', spec: source(spec ?? '').trim() }) + text + H_CLOSE;
  });
  // 2-5. Embeds, images, links and wikilinks are parked so later passes never look inside.
  w = w.replace(EMBED_RE, (m: string, target: string, opt: string | undefined) => {
    const raw = source(m);
    const r = /^!\[\[([^\]|]+?)\\?(?:\|([^\]]*))?\]\]$/.exec(raw);
    return park({ t: 'embed', target: (r ? r[1] : source(target)).trim(), opt: r ? (r[2] ?? null) : opt ?? null, raw });
  });
  w = w.replace(IMG_RE, (m: string, alt: string, angled: string | undefined, plain: string | undefined, title: string | undefined) =>
    park({ t: 'img', alt: source(alt), src: source(angled ?? plain ?? '').trim(), title: title == null ? null : source(title), raw: source(m) }),
  );
  w = w.replace(LINK_RE, (_m: string, text: string, href: string, tail: string) => {
    // An address as the text of a link is not a link of its own.
    const shown = text.replace(/:\/\//g, () => park({ t: 'lit', v: '://' }));
    return park({ t: 'linkopen', href: source(href), tail: source(tail) }) + shown + L_CLOSE;
  });
  w = w.replace(WIKI_RE, (m: string) => {
    const raw = source(m);
    const r = /^\[\[([^\]|]+?)\\?(?:\|([^\]]+))?\]\]$/.exec(raw);
    return park({ t: 'wiki', target: r ? r[1] : raw.slice(2, -2), alias: r ? (r[2] ?? null) : null, raw });
  });
  w = linkBare(w, source, (href) => park({ t: 'linkopen', href, tail: '', bare: true }));
  // 6-8. Bold, strike, italic.
  w = w.replace(BOLD_RE, `${S_OPEN}$1${S_CLOSE}`);
  w = w.replace(DEL_RE, `${D_OPEN}$1${D_CLOSE}`);
  w = emphasize(w);
  return build(w, codes, escs, frags);
}

/** Every web address still in the text as an open link + the address. */
function linkBare(w: string, source: (x: string) => string, open: (href: string) => string): string {
  return w.replace(URL_RE, (m) => {
    // The marks of `<address>` stay as typed text; only the address is the link.
    const lead = m.startsWith('<') ? '<' : '';
    const url = bareUrl(m.slice(lead.length).replace(/>$/, ''));
    return lead + open(source(url).replace(/\\(.)/g, '$1')) + url + L_CLOSE + m.slice(lead.length + url.length);
  });
}

/** Single-asterisk italic, as the server scans it (no look-around in its regex engine). */
function emphasize(s: string): string {
  const b = Array.from(s);
  let out = '';
  let i = 0;
  while (i < b.length) {
    if (b[i] === '*') {
      const prevOk = i === 0 || (!isWordChar(b[i - 1]) && b[i - 1] !== '_' && b[i - 1] !== '*');
      const nextOk = i + 1 < b.length && b[i + 1] !== '*';
      if (prevOk && nextOk) {
        let j = i + 1;
        let ok = false;
        while (j < b.length && b[j] !== '\n') {
          if (b[j] === '*') {
            if (j + 1 >= b.length || b[j + 1] !== '*') ok = true;
            break;
          }
          j++;
        }
        if (ok && j > i + 1) {
          out += E_OPEN + b.slice(i + 1, j).join('') + E_CLOSE;
          i = j + 1;
          continue;
        }
      }
    }
    out += b[i];
    i++;
  }
  return out;
}

/** The working string (markers and placeholders) as a tree. */
function build(w: string, codes: string[], escs: string[], frags: Parked[]): Inline[] {
  type Frame = { node: { c: Inline[] } | null; kind: string; c: Inline[] };
  const root: Frame = { node: null, kind: 'root', c: [] };
  const stack: Frame[] = [root];
  let text = '';
  const top = (): Frame => stack[stack.length - 1];
  const flush = (): void => {
    if (!text) return;
    pushText(top().c, text);
    text = '';
  };
  const open = (kind: string, node: Inline & { c: Inline[] }): void => {
    flush();
    top().c.push(node);
    stack.push({ node, kind, c: node.c });
  };
  const close = (kind: string): void => {
    flush();
    const at = stack.map((f) => f.kind).lastIndexOf(kind);
    if (at <= 0) return; // a stray close: nothing to end
    stack.length = at;
  };
  for (let i = 0; i < w.length; ) {
    const c = w[i];
    if (c === '\u0000') {
      const m = /^\u0000([CEH])(\d+)\u0000/.exec(w.slice(i, i + 16));
      if (m) {
        const n = Number(m[2]);
        if (m[1] === 'E') text += escs[n];
        else if (m[1] === 'C') {
          flush();
          top().c.push({ t: 'code', v: codes[n] });
        } else {
          const f = frags[n];
          if (f.t === 'linkopen') open('link', { t: 'link', href: f.href, tail: f.tail, ...(f.bare ? { bare: true } : {}), c: [] });
          else if (f.t === 'lit') text += f.v;
          else if (f.t === 'hlopen') open('hl', { t: 'hl', spec: f.spec, c: [] });
          else {
            flush();
            top().c.push(f);
          }
        }
        i += m[0].length;
        continue;
      }
    }
    if (c === S_OPEN) open('strong', { t: 'strong', c: [] });
    else if (c === E_OPEN) open('em', { t: 'em', c: [] });
    else if (c === D_OPEN) open('del', { t: 'del', c: [] });
    else if (c === S_CLOSE) close('strong');
    else if (c === E_CLOSE) close('em');
    else if (c === D_CLOSE) close('del');
    else if (c === L_CLOSE) close('link');
    else if (c === H_CLOSE) close('hl');
    else text += c;
    i++;
  }
  flush();
  return root.c;
}

/** Add text to `into`, splitting out `#tags` and `@mentions` as chips. */
function pushText(into: Inline[], s: string): void {
  let buf = '';
  const flush = (): void => {
    if (buf) into.push({ t: 'text', v: buf });
    buf = '';
  };
  for (let i = 0; i < s.length; ) {
    const c = s[i];
    const prev = i > 0 ? s[i - 1] : '';
    if (c === '#' && tagMayStart(prev)) {
      TAG_RE.lastIndex = i;
      const m = TAG_RE.exec(s);
      if (m) {
        const name = m[1].replace(/\/+$/, '');
        if (name && !/^[\d/]+$/.test(name)) {
          flush();
          into.push({ t: 'tag', name, raw: '#' + name });
          i += 1 + name.length;
          continue;
        }
      }
    }
    if (c === '@' && (!prev || /[\s(>*~]/.test(prev))) {
      MENTION_RE.lastIndex = i;
      const m = MENTION_RE.exec(s);
      if (m) {
        const name = m[1].replace(/[.-]+$/, '');
        const colon = name.length === m[1].length ? m[2] : '';
        flush();
        into.push({ t: 'mention', name, raw: '@' + name + colon });
        i += 1 + name.length + colon.length;
        continue;
      }
    }
    buf += c;
    i++;
  }
  flush();
}

/** Characters that keep a `#` from starting a tag when right before it (the server's tag scanner). */
function tagMayStart(prev: string): boolean {
  if (!prev) return true;
  if (/[\p{L}\p{N}]/u.test(prev)) return false;
  return !'_/\\#&=+@.-:)]}%$^`'.includes(prev);
}

// ── writing ──────────────────────────────────────────────────────────────────────────────────

interface Marks {
  /** The spec of a highlight; null = none. */
  hl: string | null;
  link: { href: string; tail: string } | null;
  del: boolean;
  em: boolean;
  strong: boolean;
}

type Leaf = { t: 'text'; v: string } | { t: 'code'; v: string } | Atom;

interface Run {
  leaf: Leaf;
  m: Marks;
}

const NO_MARKS: Marks = { hl: null, link: null, del: false, em: false, strong: false };

/** Flatten a tree to runs of leaves with their marks. */
export function toRuns(nodes: Inline[], m: Marks = NO_MARKS, out: Run[] = []): Run[] {
  for (const n of nodes) {
    if (n.t === 'strong' || n.t === 'em' || n.t === 'del') toRuns(n.c, { ...m, [n.t]: true }, out);
    else if (n.t === 'hl') toRuns(n.c, { ...m, hl: n.spec }, out);
    // An address on its own is its text: it is found again when the line is read.
    else if (n.t === 'link') toRuns(n.c, n.bare ? m : { ...m, link: { href: n.href, tail: n.tail } }, out);
    else if (n.t === 'text') {
      if (n.v) out.push({ leaf: { t: 'text', v: n.v }, m });
    } else if (n.t === 'code') {
      if (n.v) out.push({ leaf: n, m });
    } else out.push({ leaf: n, m });
  }
  return out;
}

const sameLink = (a: Marks['link'], b: Marks['link']): boolean => (!a && !b) || (!!a && !!b && a.href === b.href && a.tail === b.tail);
const sameMarks = (a: Marks, b: Marks): boolean => a.hl === b.hl && a.del === b.del && a.em === b.em && a.strong === b.strong && sameLink(a.link, b.link);

/** Runs in their canonical form: tags and mentions as text, a code span holding a backtick
 *  (which no single-backtick span can hold) as text, neighbours with equal marks merged. */
export function normalizeRuns(runs: Run[]): Run[] {
  const out: Run[] = [];
  for (const r of runs) {
    let leaf = r.leaf;
    if (leaf.t === 'tag' || leaf.t === 'mention') leaf = { t: 'text', v: leaf.raw };
    if (leaf.t === 'code' && leaf.v.includes('`')) leaf = { t: 'text', v: leaf.v };
    const last = out[out.length - 1];
    if (last && last.leaf.t === 'text' && leaf.t === 'text' && sameMarks(last.m, r.m)) last.leaf = { t: 'text', v: last.leaf.v + leaf.v };
    else out.push({ leaf: { ...leaf }, m: r.m });
  }
  return out;
}

/** Runs for comparing: spaces carry no bold, italic or strike (they are written outside them). */
function compareRuns(runs: Run[]): Run[] {
  const split: Run[] = [];
  for (const r of normalizeRuns(runs)) {
    if (r.leaf.t !== 'text' || !(r.m.strong || r.m.em || r.m.del)) {
      split.push(r);
      continue;
    }
    for (const part of r.leaf.v.split(/(\s+)/)) {
      if (!part) continue;
      split.push({ leaf: { t: 'text', v: part }, m: /^\s+$/.test(part) ? { ...NO_MARKS, hl: r.m.hl, link: r.m.link } : r.m });
    }
  }
  return normalizeRuns(split);
}

/** True when two trees say the same thing (same text, formatting, links and atoms). */
export function sameInline(a: Inline[], b: Inline[]): boolean {
  const ka = compareRuns(toRuns(a)).map(runKey);
  const kb = compareRuns(toRuns(b)).map(runKey);
  return ka.length === kb.length && ka.every((k, i) => k === kb[i]);
}

function runKey(r: Run): string {
  const l = r.leaf;
  const v = l.t === 'text' || l.t === 'code' ? l.v : l.raw;
  return JSON.stringify([l.t === 'text' ? 't' : l.t === 'code' ? 'c' : 'a', v, r.m.link?.href ?? '', r.m.link?.tail ?? '', r.m.hl, r.m.del, r.m.em, r.m.strong]);
}

type Piece = { k: 'text' | 'syntax'; v: string };

const ORDER: (keyof Marks)[] = ['hl', 'link', 'del', 'em', 'strong'];

/** Whether a mark is there (a highlight's spec may be ''). */
const isOn = (v: Marks[keyof Marks]): boolean => v !== null && v !== false;

function emit(runs: Run[], level: number, out: Piece[]): void {
  if (level >= ORDER.length) {
    for (const r of runs) {
      const l = r.leaf;
      if (l.t === 'text') out.push({ k: 'text', v: l.v });
      else if (l.t === 'code') out.push({ k: 'syntax', v: '`' + l.v + '`' });
      else out.push({ k: 'syntax', v: l.raw });
    }
    return;
  }
  const key = ORDER[level];
  let i = 0;
  while (i < runs.length) {
    const on = runs[i].m[key];
    let j = i + 1;
    while (j < runs.length && (key === 'link' ? sameLink(runs[j].m.link, runs[i].m.link) : runs[j].m[key] === on)) j++;
    const group = runs.slice(i, j);
    if (!isOn(on)) emit(group, level + 1, out);
    else if (key === 'link') {
      const l = runs[i].m.link!;
      out.push({ k: 'syntax', v: '[' });
      emit(group, level + 1, out);
      out.push({ k: 'syntax', v: `](${l.href}${l.tail})` });
    } else {
      // Spaces at the edges stay outside the marks ("** a **" is not bold anywhere).
      const g = group.slice();
      const first = g[0].leaf;
      const lead = first.t === 'text' ? /^\s*/.exec(first.v)![0] : '';
      if (lead && first.t === 'text') g[0] = { ...g[0], leaf: { t: 'text', v: first.v.slice(lead.length) } };
      const lastLeaf = g[g.length - 1].leaf;
      const trail = lastLeaf.t === 'text' ? /\s*$/.exec(lastLeaf.v)![0] : '';
      if (trail && lastLeaf.t === 'text') g[g.length - 1] = { ...g[g.length - 1], leaf: { t: 'text', v: lastLeaf.v.slice(0, lastLeaf.v.length - trail.length) } };
      const inner = g.filter((r) => r.leaf.t !== 'text' || r.leaf.v);
      if (lead) out.push({ k: 'text', v: lead });
      if (inner.length) {
        const mk = key === 'hl' ? '==' : key === 'del' ? '~~' : key === 'em' ? '*' : '**';
        out.push({ k: 'syntax', v: mk + (key === 'hl' && on ? `{${String(on)}}` : '') });
        emit(inner, level + 1, out);
        out.push({ k: 'syntax', v: mk });
      }
      if (trail) out.push({ k: 'text', v: trail });
    }
    i = j;
  }
}

/** `_word_` with word edges: emphasis in most Markdown, so a literal one is escaped. */
const UNDERSCORE_EMPH = /(^|[^\p{L}\p{N}_\\])_(?=\S)([^_\n]*?\S)?_(?![\p{L}\p{N}_])/gu;

function escapeText(v: string, next: string, full: boolean): string {
  let s = v;
  if (full) {
    s = s.replace(/[\\`*[\]~]|=(?==)/g, (c) => '\\' + c);
    // A "!" right before a link or wikilink would make it an image or an embed.
    if (s.endsWith('!') && next.startsWith('[')) s = s.slice(0, -1) + '\\!';
  } else if (s.endsWith('\\') && ESCAPABLE.includes(next.charAt(0)) && next) {
    s += '\\';
  }
  return s.replace(UNDERSCORE_EMPH, (m: string, pre: string) => pre + '\\_' + m.slice(pre.length + 1, -1) + '\\_');
}

function write(nodes: Inline[], full: boolean): string {
  const pieces: Piece[] = [];
  emit(normalizeRuns(toRuns(nodes)), 0, pieces);
  let out = '';
  for (let i = 0; i < pieces.length; i++) {
    const p = pieces[i];
    if (p.k === 'syntax') out += p.v;
    else {
      const next = pieces.slice(i + 1).map((x) => x.v).join('');
      out += escapeText(p.v, next, full);
    }
  }
  return out;
}

/** Write a tree as one line of Markdown: as typed where that reads back the same, escaped where not. */
export function serializeInline(nodes: Inline[]): string {
  const plain = write(nodes, false);
  if (sameInline(parseInline(plain), nodes)) return plain;
  return write(nodes, true);
}

/** The text a reader sees (atoms as their Markdown). */
export function inlineText(nodes: Inline[]): string {
  return nodes.map((n) => ('c' in n ? inlineText(n.c) : n.t === 'text' || n.t === 'code' ? n.v : n.raw)).join('');
}

/** Visible length, counting every atom as one character (the caret model of the editor). */
export function inlineLength(nodes: Inline[]): number {
  let n = 0;
  for (const x of nodes) n += 'c' in x ? inlineLength(x.c) : x.t === 'text' || x.t === 'code' ? x.v.length : 1;
  return n;
}

/** Split a tree at a visible offset (atoms count as one): the parts before and after. */
export function splitInline(nodes: Inline[], at: number): [Inline[], Inline[]] {
  const left: Inline[] = [];
  const right: Inline[] = [];
  let pos = 0;
  for (const n of nodes) {
    const len = inlineLength([n]);
    if (pos + len <= at) left.push(n);
    else if (pos >= at) right.push(n);
    else if ('c' in n) {
      const [a, b] = splitInline(n.c, at - pos);
      if (a.length) left.push({ ...n, c: a });
      if (b.length) right.push({ ...n, c: b });
    } else if (n.t === 'text' || n.t === 'code') {
      left.push({ ...n, v: n.v.slice(0, at - pos) });
      right.push({ ...n, v: n.v.slice(at - pos) });
    } else right.push(n);
    pos += len;
  }
  return [left, right];
}

// ── atoms written fresh ──────────────────────────────────────────────────────────────────────

/** `[[target]]`, `[[target#heading]]` or `[[target|alias]]`. */
export function wikiAtom(target: string, alias?: string | null, heading?: string | null): Atom {
  const tg = target.replace(/[[\]|\n]/g, ' ').trim() + (heading ? '#' + heading.replace(/[[\]|\n]/g, ' ').trim() : '');
  const al = alias ? alias.replace(/[[\]|\n]/g, ' ').trim() : '';
  return { t: 'wiki', target: tg, alias: al || null, raw: `[[${tg}${al ? '|' + al : ''}]]` };
}

export function tagAtom(name: string): Atom {
  const n = name.replace(/^#+/, '');
  return { t: 'tag', name: n, raw: '#' + n };
}

export function mentionAtom(name: string, colon = true): Atom {
  const n = name.replace(/^@+/, '');
  return { t: 'mention', name: n, raw: '@' + n + (colon ? ':' : '') };
}

/** Wikilink target parts: note, `#heading`. */
export function wikiParts(target: string): { note: string; heading: string | null } {
  const i = target.indexOf('#');
  return i < 0 ? { note: target.trim(), heading: null } : { note: target.slice(0, i).trim(), heading: target.slice(i + 1).trim() || null };
}

// ── formatting a range ───────────────────────────────────────────────────────────────────────

export type Mark = 'strong' | 'em' | 'del' | 'code';

/** Runs (canonical) back to a tree, nesting marks in the writing order. */
function runsToTree(runs: Run[], level = 0): Inline[] {
  if (level >= ORDER.length) return runs.map((r) => ({ ...r.leaf }) as Inline);
  const key = ORDER[level];
  const out: Inline[] = [];
  let i = 0;
  while (i < runs.length) {
    const on = runs[i].m[key];
    let j = i + 1;
    while (j < runs.length && (key === 'link' ? sameLink(runs[j].m.link, runs[i].m.link) : runs[j].m[key] === on)) j++;
    const inner = runsToTree(runs.slice(i, j), level + 1);
    if (!isOn(on)) out.push(...inner);
    else if (key === 'link') out.push({ t: 'link', href: runs[i].m.link!.href, tail: runs[i].m.link!.tail, c: inner });
    else if (key === 'hl') out.push({ t: 'hl', spec: runs[i].m.hl!, c: inner });
    else out.push({ t: key as 'strong' | 'em' | 'del', c: inner });
    i = j;
  }
  return out;
}

/** Runs split so that `s` and `e` (visible offsets) fall between runs; returns [runs, first, end) indexes. */
function cutRuns(nodes: Inline[], s: number, e: number): { runs: Run[]; a: number; b: number } {
  const runs: Run[] = [];
  let pos = 0;
  let a = -1;
  let b = -1;
  for (const r of toRuns(nodes)) {
    const len = r.leaf.t === 'text' || r.leaf.t === 'code' ? r.leaf.v.length : 1;
    const cuts = [s, e].filter((x) => x > pos && x < pos + len).map((x) => x - pos);
    if (cuts.length && (r.leaf.t === 'text' || r.leaf.t === 'code')) {
      let from = 0;
      for (const c of [...new Set(cuts)].sort((x, y) => x - y)) {
        runs.push({ leaf: { ...r.leaf, v: r.leaf.v.slice(from, c) }, m: r.m });
        from = c;
      }
      runs.push({ leaf: { ...r.leaf, v: r.leaf.v.slice(from) }, m: r.m });
    } else runs.push(r);
    pos += len;
  }
  pos = 0;
  runs.forEach((r, i) => {
    if (a < 0 && pos >= s) a = i;
    pos += r.leaf.t === 'text' || r.leaf.t === 'code' ? r.leaf.v.length : 1;
    if (pos <= e) b = i + 1;
  });
  if (a < 0) a = runs.length;
  if (b < a) b = a;
  return { runs, a, b };
}

/** Whether every character in [s, e) has `mark` (inline code counts as the `code` mark). */
export function rangeHas(nodes: Inline[], s: number, e: number, mark: Mark): boolean {
  const { runs, a, b } = cutRuns(nodes, s, e);
  const part = runs.slice(a, b);
  if (!part.length) return false;
  return part.every((r) => (mark === 'code' ? r.leaf.t === 'code' : r.m[mark]));
}

/** Add `mark` to [s, e), or take it away when all of it has it already. Offsets stay valid. */
export function toggleMark(nodes: Inline[], s: number, e: number, mark: Mark): Inline[] {
  if (e <= s) return nodes;
  const has = rangeHas(nodes, s, e, mark);
  const { runs, a, b } = cutRuns(nodes, s, e);
  const mid = runs.slice(a, b);
  let next: Run[];
  if (mark === 'code') {
    next = has
      ? mid.map((r) => ({ leaf: { t: 'text', v: (r.leaf as { v: string }).v }, m: r.m }))
      : [{ leaf: { t: 'code', v: mid.map((r) => (r.leaf.t === 'text' || r.leaf.t === 'code' ? r.leaf.v : r.leaf.raw)).join('') }, m: mid[0]?.m || NO_MARKS }];
    // A code span of atoms would change the offsets: only text and code become code.
    if (!has && mid.some((r) => r.leaf.t !== 'text' && r.leaf.t !== 'code')) return nodes;
  } else next = mid.map((r) => ({ leaf: r.leaf, m: { ...r.m, [mark]: !has } }));
  return reread(runsToTree(normalizeRuns([...runs.slice(0, a), ...next, ...runs.slice(b)])));
}

/** Make [s, e) a link to `href` (null: take links away there). */
export function setLink(nodes: Inline[], s: number, e: number, href: string | null): Inline[] {
  if (e <= s) return nodes;
  const { runs, a, b } = cutRuns(nodes, s, e);
  const mid = runs.slice(a, b).map((r) => ({ leaf: r.leaf, m: { ...r.m, link: href ? { href, tail: '' } : null } }));
  return reread(runsToTree(normalizeRuns([...runs.slice(0, a), ...mid, ...runs.slice(b)])));
}

/** Highlight [s, e) with `spec` (a colour, a colour and a meaning; null takes it away). */
export function setHighlight(nodes: Inline[], s: number, e: number, spec: string | null): Inline[] {
  if (e <= s) return nodes;
  const { runs, a, b } = cutRuns(nodes, s, e);
  const mid = runs.slice(a, b).map((r) => ({ leaf: r.leaf, m: { ...r.m, hl: spec } }));
  return reread(runsToTree(normalizeRuns([...runs.slice(0, a), ...mid, ...runs.slice(b)])));
}

/** The highlight around visible offset `at`, with its extent. */
export function highlightAt(nodes: Inline[], at: number): { spec: string; s: number; e: number } | null {
  let pos = 0;
  let found: { spec: string; s: number; e: number } | null = null;
  for (const r of toRuns(nodes)) {
    const len = r.leaf.t === 'text' || r.leaf.t === 'code' ? r.leaf.v.length : 1;
    if (r.m.hl !== null) {
      if (found && found.spec === r.m.hl && found.e === pos) found.e = pos + len;
      else if (at >= pos && at <= pos + len) found = { spec: r.m.hl, s: pos, e: pos + len };
    }
    pos += len;
  }
  return found;
}

/** The tree as it reads back from its Markdown (tags and mentions are atoms again, so offsets hold). */
const reread = (nodes: Inline[]): Inline[] => parseInline(serializeInline(nodes));

/** The link around visible offset `at`, with its extent. */
export function linkAt(nodes: Inline[], at: number): { href: string; s: number; e: number } | null {
  let pos = 0;
  let found: { href: string; s: number; e: number } | null = null;
  for (const r of toRuns(nodes)) {
    const len = r.leaf.t === 'text' || r.leaf.t === 'code' ? r.leaf.v.length : 1;
    if (r.m.link) {
      if (found && found.href === r.m.link.href && found.e === pos) found.e = pos + len;
      else if (at >= pos && at <= pos + len) found = { href: r.m.link.href, s: pos, e: pos + len };
    }
    pos += len;
  }
  return found;
}
