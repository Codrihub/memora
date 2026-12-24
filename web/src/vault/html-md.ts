// Pasted HTML as Markdown for the Canvas editor: headings, paragraphs, lists and tasks, quotes,
// code, tables, rules, links, images and emphasis are kept; styles, classes, scripts and
// everything else are dropped. Text is escaped by the same writer the editor uses.

import { escapeCell, escapeLineStart } from './blocks';
import * as M from './md-inline';
import { HL_COLORS } from '../ui/highlight';

const SKIP = new Set(['SCRIPT', 'STYLE', 'HEAD', 'META', 'LINK', 'TEMPLATE', 'NOSCRIPT', 'IFRAME', 'OBJECT', 'SVG', 'BUTTON', 'INPUT', 'SELECT', 'TEXTAREA']);
const BLOCKS = new Set(['P', 'DIV', 'SECTION', 'ARTICLE', 'MAIN', 'HEADER', 'FOOTER', 'ASIDE', 'NAV', 'FIGURE', 'FIGCAPTION', 'DL', 'DT', 'DD', 'BODY', 'CENTER', 'DETAILS', 'SUMMARY']);

/** Markdown for an HTML fragment ('' when it holds no text). */
export function htmlToMarkdown(html: string): string {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  const out: string[] = [];
  blocks(doc.body, out, '');
  return out
    .join('\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

function blocks(node: Node, out: string[], indent: string): void {
  let run: Node[] = [];
  const flush = (): void => {
    if (!run.length) return;
    const lines: M.Inline[][] = [[]];
    for (const n of run) inline(n, lines);
    run = [];
    for (const l of lines) {
      const md = M.serializeInline(l).trim();
      if (md) out.push(indent + escapeLineStart(md), '');
    }
  };
  for (const n of Array.from(node.childNodes)) {
    if (!(n instanceof Element)) {
      if (n.nodeType === Node.TEXT_NODE) run.push(n);
      continue;
    }
    const tag = n.tagName.toUpperCase();
    if (SKIP.has(tag)) continue;
    const h = /^H([1-6])$/.exec(tag);
    if (h) {
      flush();
      const md = M.serializeInline(inlineOne(n)).trim();
      if (md) out.push('#'.repeat(Number(h[1])) + ' ' + md, '');
    } else if (tag === 'UL' || tag === 'OL') {
      flush();
      list(n, out, indent, tag === 'OL');
      out.push('');
    } else if (tag === 'BLOCKQUOTE') {
      flush();
      const inner: string[] = [];
      blocks(n, inner, '');
      const text = inner.join('\n').replace(/\n{3,}/g, '\n\n').trim();
      if (text) out.push(...text.split('\n').map((l) => (l ? '> ' + l : '>')), '');
    } else if (tag === 'PRE') {
      flush();
      const code = (n.textContent || '').replace(/\n$/, '');
      const fence = /^\s*```/m.test(code) ? '~~~' : '```';
      const lang = /language-([\w+-]+)/.exec(n.querySelector('code')?.className || n.className)?.[1] || '';
      out.push(fence + lang, ...code.split('\n'), fence, '');
    } else if (tag === 'TABLE') {
      flush();
      table(n, out);
    } else if (tag === 'HR') {
      flush();
      out.push('---', '');
    } else if (tag === 'BR') {
      run.push(n);
    } else if (BLOCKS.has(tag) || tag === 'LI') {
      flush();
      blocks(n, out, indent);
    } else run.push(n);
  }
  flush();
}

function list(node: Element, out: string[], indent: string, ordered: boolean): void {
  let k = Number(node.getAttribute('start')) || 1;
  for (const li of Array.from(node.children)) {
    if (li.tagName.toUpperCase() !== 'LI') continue;
    const box = li.querySelector(':scope > input[type=checkbox], :scope > p > input[type=checkbox]') as HTMLInputElement | null;
    const own: Node[] = [];
    const nested: Element[] = [];
    for (const c of Array.from(li.childNodes)) {
      if (c instanceof Element && (c.tagName === 'UL' || c.tagName === 'OL')) nested.push(c);
      else own.push(c);
    }
    const lines: M.Inline[][] = [[]];
    for (const c of own) inline(c, lines);
    const md = M.serializeInline(lines.flatMap((l, i) => (i ? [{ t: 'text', v: ' ' } as M.Inline, ...l] : l))).trim();
    const marker = ordered ? `${k++}. ` : '- ';
    const task = box ? (box.checked ? '[x] ' : '[ ] ') : '';
    out.push(indent + marker + task + (task ? md : /^\[[ xX]\]\s/.test(md) ? '\\' + md : md));
    for (const n of nested) list(n, out, indent + '  ', n.tagName === 'OL');
  }
}

function table(node: Element, out: string[]): void {
  const rows = Array.from(node.querySelectorAll('tr'))
    .map((tr) => Array.from(tr.children).filter((c) => /^T[HD]$/i.test(c.tagName)))
    .filter((r) => r.length);
  if (!rows.length) return;
  const width = Math.max(...rows.map((r) => r.length));
  const cell = (c: Element | undefined): string => (c ? escapeCell(M.serializeInline(inlineOne(c)).trim()) : '');
  const line = (r: Element[]): string => '| ' + Array.from({ length: width }, (_, i) => cell(r[i])).join(' | ') + ' |';
  out.push(line(rows[0]), '| ' + Array.from({ length: width }, () => '---').join(' | ') + ' |', ...rows.slice(1).map(line), '');
}

/** The inline content of one element, as one line. */
function inlineOne(n: Element): M.Inline[] {
  const lines: M.Inline[][] = [[]];
  inline(n, lines, true);
  return lines.flatMap((l, i) => (i ? [{ t: 'text', v: ' ' } as M.Inline, ...l] : l));
}

/** Inline content into `lines` (a `<br>` starts a new line). */
function inline(n: Node, lines: M.Inline[][], root = false): void {
  const into = (): M.Inline[] => lines[lines.length - 1];
  if (n.nodeType === Node.TEXT_NODE) {
    const v = (n.textContent || '').replace(/[\s\u00A0]+/g, ' ');
    if (v) into().push({ t: 'text', v });
    return;
  }
  if (!(n instanceof HTMLElement)) return;
  const tag = n.tagName.toUpperCase();
  if (SKIP.has(tag)) return;
  if (tag === 'BR') {
    lines.push([]);
    return;
  }
  if (tag === 'IMG') {
    const src = n.getAttribute('src') || '';
    if (/^https?:\/\//i.test(src)) {
      const alt = (n.getAttribute('alt') || '').replace(/[[\]\n]/g, ' ').trim();
      into().push({ t: 'img', alt, src, title: null, raw: `![${alt}](${/\s/.test(src) ? `<${src}>` : src})` });
    }
    return;
  }
  if (tag === 'CODE' || tag === 'KBD' || tag === 'SAMP') {
    const v = (n.textContent || '').replace(/\s+/g, ' ');
    if (v) into().push({ t: 'code', v });
    return;
  }
  const kids = (): M.Inline[] => {
    const sub: M.Inline[][] = [[]];
    n.childNodes.forEach((c) => inline(c, sub));
    return sub.flatMap((l, i) => (i ? [{ t: 'text', v: ' ' } as M.Inline, ...l] : l));
  };
  const st = n.style;
  const weight = st.fontWeight;
  const bold = (tag === 'B' || tag === 'STRONG' || /^(bold|bolder|[6-9]00)$/.test(weight)) && !/^(normal|[1-4]00)$/.test(weight);
  const italic = tag === 'I' || tag === 'EM' || st.fontStyle === 'italic';
  const strike = tag === 'S' || tag === 'DEL' || tag === 'STRIKE' || st.textDecoration.includes('line-through');
  if (tag === 'A') {
    const href = n.getAttribute('href') || '';
    const c = kids();
    into().push(...(/^https?:\/\//i.test(href) ? [{ t: 'link', href, tail: '', c } as M.Inline] : c));
    return;
  }
  if (tag === 'U') {
    into().push({ t: 'hl', spec: 'underline', c: kids() });
    return;
  }
  if (tag === 'MARK') {
    const hex = st.getPropertyValue('--hl').trim();
    into().push({ t: 'hl', spec: [n.classList.contains('ul') ? 'underline' : '', /^#[0-9a-f]{6}$/i.test(hex) && hex !== HL_COLORS.yellow ? hex : ''].filter(Boolean).join(' '), c: kids() });
    return;
  }
  if (!root && (bold || italic || strike)) {
    let c: M.Inline[] = kids();
    if (strike) c = [{ t: 'del', c }];
    if (italic) c = [{ t: 'em', c }];
    if (bold) c = [{ t: 'strong', c }];
    into().push(...c);
    return;
  }
  n.childNodes.forEach((c) => inline(c, lines));
}
