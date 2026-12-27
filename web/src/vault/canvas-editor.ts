// The Canvas editor: edit a note the way it looks. Each block of the note (blocks.ts) is drawn
// like the reader draws it and edited in place; Markdown stays the note's only format.
//
// Only blocks the person changed get new Markdown (written from their parts, see blocks.ts);
// every other block keeps its text byte for byte, so opening and closing the editor never
// changes a note. Text blocks are one `contenteditable` each; links, tags, mentions, images and
// boards in them are chips; code, raw Markdown and frontmatter get plain fields.

import { sift } from '../sift';
import { attr, el, esc, useStyles } from '../dom';
import { t } from '../i18n';
import { allNotes, isBoard, noteTitle } from '../state';
import { toast } from '../toast';
import * as B from './blocks';
import { CANVAS_CSS } from './canvas-styles';
import { htmlToMarkdown } from './html-md';
import { I } from './icons';
import { IMAGE_ACCEPT, noteImages, type VaultImage } from './images';
import * as M from './md-inline';
import { HL_COLORS, hlSpec } from '../ui/highlight';
import { baseName, dirOf, ROOT_LABEL } from './store';
import { openMenu } from './ui';

export interface CanvasHost {
  /** The note being edited. */
  path(): string | null;
  /** The note's Markdown after an edit. */
  changed(md: string): void;
  save(): void;
  close(): void;
  openNote(path: string): void;
  openTag(tag: string): void;
  /** A link to a note that does not exist yet was opened. */
  offerCreate(name: string, at: HTMLElement): void;
  /** The text a wikilink to `path` gets from this note (its name, or Folder/Name when ambiguous). */
  linkText(path: string): string;
  /** Upload images beside the note; their Markdown lines. */
  uploadImages(files: File[]): Promise<string[]>;
  /** "Add board": create or pick a board, then `put` its `![[…]]` line. */
  addBoard(at: HTMLElement, put: (line: string) => void): void;
}

export interface CanvasApi {
  root: HTMLElement;
  /** The note's Markdown now. */
  text(): string;
  /** Replace the text (an agent's update, a restored draft); the caret stays near where it was. */
  setText(md: string): void;
  /** A toolbar button (`b`, `i`, `h`, `ul`, `task`, `quote`, `code`, `link`, `wiki`, `img`, `board`). */
  format(k: string): void;
  focus(): void;
  /** Roughly where the caret is in the Markdown (for switching to the Markdown editor). */
  sourceOffset(): number;
  /** Put the caret near a Markdown offset. */
  focusSource(offset: number): void;
  destroy(): void;
}

const TEXT_KINDS: B.BlockKind[] = ['paragraph', 'heading', 'item', 'quote'];
const FILLER = '\uFEFF';
const IMAGE_EXT = /\.(png|jpe?g|gif|webp|avif|bmp|ico)$/i;

const svg = (d: string): string =>
  `<svg class="vx-i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${d}</svg>`;
const IC = {
  grip: svg('<circle cx="9" cy="6" r="1.1"/><circle cx="15" cy="6" r="1.1"/><circle cx="9" cy="12" r="1.1"/><circle cx="15" cy="12" r="1.1"/><circle cx="9" cy="18" r="1.1"/><circle cx="15" cy="18" r="1.1"/>'),
  text: svg('<path d="M5 6V5h14v1M12 5v14M9.5 19h5"/>'),
  h1: svg('<path d="M4 6v12M12 6v12M4 12h8"/><path d="M16.5 9.5 19 8v10"/>'),
  h2: svg('<path d="M4 6v12M12 6v12M4 12h8"/><path d="M16 10a2.2 2.2 0 0 1 4.3.6c0 1.6-4.3 3.6-4.3 7.4h4.5"/>'),
  h3: svg('<path d="M4 6v12M12 6v12M4 12h8"/><path d="M16 8.5h4l-2.4 3a2.5 2.5 0 1 1-1.8 4.3"/>'),
  ol: svg('<path d="M10 6h10M10 12h10M10 18h10"/><path d="M4 5l1.5-1v5M4 14.5a1.5 1.5 0 0 1 3 .2c0 1-3 2-3 3.3h3"/>'),
  table: svg('<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><path d="M3.5 10h17M3.5 15h17M10 4.5v15"/>'),
  rule: svg('<path d="M4 12h16"/><path d="M8 7h8M8 17h8" opacity=".45"/>'),
  plus: I.plus,
  open: svg('<path d="M14 4h6v6M20 4l-9 9"/><path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/>'),
  tag: svg('<path d="M3 12V4a1 1 0 0 1 1-1h8l9 9-9 9z"/><circle cx="7.5" cy="7.5" r="1.3"/>'),
};

interface View {
  b: B.Block;
  el: HTMLElement;
  /** The editable element of a text block (or the card of an atomic one). */
  body: HTMLElement;
  /** Edited since it was last drawn (drawn again, with chips, when the caret leaves it). */
  dirty: boolean;
  /** The block's text when it was drawn: an edit that comes back to the same content keeps it. */
  orig: string;
}

interface Snap {
  text: string;
  at: { i: number; off: number };
}

interface Pop {
  kind: 'note' | 'at' | 'slash';
  box: HTMLElement;
  items: PopItem[];
  i: number;
  view: View;
  /** The text node and offset where the trigger (`[[`, `@`, `/`) starts. */
  node: Text;
  from: number;
}

interface PopItem {
  label: string;
  hint: string;
  icon: string;
  run: () => void;
}

/** Mount the Canvas editor for `md` into `host`. */
export function mountCanvas(container: HTMLElement, md: string, h: CanvasHost): CanvasApi {
  useStyles('vx-canvas-css', CANVAS_CSS);
  const root = el('div', 'cv');
  const page = el('div', 'cv-doc vx-prose');
  page.dir = 'auto';
  root.appendChild(page);
  const tail = el('div', 'cv-tail');
  tail.setAttribute('aria-hidden', 'true');
  root.appendChild(tail);
  container.appendChild(root);

  let doc = B.parseDoc(md);
  let views: View[] = [];
  let pop: Pop | null = null;
  let chipPop: HTMLElement | null = null;
  let images: Map<string, string> | null = null;
  let destroyed = false;
  const hist = { stack: [{ text: md, at: { i: 0, off: 0 } }] as Snap[], i: 0, last: 0, block: -1 };

  // ── drawing ────────────────────────────────────────────────────────────────────────────────

  const viewOf = (node: Node | null): View | null => {
    const e = node instanceof Element ? node : node?.parentElement;
    const b = e?.closest<HTMLElement>('.cv-b');
    return b ? views.find((v) => v.el === b) || null : null;
  };
  const indexOf = (v: View): number => doc.blocks.indexOf(v.b);
  /** The view of `v`'s block now (it may have been drawn again since a menu opened). */
  const live = (v: View): View | null => (views.includes(v) ? v : views.find((x) => x.b.id === v.b.id) || null);
  /** Run `fn` with the current view of `v`, if its block is still there. */
  const withLive =
    (v: View, fn: (lv: View) => void): (() => void) =>
    () => {
      const lv = live(v);
      if (lv) fn(lv);
    };

  function ensureCaretPlace(): void {
    // An empty note gets one empty paragraph to type into (it writes nothing).
    if (!doc.blocks.length) doc.blocks.push(B.newBlock('paragraph', '', ''));
  }

  function drawAll(): void {
    ensureCaretPlace();
    page.innerHTML = '';
    views = doc.blocks.map((b) => drawBlock(b));
    views.forEach((v) => page.appendChild(v.el));
    paintEmpty();
  }

  function paintEmpty(): void {
    const only = doc.blocks.length === 1 && doc.blocks[0].kind === 'paragraph' && !doc.blocks[0].src.trim();
    root.classList.toggle('cv-blank', only);
  }

  /** Draw block `b` (a new view; the caller puts it in place). */
  function drawBlock(b: B.Block): View {
    const wrap = el('div', 'cv-b');
    wrap.dataset.k = b.kind;
    const handle = el('div', 'cv-h');
    handle.contentEditable = 'false';
    handle.innerHTML = `<button type="button" class="cv-hb" data-add tabindex="-1" aria-label="${attr(t('Add a block'))}" title="${attr(t('Add a block'))}">${IC.plus}</button><button type="button" class="cv-hb cv-grip" data-grip tabindex="-1" aria-label="${attr(t('Move or change this block'))}" title="${attr(t('Drag to move, click for options'))}">${IC.grip}</button>`;
    wrap.appendChild(handle);
    const d = B.readBlock(b);
    let body: HTMLElement;
    switch (d.kind) {
      case 'paragraph':
        body = editable('p', d.inl);
        body.dataset.ph = t('Type / for blocks');
        break;
      case 'heading':
        body = editable(`h${Math.min(d.level, 6)}` as 'h1', d.inl);
        body.dataset.ph = t('Heading');
        break;
      case 'item': {
        const li = el('div', 'cv-li');
        const depth = depthOf(d.indent);
        li.style.setProperty('--d', String(depth));
        const num = /^\d+/.exec(d.marker);
        li.dataset.m = d.task !== null ? 'task' : num ? 'ol' : 'ul';
        if (num) li.dataset.n = d.marker;
        li.dataset.depth = String(depth % 3);
        if (d.task !== null) {
          const box = document.createElement('input');
          box.type = 'checkbox';
          box.checked = d.task !== ' ';
          box.contentEditable = 'false';
          box.setAttribute('aria-label', t('Done'));
          box.tabIndex = -1;
          li.appendChild(box);
          if (box.checked) li.classList.add('done');
        }
        body = editable('span', d.inl);
        body.dataset.ph = d.task !== null ? t('To-do') : t('List item');
        li.appendChild(body);
        wrap.appendChild(li);
        return finish(b, wrap, body);
      }
      case 'quote': {
        body = el('blockquote', 'cv-t');
        body.contentEditable = 'true';
        d.lines.forEach((l, i) => {
          if (i) body.appendChild(document.createElement('br'));
          body.appendChild(inlineDom(l.inl));
        });
        if (d.callout) {
          body.classList.add('cv-callout');
          body.dataset.c = d.callout;
        }
        body.dataset.ph = t('Quote');
        fill(body);
        break;
      }
      case 'code': {
        body = el('div', 'cv-code');
        body.innerHTML = `<input class="cv-lang" spellcheck="false" placeholder="${attr(t('Language'))}" aria-label="${attr(t('Language'))}" value="${attr(d.info)}"><textarea class="cv-ta" spellcheck="false" aria-label="${attr(t('Code'))}"></textarea>`;
        const ta = body.querySelector('textarea')!;
        ta.value = d.body;
        requestAnimationFrame(() => autosize(ta));
        break;
      }
      case 'table':
        body = tableEl(d);
        break;
      case 'rule':
        body = el('div', 'cv-rule');
        body.tabIndex = 0;
        body.setAttribute('role', 'separator');
        body.innerHTML = '<hr>';
        break;
      case 'image':
      case 'embed':
        body = d.kind === 'image' ? imageEl(d) : embedEl(d);
        break;
      case 'frontmatter':
        body = d.rows ? propsEl(d) : rawEl(b.src, true);
        break;
      default:
        body = rawEl(b.src, false);
    }
    wrap.appendChild(body);
    return finish(b, wrap, body);
  }

  function finish(b: B.Block, wrap: HTMLElement, body: HTMLElement): View {
    return { b, el: wrap, body, dirty: false, orig: b.src };
  }

  function editable(tag: keyof HTMLElementTagNameMap, inl: M.Inline[]): HTMLElement {
    const e = el(tag, 'cv-t') as HTMLElement;
    e.contentEditable = 'true';
    e.spellcheck = true;
    e.appendChild(inlineDom(inl));
    fill(e);
    return e;
  }

  function depthOf(indent: string): number {
    const unit = B.indentUnit(doc);
    const n = indent.replace(/\t/g, unit === '\t' ? '\t' : unit).length;
    return unit === '\t' ? (indent.match(/\t/g) || []).length + Math.floor(indent.replace(/\t/g, '').length / 2) : Math.round(n / Math.max(1, unit.length));
  }

  function autosize(ta: HTMLTextAreaElement): void {
    ta.style.height = 'auto';
    ta.style.height = ta.scrollHeight + 2 + 'px';
  }

  // ── inline content ─────────────────────────────────────────────────────────────────────────

  function inlineDom(nodes: M.Inline[]): DocumentFragment {
    const f = document.createDocumentFragment();
    for (const n of nodes) {
      if (n.t === 'text') f.appendChild(document.createTextNode(n.v));
      else if (n.t === 'strong' || n.t === 'em' || n.t === 'del') {
        const e = document.createElement(n.t);
        e.appendChild(inlineDom(n.c));
        f.appendChild(e);
      } else if (n.t === 'hl') {
        const e = document.createElement('mark');
        const { color, underline, note } = hlSpec(n.spec);
        e.className = underline ? 'hl ul' : 'hl';
        e.dataset.hl = n.spec;
        e.style.setProperty('--hl', color);
        if (note) e.title = note;
        e.appendChild(inlineDom(n.c));
        f.appendChild(e);
      } else if (n.t === 'code') {
        const e = document.createElement('code');
        e.textContent = n.v;
        f.appendChild(e);
      } else if (n.t === 'link') {
        const a = document.createElement('a');
        a.href = n.href;
        a.dataset.href = n.href;
        if (n.tail) a.dataset.tail = n.tail;
        if (n.bare) a.dataset.bare = '';
        a.title = n.href;
        a.appendChild(inlineDom(n.c));
        f.appendChild(a);
      } else f.appendChild(chip(n));
    }
    return f;
  }

  function chip(n: M.Atom): HTMLElement {
    const s = el('span', 'cv-a');
    s.contentEditable = 'false';
    s.dataset.md = n.raw;
    s.tabIndex = -1;
    if (n.t === 'wiki' || (n.t === 'embed' && !IMAGE_EXT.test(n.target.split(/[#|?]/)[0]))) {
      const { note } = M.wikiParts(n.target);
      const p = resolve(note);
      const shown = n.t === 'wiki' && n.alias ? n.alias : n.target.split('/').pop() || n.target;
      s.classList.add('cv-wl');
      if (!p) s.classList.add('broken');
      const board = !!p && isBoard(p);
      s.innerHTML = `${board ? I.board : n.t === 'embed' ? I.note : ''}<span>${esc(shown)}</span>`;
      s.title = p ? `${noteTitle(p)} · ${dirOf(p) || ROOT_LABEL}` : t('Not created yet. Click to create it.');
      if (board) s.classList.add('kb');
    } else if (n.t === 'embed' || n.t === 'img') {
      s.classList.add('cv-im');
      const src = n.t === 'img' ? n.src : n.target;
      const url = imageUrl(src, n.t === 'embed');
      s.dataset.src = src;
      s.innerHTML = url ? `<img alt="${attr(n.t === 'img' ? n.alt : '')}" src="${attr(url)}" loading="lazy" referrerpolicy="no-referrer">` : `${I.image}<span>${esc(src)}</span>`;
      s.title = src;
    } else if (n.t === 'tag') {
      s.classList.add('cv-tag');
      s.textContent = '#' + n.name;
      s.title = t('Notes tagged #{tag}', { tag: n.name });
    } else {
      s.classList.add('cv-at');
      s.textContent = n.raw;
      if (/^mnemo$/i.test(n.name)) s.title = t('Ask Mnemo here; it answers under the line');
    }
    return s;
  }

  /** A text node next to chips so the caret has somewhere to go (never written to the note). */
  function fill(e: HTMLElement): void {
    e.querySelectorAll<HTMLElement>('.cv-a').forEach((a) => {
      const next = a.nextSibling;
      if (!next || (next instanceof HTMLElement && (next.classList.contains('cv-a') || next.tagName === 'BR'))) a.after(document.createTextNode(FILLER));
      const prev = a.previousSibling;
      if (!prev) a.before(document.createTextNode(FILLER));
    });
  }

  /** The inline tree of an editable element, line by line (`<br>` and block elements end a line). */
  function domLines(e: HTMLElement): M.Inline[][] {
    type Proto = { t: 'strong' | 'em' | 'del' } | { t: 'hl'; spec: string } | { t: 'link'; href: string; tail: string };
    const lines: M.Inline[][] = [];
    const open: Proto[] = [];
    let stack: M.Inline[][] = [];
    const newLine = (): void => {
      const line: M.Inline[] = [];
      lines.push(line);
      stack = [line];
      // Formatting open across a line break goes on in the next line.
      for (const p of open) {
        const n = { ...p, c: [] as M.Inline[] } as M.Inline & { c: M.Inline[] };
        stack[stack.length - 1].push(n);
        stack.push(n.c);
      }
    };
    const push = (x: M.Inline): void => void stack[stack.length - 1].push(x);
    const lineEmpty = (): boolean => !M.inlineLength(lines[lines.length - 1]);
    const walk = (node: Node): void => {
      for (const n of Array.from(node.childNodes)) {
        if (n.nodeType === Node.TEXT_NODE) {
          const v = (n as Text).data.replace(/\uFEFF/g, '').replace(/\u00A0/g, ' ').replace(/[\r\n]+/g, ' ');
          if (v) push({ t: 'text', v });
          continue;
        }
        if (!(n instanceof HTMLElement)) continue;
        if (n.dataset.md != null) {
          M.parseInline(n.dataset.md).forEach(push);
          continue;
        }
        if (n.dataset.rawmd != null) {
          M.parseInline((n.textContent || '').replace(/\uFEFF/g, '')).forEach(push);
          continue;
        }
        const tag = n.tagName;
        if (tag === 'BR') {
          newLine();
          continue;
        }
        if (tag === 'DIV' || tag === 'P') {
          if (!lineEmpty()) newLine();
          walk(n);
          newLine();
          continue;
        }
        if (tag === 'INPUT' || tag === 'IMG' || tag === 'BUTTON' || n instanceof SVGElement) continue;
        if (tag === 'CODE') {
          const v = (n.textContent || '').replace(/\uFEFF/g, '').replace(/\u00A0/g, ' ');
          if (v) push({ t: 'code', v });
          continue;
        }
        const st = n.style;
        let proto: Proto | null = null;
        if (tag === 'A') {
          const href = n.dataset.href || n.getAttribute('href') || '';
          // An address on its own is its text, which may have been edited.
          if (/^https?:\/\//i.test(href) && n.dataset.bare == null) proto = { t: 'link', href, tail: n.dataset.tail || '' };
        } else if (tag === 'U') proto = { t: 'hl', spec: 'underline' };
        else if (tag === 'MARK') proto = { t: 'hl', spec: n.dataset.hl ?? '' };
        else if (tag === 'STRONG' || tag === 'B' || /^(bold|[6-9]00)$/.test(st.fontWeight)) proto = { t: 'strong' };
        else if (tag === 'EM' || tag === 'I' || st.fontStyle === 'italic') proto = { t: 'em' };
        else if (tag === 'DEL' || tag === 'S' || tag === 'STRIKE' || st.textDecoration.includes('line-through')) proto = { t: 'del' };
        if (!proto) {
          walk(n);
          continue;
        }
        const node = { ...proto, c: [] as M.Inline[] } as M.Inline & { c: M.Inline[] };
        push(node);
        open.push(proto);
        stack.push(node.c);
        walk(n);
        open.pop();
        stack.pop();
      }
    };
    newLine();
    walk(e);
    // The browser's closing <br> (or block) adds no line of its own.
    const last = e.lastChild;
    if (lines.length > 1 && lineEmpty() && last && (last.nodeName === 'BR' || last.nodeName === 'DIV' || last.nodeName === 'P')) lines.pop();
    return lines;
  }

  const domInline = (e: HTMLElement): M.Inline[] => domLines(e).reduce<M.Inline[]>((a, l, i) => (i ? [...a, { t: 'text', v: ' ' }, ...l] : l), []);

  // ── caret ──────────────────────────────────────────────────────────────────────────────────

  /** Visible offset of (node, offset) inside `body`: atoms count one, fillers none, `<br>` one. */
  function offsetOf(body: HTMLElement, node: Node, offset: number): number {
    let n = 0;
    let done = false;
    const visit = (x: Node): void => {
      if (done) return;
      if (x === node && x.nodeType === Node.TEXT_NODE) {
        n += (x as Text).data.slice(0, offset).replace(/\uFEFF/g, '').length;
        done = true;
        return;
      }
      if (x.nodeType === Node.TEXT_NODE) {
        n += (x as Text).data.replace(/\uFEFF/g, '').length;
        return;
      }
      if (x instanceof HTMLElement && x !== body) {
        if (x.dataset.md != null || x.tagName === 'BR') {
          n += 1;
          return;
        }
        if (x.tagName === 'INPUT') return;
      }
      const kids = Array.from(x.childNodes);
      for (let i = 0; i < kids.length; i++) {
        if (x === node && i === offset) {
          done = true;
          return;
        }
        visit(kids[i]);
        if (done) return;
      }
      if (x === node) done = true;
    };
    visit(body);
    return n;
  }

  function selection(body: HTMLElement): { s: number; e: number } | null {
    const sel = document.getSelection();
    if (!sel || !sel.rangeCount) return null;
    const r = sel.getRangeAt(0);
    if (!body.contains(r.startContainer) || !body.contains(r.endContainer)) return null;
    return { s: offsetOf(body, r.startContainer, r.startOffset), e: offsetOf(body, r.endContainer, r.endOffset) };
  }

  /** Put the caret (or a selection to `end`) at visible offsets of `body`. */
  function setCaret(body: HTMLElement, off: number, end = off): void {
    const at = (target: number): { node: Node; offset: number } => {
      let left = target;
      let found: { node: Node; offset: number } | null = null;
      const visit = (x: Node): void => {
        if (found) return;
        if (x.nodeType === Node.TEXT_NODE) {
          const data = (x as Text).data;
          const len = data.replace(/\uFEFF/g, '').length;
          if (left <= len) {
            // Skip fillers to the raw index.
            let raw = 0;
            let seen = 0;
            while (raw < data.length && (seen < left || data[raw] === FILLER)) {
              if (data[raw] !== FILLER) seen++;
              raw++;
            }
            found = { node: x, offset: raw };
            return;
          }
          left -= len;
          return;
        }
        if (x instanceof HTMLElement && x !== body && (x.dataset.md != null || x.tagName === 'BR')) {
          if (left === 0) {
            found = { node: x.parentNode!, offset: Array.from(x.parentNode!.childNodes).indexOf(x) };
            return;
          }
          left -= 1;
          if (left === 0 && !x.nextSibling) found = { node: x.parentNode!, offset: Array.from(x.parentNode!.childNodes).indexOf(x) + 1 };
          return;
        }
        x.childNodes.forEach(visit);
      };
      visit(body);
      return found || { node: body, offset: body.childNodes.length };
    };
    const a = at(off);
    const b = end === off ? a : at(end);
    const sel = document.getSelection();
    if (!sel) return;
    const r = document.createRange();
    r.setStart(a.node, a.offset);
    r.setEnd(b.node, b.offset);
    sel.removeAllRanges();
    sel.addRange(r);
  }

  const visibleLength = (body: HTMLElement): number => offsetOf(body, body, body.childNodes.length);

  /** Focus block `i` at a visible offset (-1: the end). */
  function focusBlock(i: number, off = 0): void {
    const v = views[Math.max(0, Math.min(i, views.length - 1))];
    if (!v) return;
    const ed = editableOf(v);
    if (ed instanceof HTMLTextAreaElement || ed instanceof HTMLInputElement) {
      ed.focus({ preventScroll: false });
      const p = off < 0 ? ed.value.length : Math.min(off, ed.value.length);
      ed.setSelectionRange(p, p);
      return;
    }
    ed.focus({ preventScroll: true });
    if (ed.isContentEditable) setCaret(ed, off < 0 ? visibleLength(ed) : off);
    ed.scrollIntoView({ block: 'nearest' });
  }

  /** Where typing goes in a view: its editable element, its first field, or the card itself. */
  function editableOf(v: View): HTMLElement {
    if (v.body.isContentEditable) return v.body;
    return (
      v.body.querySelector<HTMLElement>('textarea') ||
      v.body.querySelector<HTMLElement>('[contenteditable=true]') ||
      v.body.querySelector<HTMLElement>('input:not([type=checkbox])') ||
      v.body
    );
  }

  // ── model updates ──────────────────────────────────────────────────────────────────────────

  /** Read a view's parts back from its DOM. */
  function readView(v: View): B.BlockData | null {
    const d = B.readBlock({ kind: v.b.kind, src: v.orig });
    switch (d.kind) {
      case 'paragraph':
      case 'heading':
        return { ...d, inl: domInline(v.body) };
      case 'item': {
        const box = v.el.querySelector<HTMLInputElement>('input[type=checkbox]');
        return { ...d, inl: domInline(v.body), task: d.task === null ? null : box?.checked ? (d.task === 'X' ? 'X' : 'x') : ' ' };
      }
      case 'quote': {
        const lines = domLines(v.body);
        return { ...d, lines: lines.map((inl, i) => ({ raw: d.lines[i]?.raw ?? null, inl })) };
      }
      case 'code': {
        const ta = v.body.querySelector('textarea')!;
        const lang = v.body.querySelector<HTMLInputElement>('.cv-lang')!;
        return { ...d, body: ta.value, info: lang.value.trim().replace(/\s+/g, '-') };
      }
      case 'table': {
        const rows = Array.from(v.body.querySelectorAll('tr')).map((tr) => Array.from(tr.querySelectorAll<HTMLElement>('th,td')).map((c) => M.serializeInline(domInline(c))));
        return { ...d, rows };
      }
      case 'image': {
        const cap = v.body.querySelector<HTMLElement>('figcaption');
        if (!cap) return d;
        return { ...d, node: withAlt(d.node, (cap.textContent || '').replace(/\uFEFF/g, '').replace(/[\]\n]/g, ' ').trim()) };
      }
      case 'frontmatter': {
        if (!d.rows) {
          const ta = v.body.querySelector('textarea');
          return ta ? { ...d, body: ta.value } : d;
        }
        const rows: B.FmRow[] = Array.from(v.body.querySelectorAll<HTMLElement>('.cv-prow')).map((r) => {
          const key = r.querySelector<HTMLInputElement>('.cv-pk')!.value;
          const value = r.dataset.tags != null ? r.dataset.value || '' : r.querySelector<HTMLInputElement>('.cv-pv')!.value;
          const orig = d.rows!.find((o) => o.raw !== null && o.raw === r.dataset.raw);
          return { key, value, raw: orig && orig.key === key && orig.value === value ? orig.raw : null };
        });
        return { ...d, rows };
      }
      case 'raw': {
        const ta = v.body.querySelector('textarea') || (v.body instanceof HTMLTextAreaElement ? v.body : null);
        return ta ? { kind: 'raw', src: ta.value } : d;
      }
      default:
        return null;
    }
  }

  /** The person edited view `v`: write its block and tell the host. */
  function edited(v: View, structural = false): void {
    const before = B.readBlock({ kind: v.b.kind, src: v.orig });
    const now = readView(v);
    if (!now) return;
    const src = B.sameData(before, now) ? v.orig : B.writeBlock(now, doc.eol);
    if (src !== v.b.src) {
      v.b.src = src;
      v.dirty = true;
    }
    if (v.body.isContentEditable && !v.body.textContent?.replace(/\uFEFF/g, '') && !v.body.querySelector('.cv-a')) v.body.innerHTML = '';
    paintEmpty();
    commit(structural);
  }

  /** Markdown for new parts of view `v`'s block: its text as drawn when the parts read the same. */
  function srcFor(v: View, d: B.BlockData): string {
    return B.sameData(B.readBlock({ kind: v.b.kind, src: v.orig }), d) ? v.orig : B.writeBlock(d, doc.eol);
  }

  /** Tell the host and remember the step for undo. */
  function commit(structural = false): void {
    const text = B.serializeDoc(doc);
    record(text, structural);
    h.changed(text);
  }

  /** Draw view `v` again from its block (after the caret left it, or a change of kind). */
  function redraw(v: View, keepCaret = false): View[] {
    const i = indexOf(v);
    if (i < 0) return [];
    const sel = keepCaret && v.body.isContentEditable ? selection(v.body) : null;
    const bs = B.replaceBlock(doc, i, v.b.src);
    const nv = bs.map((b) => drawBlock(b));
    const at = views.indexOf(v);
    views.splice(at, 1, ...nv);
    v.el.replaceWith(...nv.map((x) => x.el));
    if (sel && nv[0]?.body.isContentEditable) setCaret(nv[0].body, sel.s, sel.e);
    paintEmpty();
    return nv;
  }

  /** Put new Markdown in place of view `v`'s block and draw it. */
  function replaceWith(v: View, src: string, focusOff: number | null = 0): View[] {
    v.b.src = src;
    const nv = redraw(v);
    commit(true);
    if (focusOff !== null && nv[0]) focusBlock(views.indexOf(nv[0]), focusOff);
    return nv;
  }

  /** Insert Markdown blocks after view `v` (null: at the top); focus the first new one. */
  function insertAfter(v: View | null, md: string, focusOff: number | null = 0): View[] {
    const i = v ? indexOf(v) : -1;
    const bs = md === '' ? [B.newBlock('paragraph', '', doc.eol)] : B.parseBlocks(md, doc.eol);
    if (!bs.length) bs.push(B.newBlock('paragraph', '', doc.eol));
    B.insertBlocks(doc, i, bs);
    const nv = bs.map((b) => drawBlock(b));
    const at = v ? views.indexOf(v) + 1 : 0;
    views.splice(at, 0, ...nv);
    const ref = views[at + nv.length];
    nv.forEach((x) => page.insertBefore(x.el, ref ? ref.el : null));
    paintEmpty();
    commit(true);
    if (focusOff !== null) focusBlock(at, focusOff);
    return nv;
  }

  function removeView(v: View, focus: 'prev' | 'next' | null = 'prev'): void {
    const i = views.indexOf(v);
    B.removeBlock(doc, indexOf(v));
    views.splice(i, 1);
    v.el.remove();
    if (!doc.blocks.length) {
      ensureCaretPlace();
      const nv = drawBlock(doc.blocks[0]);
      views = [nv];
      page.appendChild(nv.el);
    }
    paintEmpty();
    commit(true);
    if (focus === 'prev') focusBlock(Math.max(0, i - 1), -1);
    else if (focus === 'next') focusBlock(Math.min(i, views.length - 1), 0);
  }

  // ── history ────────────────────────────────────────────────────────────────────────────────

  function caretSnap(): Snap['at'] {
    const v = viewOf(document.activeElement);
    if (!v) return hist.stack[hist.i]?.at || { i: 0, off: 0 };
    const sel = v.body.isContentEditable ? selection(v.body) : null;
    return { i: views.indexOf(v), off: sel ? sel.e : 0 };
  }

  function record(text: string, structural: boolean): void {
    if (text === hist.stack[hist.i].text) return;
    const at = caretSnap();
    const now = Date.now();
    if (!structural && hist.i > 0 && now - hist.last < 900 && hist.block === at.i) hist.stack[hist.i] = { text, at };
    else {
      hist.stack.splice(hist.i + 1);
      hist.stack.push({ text, at });
      if (hist.stack.length > 300) hist.stack.shift();
      hist.i = hist.stack.length - 1;
    }
    hist.last = structural ? 0 : now;
    hist.block = at.i;
  }

  function undo(dir: -1 | 1): void {
    const to = hist.i + dir;
    if (to < 0 || to >= hist.stack.length) return;
    // The step being left keeps where the caret was.
    const at = dir < 0 ? hist.stack[hist.i].at : hist.stack[to].at;
    hist.i = to;
    hist.last = 0;
    doc = B.parseDoc(hist.stack[to].text);
    drawAll();
    h.changed(hist.stack[to].text);
    focusBlock(at.i, at.off);
  }

  // ── typing ─────────────────────────────────────────────────────────────────────────────────

  root.addEventListener('input', (e) => {
    const target = e.target as HTMLElement;
    const v = viewOf(target);
    if (!v) return;
    if (target instanceof HTMLTextAreaElement) autosize(target);
    // A block edited as Markdown keeps its own text (see editRaw).
    if (target.closest('.cv-rawnow')) return;
    const ie = e as InputEvent;
    edited(v);
    if (ie.isComposing || !v.body.isContentEditable) return;
    if (v.b.kind === 'paragraph' || v.b.kind === 'item') {
      if (shortcut(v)) return;
    }
    if (ie.inputType === 'insertText' && ie.data && /[*~`\])]$/.test(ie.data)) autoFormat(v);
    suggest(v);
  });

  /** A Markdown shortcut typed at the start of a paragraph turns it into that block. */
  function shortcut(v: View): boolean {
    const sel = selection(v.body);
    if (!sel || sel.s !== sel.e) return false;
    const inl = domInline(v.body);
    const prefix = M.inlineText(M.splitInline(inl, sel.s)[0]);
    const sc = B.shortcutFor(prefix);
    if (!sc) return false;
    if (v.b.kind === 'item' && sc.to !== 'task') return false;
    const rest = M.serializeInline(M.splitInline(inl, sel.s)[1]);
    if (v.b.kind === 'item') {
      const d = B.readBlock(v.b) as B.ItemData;
      replaceWith(v, B.writeBlock({ ...d, task: ' ', tsep: ' ', inl: M.parseInline(rest) }, doc.eol));
      return true;
    }
    if (sc.to === 'rule') {
      const nv = replaceWith(v, '---', null);
      const last = nv[nv.length - 1];
      const next = views[views.indexOf(last) + 1];
      if (next && next.b.kind === 'paragraph' && !next.b.src.trim()) focusBlock(views.indexOf(next), 0);
      else insertAfter(last, '');
      return true;
    }
    const src = B.shortcutSrc(sc, rest, doc.eol);
    replaceWith(v, src, 0);
    return true;
  }

  /** `**bold**`, `*italic*`, `~~strike~~`, `==highlight==`, `` `code` ``, `[[link]]` and `[text](url)` typed in full become formatting. */
  function autoFormat(v: View): void {
    const sel = document.getSelection();
    const node = sel?.focusNode;
    if (!sel || !node || node.nodeType !== Node.TEXT_NODE || !sel.isCollapsed) return;
    if (node.parentElement?.closest('code,[data-rawmd]')) return;
    const text = (node as Text).data.slice(0, sel.focusOffset).replace(/\uFEFF/g, '');
    const pats: [RegExp, number][] = [
      [/\*\*[^*\s](?:[^*]*[^*\s])?\*\*$/, 0],
      [/(?:^|[^\p{L}\p{N}_*])(\*[^*\s](?:[^*]*[^*\s])?\*)$/u, 1],
      [/~~[^~\s](?:[^~]*[^~\s])?~~$/, 0],
      [/`[^`]+`$/, 0],
      [/(?:^|[^\p{L}\p{N}=])(==(?:\{[^{}]*\})?[^\s=](?:=?[^=])*(?<!\s)==)$/u, 1],
      [/\[\[[^[\]|]+(?:\|[^[\]]+)?\]\]$/, 0],
      [/\[[^[\]]+\]\(https?:\/\/[^)\s]+\)$/, 0],
    ];
    let whole = '';
    for (const [re, g] of pats) {
      const m = re.exec(text);
      if (m) {
        whole = m[g];
        break;
      }
    }
    if (!whole) return;
    const parsed = M.parseInline(whole);
    if (parsed.length !== 1 || parsed[0].t === 'text') return;
    // The line again, with the typed Markdown read as Markdown.
    const off = offsetOf(v.body, node, sel.focusOffset);
    const inl = domInline(v.body);
    const [left] = M.splitInline(inl, off - whole.length);
    const [, right] = M.splitInline(inl, off);
    v.body.innerHTML = '';
    v.body.appendChild(inlineDom([...left, ...parsed, ...right]));
    fill(v.body);
    setCaret(v.body, M.inlineLength([...left, ...parsed]));
    // Typing goes on after the formatting, not inside it.
    const s2 = document.getSelection();
    const r = s2?.rangeCount ? s2.getRangeAt(0) : null;
    const at = r ? (r.startContainer.nodeType === Node.TEXT_NODE ? r.startContainer.parentElement : (r.startContainer as Element)) : null;
    const fmt = at?.closest('strong,em,del,mark,code,a');
    if (r && s2 && fmt && v.body.contains(fmt)) {
      const after = document.createTextNode(FILLER);
      fmt.after(after);
      r.setStart(after, 1);
      r.collapse(true);
      s2.removeAllRanges();
      s2.addRange(r);
    }
    edited(v);
  }

  // ── suggestions: [[ notes, @ mentions, / blocks ─────────────────────────────────────────────

  function closePop(): void {
    pop?.box.remove();
    pop = null;
  }

  function suggest(v: View): void {
    const sel = document.getSelection();
    const node = sel?.focusNode;
    if (!sel || !node || node.nodeType !== Node.TEXT_NODE || !sel.isCollapsed || (node.parentElement as HTMLElement | null)?.closest('code')) {
      closePop();
      return;
    }
    const text = (node as Text).data.slice(0, sel.focusOffset);
    const wl = /\[\[([^\]\n|]*)$/.exec(text);
    if (wl) {
      openPop('note', v, node as Text, sel.focusOffset - wl[0].length, noteItems(v, wl[1]));
      return;
    }
    const at = /(^|[\s(\uFEFF])@([\p{L}\p{N}_-]{0,20})$/u.exec(text);
    if (at && 'mnemo'.startsWith(at[2].toLowerCase())) {
      openPop('at', v, node as Text, sel.focusOffset - at[2].length - 1, [
        {
          label: '@mnemo:',
          hint: t('Ask Mnemo here; it answers under the line'),
          icon: I.mnemo,
          run: () => putAtom(v, M.mentionAtom('mnemo'), ' '),
        },
      ]);
      return;
    }
    const sl = /(^|[\s\uFEFF])\/((?:[\p{L}\p{N}]+ ?){0,3})$/u.exec(text);
    if (sl && TEXT_KINDS.includes(v.b.kind)) {
      const items = slashItems(v).filter((x) => matches(x, sl[2]));
      // Words after a "/" that match no block are just text ("and / or").
      if (!items.length && /\s/.test(sl[2])) {
        closePop();
        return;
      }
      openPop('slash', v, node as Text, sel.focusOffset - sl[2].length - 1, items);
      return;
    }
    closePop();
  }

  const matches = (x: PopItem & { keys?: string }, q: string): boolean => {
    const s = q.trim().toLowerCase();
    return !s || x.label.toLowerCase().includes(s) || (x.keys || '').includes(s);
  };

  function noteItems(v: View, q: string): PopItem[] {
    const me = h.path();
    const s = q.trim().toLowerCase();
    // Every note, not every name: same-named notes in different folders both show.
    return sift(
      allNotes().filter((n) => n.path !== me),
      s,
      (n) => n.name + ' ' + n.path,
    )
      .sort(
        (a, b) =>
          (a.name.toLowerCase().startsWith(s) ? 0 : 1) - (b.name.toLowerCase().startsWith(s) ? 0 : 1) ||
          a.name.localeCompare(b.name) ||
          a.path.localeCompare(b.path),
      )
      .slice(0, 8)
      .map((n) => ({
        label: noteTitle(n.path),
        hint: dirOf(n.path) || ROOT_LABEL,
        icon: isBoard(n.path) ? I.board : I.note,
        run: () => putAtom(v, M.wikiAtom(h.linkText(n.path))),
      }));
  }

  function openPop(kind: Pop['kind'], v: View, node: Text, from: number, items: PopItem[]): void {
    if (!items.length) {
      if (kind === 'slash' && pop?.kind === 'slash') {
        pop.items = [];
        drawPop();
        return;
      }
      closePop();
      return;
    }
    if (!pop || pop.kind !== kind || pop.view !== v) {
      closePop();
      const box = el('div', 'cv-pop vx-suggest');
      box.setAttribute('role', 'listbox');
      box.addEventListener('mousedown', (e) => e.preventDefault());
      root.appendChild(box);
      pop = { kind, box, items, i: 0, view: v, node, from };
    }
    pop.items = items;
    pop.node = node;
    pop.from = from;
    pop.i = Math.min(pop.i, items.length - 1);
    drawPop();
    placeAtCaret(pop.box);
  }

  function drawPop(): void {
    if (!pop) return;
    const p = pop;
    p.box.innerHTML = p.items.length
      ? p.items
          .map(
            (x, i) =>
              `<button type="button" role="option" aria-selected="${i === p.i}" class="${i === p.i ? 'on' : ''}" data-i="${i}">${x.icon}<span>${esc(x.label)}</span><small>${esc(x.hint)}</small></button>`,
          )
          .join('')
      : `<p class="cv-pop-none">${t('No matching blocks')}</p>`;
    p.box.querySelectorAll<HTMLElement>('button').forEach((b) => {
      b.onclick = () => pickPop(Number(b.dataset.i));
    });
    p.box.querySelector('.on')?.scrollIntoView({ block: 'nearest' });
  }

  function placeAtCaret(box: HTMLElement): void {
    const sel = document.getSelection();
    const rect = sel?.rangeCount ? sel.getRangeAt(0).getBoundingClientRect() : null;
    const base = root.getBoundingClientRect();
    const r = rect && (rect.width || rect.height) ? rect : (document.activeElement as HTMLElement | null)?.getBoundingClientRect();
    if (!r) return;
    const left = Math.max(0, Math.min(r.left - base.left, base.width - Math.min(320, base.width)));
    box.style.left = left + 'px';
    box.style.top = r.bottom - base.top + 6 + 'px';
  }

  /** Remove the typed trigger (`[[query`, `@que`, `/query`) and run the picked item. */
  function pickPop(i: number): void {
    const p = pop;
    if (!p || !p.items[i]) return;
    const sel = document.getSelection();
    const end = sel && sel.focusNode === p.node ? sel.focusOffset : p.node.data.length;
    p.node.deleteData(p.from, Math.max(0, end - p.from));
    const r = document.createRange();
    r.setStart(p.node, p.from);
    r.collapse(true);
    sel?.removeAllRanges();
    sel?.addRange(r);
    closePop();
    edited(p.view);
    p.items[i].run();
  }

  /** Put a chip at the caret of view `v` (then `after`, typed text). */
  function putAtom(v: View, a: M.Atom, after = ''): void {
    const sel = selection(v.body);
    const at = sel ? sel.s : visibleLength(v.body);
    const inl = domInline(v.body);
    const [l] = M.splitInline(inl, at);
    const [, r] = M.splitInline(inl, sel ? sel.e : at);
    const add: M.Inline[] = after ? [a, { t: 'text', v: after }] : [a];
    v.body.innerHTML = '';
    v.body.appendChild(inlineDom([...l, ...add, ...r]));
    fill(v.body);
    v.body.focus();
    setCaret(v.body, at + M.inlineLength(add));
    edited(v);
  }

  function slashItems(v: View): (PopItem & { keys: string })[] {
    const turn = (to: B.SlashKey): (() => void) => () => applyBlock(v, to);
    return [
      { label: t('Text'), hint: '', icon: IC.text, keys: 'text paragraph p', run: turn('paragraph') },
      { label: t('Heading 1'), hint: '#', icon: IC.h1, keys: 'h1 heading title', run: turn('h1') },
      { label: t('Heading 2'), hint: '##', icon: IC.h2, keys: 'h2 heading', run: turn('h2') },
      { label: t('Heading 3'), hint: '###', icon: IC.h3, keys: 'h3 heading', run: turn('h3') },
      { label: t('Bulleted list'), hint: '-', icon: I.list, keys: 'ul bullet list', run: turn('ul') },
      { label: t('Numbered list'), hint: '1.', icon: IC.ol, keys: 'ol numbered list', run: turn('ol') },
      { label: t('Task'), hint: '[]', icon: I.task, keys: 'todo task check', run: turn('task') },
      { label: t('Quote'), hint: '>', icon: I.quote, keys: 'quote blockquote', run: turn('quote') },
      { label: t('Code block'), hint: '```', icon: I.code, keys: 'code fence pre', run: turn('code') },
      { label: t('Table'), hint: '|', icon: IC.table, keys: 'table grid', run: turn('table') },
      { label: t('Divider'), hint: '---', icon: IC.rule, keys: 'divider rule hr line', run: turn('rule') },
      { label: t('Image'), hint: '', icon: I.image, keys: 'image picture photo', run: () => pickImages(v) },
      { label: t('Link to a note'), hint: '[[', icon: I.wiki, keys: 'link note wikilink', run: () => typeText(v, '[[') },
      { label: t('Board'), hint: '![[', icon: I.board, keys: 'board kanban embed', run: () => addBoard(v) },
      { label: t('Ask Mnemo'), hint: '@', icon: I.mnemo, keys: 'mention mnemo ask', run: () => putAtom(v, M.mentionAtom('mnemo'), ' ') },
    ];
  }

  /** Turn an empty text block into a block type, or add the block after a block with text. */
  function applyBlock(v: View, k: B.SlashKey): void {
    const empty = !M.inlineText(domInline(v.body)).trim() && v.b.kind === 'paragraph';
    const src = B.slashSrc(k, doc.eol);
    if (k === 'rule') {
      const nv = empty ? replaceWith(v, src, null) : insertAfter(v, src, null);
      insertAfter(nv[nv.length - 1], '');
      return;
    }
    if (empty) replaceWith(v, src, 0);
    else if (k === 'paragraph' || k === 'h1' || k === 'h2' || k === 'h3' || k === 'ul' || k === 'ol' || k === 'task' || k === 'quote') turnView(v, k);
    else insertAfter(v, src, 0);
  }

  /** Type text at the caret (keeps the suggestions working: `[[` opens the note list). */
  function typeText(v: View, s: string): void {
    v.body.focus();
    document.execCommand('insertText', false, s);
    suggest(v);
  }

  // ── keys ───────────────────────────────────────────────────────────────────────────────────

  root.addEventListener('keydown', (e) => {
    const target = e.target as HTMLElement;
    const v = viewOf(target);
    const mod = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    if (pop && popKey(e)) return;
    if (chipPop && e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      closeChipPop();
      return;
    }
    if (mod && k === 's') {
      e.preventDefault();
      e.stopPropagation();
      h.save();
      return;
    }
    if (mod && (k === 'z' || k === 'y')) {
      if (target.closest('.cv-pop-in')) return;
      e.preventDefault();
      e.stopPropagation();
      undo(k === 'y' || e.shiftKey ? 1 : -1);
      return;
    }
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      h.close();
      return;
    }
    if (!v) return;
    // Keys inside the editor are the editor's (the note pane's single-letter keys stay out).
    e.stopPropagation();
    if (v.body.isContentEditable && target === v.body) textKey(e, v);
    else if (target instanceof HTMLTextAreaElement && (v.b.kind === 'code' || v.b.kind === 'raw' || v.b.kind === 'frontmatter')) fieldKey(e, v, target);
    else if (target.closest('th,td')) cellKey(e, v, target);
    else if (target === v.body && !v.body.isContentEditable) atomKey(e, v);
    else if (target.tagName === 'FIGCAPTION' && e.key === 'Enter') {
      e.preventDefault();
      next(v);
    }
  });

  root.addEventListener('beforeinput', (e) => {
    const ie = e as InputEvent;
    if (ie.inputType === 'historyUndo' || ie.inputType === 'historyRedo') {
      e.preventDefault();
      undo(ie.inputType === 'historyUndo' ? -1 : 1);
    } else if (ie.inputType === 'formatBold' || ie.inputType === 'formatItalic') {
      // The browser's own formatting (from its menu) goes through the editor's.
      e.preventDefault();
      const v = viewOf(e.target as Node);
      if (v) mark(v, ie.inputType === 'formatBold' ? 'strong' : 'em');
    }
  });

  function popKey(e: KeyboardEvent): boolean {
    const p = pop!;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      e.stopPropagation();
      if (p.items.length) p.i = (p.i + (e.key === 'ArrowDown' ? 1 : -1) + p.items.length) % p.items.length;
      drawPop();
      return true;
    }
    if ((e.key === 'Enter' || e.key === 'Tab') && p.items.length) {
      e.preventDefault();
      e.stopPropagation();
      pickPop(p.i);
      return true;
    }
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      closePop();
      return true;
    }
    return false;
  }

  function textKey(e: KeyboardEvent, v: View): void {
    const mod = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    if (mod && !e.altKey && !e.shiftKey && (k === 'b' || k === 'i' || k === 'e' || k === 'k' || k === '`')) {
      e.preventDefault();
      if (k === 'k') linkPrompt(v);
      else mark(v, k === 'b' ? 'strong' : k === 'i' ? 'em' : 'code');
      return;
    }
    if (mod && e.shiftKey && (k === 'x' || e.code === 'KeyX')) {
      e.preventDefault();
      mark(v, 'del');
      return;
    }
    if (mod && !e.shiftKey && !e.altKey && k === 'u') {
      e.preventDefault();
      underline(v);
      return;
    }
    if (mod && e.shiftKey && !e.altKey && e.code === 'KeyH') {
      e.preventDefault();
      highlightPrompt(v);
      return;
    }
    if (mod && e.altKey && e.code === 'KeyH') {
      e.preventDefault();
      turnView(v, 'h2');
      return;
    }
    if (mod && e.altKey && /^Digit[0-3]$/.test(e.code)) {
      e.preventDefault();
      const n = Number(e.code.slice(5));
      turnView(v, n ? (`h${n}` as B.TurnInto) : 'paragraph');
      return;
    }
    if (mod && e.shiftKey && /^Digit[7-9]$/.test(e.code)) {
      e.preventDefault();
      turnView(v, e.code === 'Digit7' ? 'ol' : e.code === 'Digit8' ? 'ul' : 'task');
      return;
    }
    if (mod && e.key === 'Enter' && v.b.kind === 'item') {
      e.preventDefault();
      toggleBox(v);
      return;
    }
    if (mod || e.altKey) return;
    const sel = selection(v.body);
    if (e.key === 'Enter') {
      if (v.b.kind === 'quote') {
        if (!sel || e.shiftKey) return; // the browser adds a line break
        const lines = domLines(v.body);
        const last = lines[lines.length - 1];
        if (sel.e === visibleLength(v.body) && lines.length > 1 && !M.inlineLength(last)) {
          // An empty last line leaves the quote.
          e.preventDefault();
          v.body.lastChild?.remove();
          while (v.body.lastChild && v.body.lastChild.nodeName === 'BR') v.body.lastChild.remove();
          edited(v);
          insertAfter(v, '');
          return;
        }
        e.preventDefault();
        document.execCommand('insertLineBreak');
        return;
      }
      e.preventDefault();
      if (sel) splitAt(v, sel.s, sel.e);
      return;
    }
    if (e.key === 'Tab') {
      e.preventDefault();
      if (v.b.kind === 'item') indent(v, e.shiftKey ? -1 : 1);
      return;
    }
    if (!sel || sel.s !== sel.e) return;
    if (e.key === 'Backspace' && sel.s === 0) {
      e.preventDefault();
      backspaceAtStart(v);
      return;
    }
    if (e.key === 'Delete' && sel.s === visibleLength(v.body)) {
      const n = views[views.indexOf(v) + 1];
      if (n && TEXT_KINDS.includes(n.b.kind) && v.b.kind !== 'quote') {
        e.preventDefault();
        mergeInto(v, n);
      }
      return;
    }
    const len = visibleLength(v.body);
    if ((e.key === 'ArrowUp' && atEdge(v.body, 'top')) || (e.key === 'ArrowLeft' && sel.s === 0)) {
      const i = views.indexOf(v);
      if (i > 0) {
        e.preventDefault();
        focusBlock(i - 1, -1);
      }
    } else if ((e.key === 'ArrowDown' && atEdge(v.body, 'bottom')) || (e.key === 'ArrowRight' && sel.s === len)) {
      const i = views.indexOf(v);
      if (i < views.length - 1) {
        e.preventDefault();
        focusBlock(i + 1, 0);
      }
    }
  }

  /** Whether the caret is on the first (top) or last (bottom) visual line of `body`. */
  function atEdge(body: HTMLElement, side: 'top' | 'bottom'): boolean {
    const sel = document.getSelection();
    if (!sel || !sel.rangeCount) return true;
    const box = body.getBoundingClientRect();
    const lh = parseFloat(getComputedStyle(body).lineHeight) || 24;
    const r = sel.getRangeAt(0).getClientRects()[0];
    // No box for the caret (an empty line): a one-line block is at both edges, a longer one at neither.
    if (!r) return box.height < lh * 1.6;
    return side === 'top' ? r.top - box.top < lh * 0.8 : box.bottom - r.bottom < lh * 0.8;
  }

  function fieldKey(e: KeyboardEvent, v: View, ta: HTMLTextAreaElement): void {
    const i = views.indexOf(v);
    if (e.key === 'Tab' && v.b.kind === 'code') {
      e.preventDefault();
      ta.setRangeText('  ', ta.selectionStart, ta.selectionEnd, 'end');
      ta.dispatchEvent(new Event('input', { bubbles: true }));
    } else if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
      e.preventDefault();
      next(v);
    } else if (e.key === 'ArrowUp' && ta.selectionStart === ta.selectionEnd && !ta.value.slice(0, ta.selectionStart).includes('\n') && i > 0) {
      e.preventDefault();
      focusBlock(i - 1, -1);
    } else if (e.key === 'ArrowDown' && ta.selectionStart === ta.selectionEnd && !ta.value.slice(ta.selectionEnd).includes('\n')) {
      e.preventDefault();
      next(v);
    } else if (e.key === 'Backspace' && !ta.value && v.b.kind === 'code') {
      e.preventDefault();
      replaceWith(v, '', 0);
    }
  }

  function cellKey(e: KeyboardEvent, v: View, cell: HTMLElement): void {
    const td = cell.closest<HTMLElement>('th,td')!;
    const cells = Array.from(v.body.querySelectorAll<HTMLElement>('th,td'));
    const at = cells.indexOf(td);
    const width = v.body.querySelector('tr')?.children.length || 1;
    if (e.key === 'Tab') {
      e.preventDefault();
      const to = at + (e.shiftKey ? -1 : 1);
      if (to >= cells.length) addTableRow(v);
      else if (to >= 0) focusCell(cells[to]);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (at + width >= cells.length) addTableRow(v, at % width);
      else focusCell(cells[at + width]);
    } else if ((e.ctrlKey || e.metaKey) && ['b', 'i', 'e', '`'].includes(e.key.toLowerCase())) {
      e.preventDefault();
      const k = e.key.toLowerCase();
      markIn(td, () => edited(v), k === 'b' ? 'strong' : k === 'i' ? 'em' : 'code');
    }
  }

  function focusCell(c: HTMLElement, end = true): void {
    c.focus();
    setCaret(c, end ? visibleLength(c) : 0);
  }

  function atomKey(e: KeyboardEvent, v: View): void {
    const i = views.indexOf(v);
    if (e.key === 'Backspace' || e.key === 'Delete') {
      e.preventDefault();
      removeView(v, e.key === 'Backspace' ? 'prev' : 'next');
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (v.b.kind === 'embed' && (e.ctrlKey || e.metaKey)) openEmbed(v);
      else next(v);
    } else if (e.key === 'ArrowUp' || e.key === 'ArrowLeft') {
      if (i > 0) {
        e.preventDefault();
        focusBlock(i - 1, -1);
      }
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowRight') {
      e.preventDefault();
      next(v);
    }
  }

  /** Go to the block after `v`, adding an empty paragraph at the end. */
  function next(v: View): void {
    const i = views.indexOf(v);
    if (i < views.length - 1) focusBlock(i + 1, 0);
    else insertAfter(v, '');
  }

  // ── splitting, merging, indenting, turning into ────────────────────────────────────────────

  function splitAt(v: View, s: number, e: number): void {
    const inl = domInline(v.body);
    const [l] = M.splitInline(inl, s);
    const [, r] = M.splitInline(inl, e);
    const d = B.readBlock(v.b);
    if (d.kind === 'item' && !M.inlineLength(inl)) {
      // An empty item ends the list (or comes out one level first).
      if (d.indent) indent(v, -1);
      else replaceWith(v, '', 0);
      return;
    }
    let here: B.BlockData;
    let after: string;
    if (d.kind === 'item') {
      here = { ...d, inl: l };
      after = B.writeBlock(B.nextItem(d, r), doc.eol);
    } else if (d.kind === 'heading') {
      if (s === 0 && M.inlineLength(inl)) {
        // Enter at the start of a heading: an empty line above it.
        const i = views.indexOf(v);
        insertAfter(i > 0 ? views[i - 1] : null, '', null);
        focusBlock(views.indexOf(v), 0);
        return;
      }
      here = { ...d, inl: l };
      after = B.writeBlock({ kind: 'paragraph', lead: '', inl: r, trail: '' }, doc.eol);
    } else {
      here = { kind: 'paragraph', lead: d.kind === 'paragraph' ? d.lead : '', inl: l, trail: '' };
      after = B.writeBlock({ kind: 'paragraph', lead: '', inl: r, trail: '' }, doc.eol);
    }
    v.b.src = srcFor(v, here);
    const nv = redraw(v);
    const last = nv[nv.length - 1] || v;
    const ins = insertAfter(last, after, null);
    const target = ins[0];
    if (target) {
      const ed = editableOf(target);
      ed.focus({ preventScroll: true });
      if (ed.isContentEditable) setCaret(ed, 0);
      ed.scrollIntoView({ block: 'nearest' });
    }
  }

  function backspaceAtStart(v: View): void {
    const d = B.readBlock(v.b);
    const i = views.indexOf(v);
    if (d.kind === 'item') {
      if (d.indent) indent(v, -1);
      else turnView(v, 'paragraph');
      return;
    }
    if (d.kind === 'heading' || d.kind === 'quote') {
      turnView(v, 'paragraph');
      return;
    }
    const prev = views[i - 1];
    if (!prev) return;
    if (TEXT_KINDS.includes(prev.b.kind)) {
      mergeInto(prev, v);
      return;
    }
    if (!M.inlineLength(domInline(v.body))) removeView(v, 'prev');
    else focusBlock(i - 1, -1);
  }

  /** Join `v` (a text block) onto the end of `into` (a text block before it). */
  function mergeInto(into: View, v: View): void {
    const a = domInline(into.body);
    const b = domInline(v.body);
    const join = into.b.kind === 'quote' ? visibleLength(into.body) : M.inlineLength(a);
    const d = B.readBlock(into.b);
    if (d.kind === 'quote') {
      const lines = domLines(into.body);
      lines[lines.length - 1] = [...lines[lines.length - 1], ...b];
      into.b.src = srcFor(into, { ...d, lines: lines.map((inl, k) => ({ raw: d.lines[k]?.raw ?? null, inl })) });
    } else if (d.kind === 'paragraph' || d.kind === 'heading' || d.kind === 'item') {
      into.b.src = srcFor(into, { ...d, inl: [...a, ...b] });
    } else return;
    B.removeBlock(doc, indexOf(v));
    views.splice(views.indexOf(v), 1);
    v.el.remove();
    const nv = redraw(into);
    commit(true);
    if (nv[0]) {
      nv[0].body.focus({ preventScroll: true });
      if (nv[0].body.isContentEditable) setCaret(nv[0].body, join);
    }
  }

  function indent(v: View, dir: 1 | -1): void {
    const d = B.readBlock(v.b);
    if (d.kind !== 'item') return;
    const sel = selection(v.body);
    const nd = B.indentItem({ ...d, inl: domInline(v.body) }, B.indentUnit(doc), dir);
    if (nd.indent === d.indent && dir < 0) {
      turnView(v, 'paragraph');
      return;
    }
    replaceWith(v, B.writeBlock(nd, doc.eol), sel ? sel.s : 0);
  }

  /** Turn a text block into another type, keeping its text (a second click turns it back to text). */
  function turnView(v: View, to: B.TurnInto): void {
    const d = B.readBlock(v.b);
    const sel = v.body.isContentEditable ? selection(v.body) : null;
    const lines = d.kind === 'quote' ? domLines(v.body) : TEXT_KINDS.includes(v.b.kind) ? [domInline(v.body)] : null;
    if (!lines) return;
    const same =
      (to === 'paragraph' && d.kind === 'paragraph') ||
      (d.kind === 'heading' && to === `h${d.level}`) ||
      (d.kind === 'quote' && to === 'quote') ||
      (d.kind === 'item' && ((to === 'task' && d.task !== null) || (to === 'ol' && d.task === null && /^\d/.test(d.marker)) || (to === 'ul' && d.task === null && !/^\d/.test(d.marker))));
    const indentStr = d.kind === 'item' ? d.indent : '';
    const src = B.turnInto(lines, same ? 'paragraph' : to, doc.eol, indentStr);
    replaceWith(v, src, sel ? sel.s : 0);
  }

  function toggleBox(v: View): void {
    if (v.b.kind !== 'item') return;
    const sel = selection(v.body);
    replaceWith(v, B.toggleTask(v.b.src), sel ? sel.s : 0);
  }

  // ── inline formatting ──────────────────────────────────────────────────────────────────────

  function mark(v: View, m: M.Mark): void {
    if (!v.body.isContentEditable) return;
    markIn(v.body, () => edited(v), m);
  }

  /** Toggle a mark on the selection of an editable element (`changed` runs after). */
  function markIn(body: HTMLElement, changed: () => void, m: M.Mark): void {
    const sel = selection(body);
    if (!sel) return;
    let { s, e } = sel;
    const inl = domInline(body);
    if (s === e) {
      // No selection: the word at the caret.
      const txt = M.inlineText(inl);
      const word = /[\p{L}\p{N}_'-]+/gu;
      let w: RegExpExecArray | null;
      while ((w = word.exec(txt))) {
        if (w.index <= s && s <= w.index + w[0].length) {
          s = w.index;
          e = w.index + w[0].length;
          break;
        }
      }
      if (s === e) return;
    }
    const next = M.toggleMark(inl, s, e, m);
    body.innerHTML = '';
    body.appendChild(inlineDom(next));
    fill(body);
    setCaret(body, s, e);
    changed();
  }

  /** Ctrl+K: link the selection (or edit the link at the caret). */
  function linkPrompt(v: View): void {
    const sel = selection(v.body);
    if (!sel) return;
    const inl = domInline(v.body);
    const cur = M.linkAt(inl, sel.s);
    const range = cur && sel.s === sel.e ? { s: cur.s, e: cur.e } : sel;
    const id = v.b.id;
    openField(t('Paste or type a link'), cur?.href || '', (url) => {
      const vv = views.find((x) => x.b.id === id);
      if (!vv) return;
      const u = url.trim();
      let base = domInline(vv.body);
      let { s, e } = range;
      if (u && !/^https?:\/\//i.test(u)) {
        toast(t('Only web links (https://…) can be linked'), 'err');
        return;
      }
      if (s === e && u) {
        // Nothing selected: the address becomes the link text.
        const [l, r] = M.splitInline(base, s);
        base = [...l, { t: 'text', v: u }, ...r];
        e = s + u.length;
      }
      const next = M.setLink(base, s, e, u || null);
      vv.body.innerHTML = '';
      vv.body.appendChild(inlineDom(next));
      fill(vv.body);
      vv.body.focus();
      setCaret(vv.body, e);
      edited(vv, true);
    }, cur ? t('Remove link') : null);
  }

  /** Draw a highlight's spec over [s, e) of a block (null takes it away). */
  function highlight(v: View, s: number, e: number, spec: string | null): void {
    const next = M.setHighlight(domInline(v.body), s, e, spec);
    v.body.innerHTML = '';
    v.body.appendChild(inlineDom(next));
    fill(v.body);
    v.body.focus();
    setCaret(v.body, e);
    edited(v, true);
  }

  /** Ctrl+U: a line under the selection, or away when it has one. */
  function underline(v: View): void {
    const sel = selection(v.body);
    if (!sel || !v.body.isContentEditable) return;
    const cur = M.highlightAt(domInline(v.body), sel.s);
    const on = !!cur && hlSpec(cur.spec).underline;
    const { s, e } = sel.s === sel.e && cur ? cur : sel;
    if (s !== e) highlight(v, s, e, on ? null : 'underline');
  }

  /** Ctrl+Shift+H: a colour for the selection (or the highlight at the caret), and what it means. */
  function highlightPrompt(v: View): void {
    const sel = selection(v.body);
    if (!sel) return;
    const cur = M.highlightAt(domInline(v.body), sel.s);
    const range = cur && sel.s === sel.e ? cur : sel;
    if (range.s === range.e) {
      toast(t('Select the text to highlight first'), 'warn');
      return;
    }
    const id = v.b.id;
    const now = hlSpec(cur?.spec ?? '');
    let color = Object.keys(HL_COLORS).find((k) => HL_COLORS[k] === now.color) ?? now.color;
    const names: [string, string][] = [
      ['yellow', t('Yellow')],
      ['green', t('Green')],
      ['blue', t('Blue')],
      ['purple', t('Purple')],
      ['pink', t('Pink')],
      ['red', t('Red')],
      ['orange', t('Orange')],
      ['gray', t('Grey')],
    ];
    closeChipPop();
    const box = el('div', 'cv-pop cv-hl');
    let line = now.underline;
    let picked = !!cur;
    if (line && now.color === 'currentcolor') color = '';
    box.innerHTML = `<div class="cv-hl-k" role="radiogroup" aria-label="${attr(t('Appearance'))}">${[
      ['', t('Highlight')],
      ['1', t('Underline')],
    ]
      .map(([k, label]) => `<button type="button" role="radio" data-k="${k}" aria-checked="${!!k === line}">${esc(label)}</button>`)
      .join('')}</div><div class="cv-hl-c" role="radiogroup" aria-label="${attr(t('Highlight'))}">${names
      .map(([k, label]) => `<button type="button" role="radio" data-c="${k}" aria-checked="${k === color}" aria-label="${attr(label)}" title="${attr(label)}" style="--hl:${HL_COLORS[k]}"></button>`)
      .join('')}</div>
      <input class="cv-pop-in" type="text" maxlength="300" value="${attr(now.note)}" aria-label="${attr(t('What it means (optional)'))}" placeholder="${attr(t('What it means (optional)'))}">
      <div class="cv-hl-f">${cur ? `<button type="button" class="btn sm ghost" data-rm>${t('Remove')}</button>` : ''}<button type="button" class="btn sm primary" data-ok>${t('Apply')}</button></div>`;
    root.appendChild(box);
    placeAtCaret(box);
    chipPop = box;
    const input = box.querySelector('input')!;
    const finish = (spec: string | null): void => {
      closeChipPop();
      const vv = views.find((x) => x.b.id === id);
      if (vv) highlight(vv, range.s, range.e, spec);
    };
    const apply = (): void => {
      const note = input.value.replace(/[{}]/g, '').trim();
      // An underline has the text's colour until one is picked.
      const look = line ? ['underline', picked ? color : ''].filter(Boolean).join(' ') : color || 'yellow';
      finish(note ? `${look}: ${note}` : look === 'yellow' ? '' : look);
    };
    box.querySelectorAll<HTMLElement>('[data-c]').forEach((b) => {
      b.onclick = () => {
        color = b.dataset.c!;
        picked = true;
        box.querySelectorAll('[data-c]').forEach((x) => x.setAttribute('aria-checked', String(x === b)));
      };
    });
    box.querySelectorAll<HTMLElement>('[data-k]').forEach((b) => {
      b.onclick = () => {
        line = !!b.dataset.k;
        box.querySelectorAll('[data-k]').forEach((x) => x.setAttribute('aria-checked', String(x === b)));
        box.querySelectorAll<HTMLElement>('[data-c]').forEach((x) => x.setAttribute('aria-checked', String((!line || picked) && x.dataset.c === (color || 'yellow'))));
      };
    });
    box.onkeydown = (e) => {
      e.stopPropagation();
      if (e.key === 'Escape') {
        e.preventDefault();
        closeChipPop();
        v.body.focus();
      } else if (e.key === 'Enter' && e.target === input) {
        e.preventDefault();
        apply();
      }
    };
    box.querySelector<HTMLElement>('[data-ok]')!.onclick = apply;
    box.querySelector<HTMLElement>('[data-rm]')?.addEventListener('click', () => finish(null));
    requestAnimationFrame(() => box.querySelector<HTMLElement>('[aria-checked=true],[data-c]')?.focus());
  }

  /** A small field under the caret (a link address); `done` gets the value, '' for "remove". */
  function openField(label: string, value: string, done: (v: string) => void, removeLabel: string | null): void {
    closeChipPop();
    const box = el('div', 'cv-pop cv-field');
    box.innerHTML = `<input class="cv-pop-in" type="url" spellcheck="false" aria-label="${attr(label)}" placeholder="${attr(label)}" value="${attr(value)}"><button type="button" class="btn sm primary" data-ok>${t('Apply')}</button>${
      removeLabel ? `<button type="button" class="btn sm ghost" data-rm>${esc(removeLabel)}</button>` : ''
    }`;
    root.appendChild(box);
    placeAtCaret(box);
    chipPop = box;
    const input = box.querySelector('input')!;
    const finish = (v: string | null): void => {
      closeChipPop();
      if (v !== null) done(v);
    };
    input.onkeydown = (e) => {
      e.stopPropagation();
      if (e.key === 'Enter') {
        e.preventDefault();
        finish(input.value);
      } else if (e.key === 'Escape') {
        e.preventDefault();
        finish(null);
      }
    };
    box.querySelector<HTMLElement>('[data-ok]')!.onclick = () => finish(input.value);
    box.querySelector<HTMLElement>('[data-rm]')?.addEventListener('click', () => finish(''));
    requestAnimationFrame(() => {
      input.focus();
      input.select();
    });
  }

  function closeChipPop(): void {
    chipPop?.remove();
    chipPop = null;
  }

  // ── chips and cards ────────────────────────────────────────────────────────────────────────

  root.addEventListener('click', (e) => {
    const target = e.target as HTMLElement;
    const v = viewOf(target);
    if (target.closest('.cv-pop')) return;
    if (chipPop && !target.closest('.cv-pop')) closeChipPop();
    if (target === tail || target === root) {
      const last = views[views.length - 1];
      if (last && last.b.kind === 'paragraph' && !last.b.src.trim()) focusBlock(views.length - 1, 0);
      else insertAfter(last || null, '');
      return;
    }
    if (!v) return;
    if (target instanceof HTMLInputElement && target.type === 'checkbox' && v.b.kind === 'item') {
      e.preventDefault();
      toggleBox(v);
      return;
    }
    const add = target.closest('[data-add]');
    if (add) {
      addMenu(v, add as HTMLElement);
      return;
    }
    const a = target.closest<HTMLElement>('.cv-a');
    if (a && v.body.contains(a)) {
      e.preventDefault();
      if (e.ctrlKey || e.metaKey) openAtom(a);
      else chipMenu(v, a);
      return;
    }
    const link = target.closest<HTMLAnchorElement>('a[data-href]');
    if (link) {
      e.preventDefault();
      // Selecting text over a link is not a click on it.
      if (document.getSelection()?.isCollapsed !== false) window.open(link.dataset.href, '_blank', 'noopener,noreferrer');
      return;
    }
    if (v.b.kind === 'embed' && (e.ctrlKey || e.metaKey || target.closest('[data-open]'))) {
      openEmbed(v);
      return;
    }
    if (target.closest('[data-addrow]')) addTableRow(v);
    else if (target.closest('[data-addcol]')) {
      const d = readView(v);
      if (d && d.kind === 'table') replaceWith(v, B.writeBlock(B.tableAdd(d, 'col'), doc.eol), null);
    }
  });

  function openAtom(a: HTMLElement): void {
    const n = M.parseInline(a.dataset.md || '')[0];
    if (!n || !('raw' in n)) return;
    if (n.t === 'wiki' || n.t === 'embed') {
      const { note } = M.wikiParts(n.target);
      const p = resolve(note);
      if (p) h.openNote(p);
      else if (n.t === 'wiki') h.offerCreate(note, a);
    } else if (n.t === 'tag') h.openTag(n.name);
  }

  function openEmbed(v: View): void {
    const d = B.readBlock(v.b);
    if (d.kind !== 'embed' || d.node.t !== 'embed') return;
    const p = resolve(M.wikiParts(d.node.target).note);
    if (p) h.openNote(p);
    else h.offerCreate(M.wikiParts(d.node.target).note, v.body);
  }

  /** A chip was tapped: Open, Edit (as Markdown, in place) or Remove. */
  function chipMenu(v: View, a: HTMLElement): void {
    const n = M.parseInline(a.dataset.md || '')[0];
    const canOpen = !!n && (n.t === 'wiki' || n.t === 'tag' || (n.t === 'embed' && !IMAGE_EXT.test(n.target)));
    const nth = Array.from(v.body.querySelectorAll('.cv-a')).indexOf(a);
    // The block may be drawn again while the menu is open: find the chip again by its place.
    const again = (fn: (lv: View, chip: HTMLElement) => void): (() => void) =>
      withLive(v, (lv) => {
        const c = lv.body.querySelectorAll<HTMLElement>('.cv-a')[nth];
        if (c) fn(lv, c);
      });
    openMenu(
      [
        ...(canOpen ? [{ label: t('Open'), icon: IC.open, hint: /Mac|iP/.test(navigator.platform) ? '⌘ click' : 'Ctrl click', run: () => openAtom(a) }] : []),
        { label: t('Edit'), icon: I.edit, run: again((lv, c) => editAtom(lv, c)) },
        { label: t('Remove'), icon: I.trash, danger: true, run: again((lv, c) => removeAtom(lv, c)) },
      ],
      a,
    );
  }

  /** Show a chip's Markdown in its place to edit (it becomes a chip again when the caret leaves). */
  function editAtom(v: View, a: HTMLElement): void {
    const raw = a.dataset.md || '';
    const span = el('span', 'cv-raw-in');
    span.dataset.rawmd = '1';
    span.textContent = raw;
    a.replaceWith(span);
    v.body.focus();
    const sel = document.getSelection();
    const r = document.createRange();
    const inner = /^(!?\[\[|\[|#|@)(.*?)(\]\]|\]\(.*\)|:)?$/.exec(raw);
    const startAt = inner ? inner[1].length : 0;
    const endAt = inner ? raw.length - (inner[3] || '').length : raw.length;
    r.setStart(span.firstChild!, startAt);
    r.setEnd(span.firstChild!, Math.max(startAt, endAt));
    sel?.removeAllRanges();
    sel?.addRange(r);
    v.dirty = true;
  }

  function removeAtom(v: View, a: HTMLElement): void {
    a.remove();
    edited(v, true);
    v.body.focus();
  }

  function addMenu(v: View, at: HTMLElement): void {
    const items = slashItems(v);
    openMenu(
      items.map((x) => ({
        label: x.label,
        icon: x.icon,
        hint: x.hint,
        run: withLive(v, (lv) => {
          // Added after this block (an empty paragraph takes the type itself).
          const empty = lv.b.kind === 'paragraph' && !lv.b.src.trim();
          const into = empty ? lv : insertAfter(lv, '', null)[0];
          if (!into) return;
          focusBlock(views.indexOf(into), 0);
          slashItems(into).find((y) => y.label === x.label)?.run();
        }),
      })),
      at,
    );
  }

  // ── atomic blocks ──────────────────────────────────────────────────────────────────────────

  function imageEl(d: B.MediaData): HTMLElement {
    const n = d.node;
    const fig = el('figure', 'md-img cv-fig');
    fig.tabIndex = 0;
    const src = n.t === 'img' ? n.src : n.t === 'embed' ? n.target : '';
    const url = imageUrl(src, n.t === 'embed');
    const alt = n.t === 'img' ? n.alt : n.t === 'embed' && n.opt && !/^\d{1,4}(x\d{1,4})?$/.test(n.opt) ? n.opt : '';
    const sized = n.t === 'embed' && !!n.opt && /^\d{1,4}(x\d{1,4})?$/.test(n.opt);
    fig.innerHTML = `${
      url
        ? `<img alt="${attr(alt)}" src="${attr(url)}" loading="lazy" decoding="async" referrerpolicy="no-referrer"${sized ? ` width="${attr(n.t === 'embed' ? n.opt!.split('x')[0] : '')}"` : ''}>`
        : `<span class="md-img-missing">${esc(t('Image not found: {name}', { name: src }))}</span>`
    }${sized ? '' : `<figcaption class="cv-cap" contenteditable="true" data-ph="${attr(t('Add a caption'))}">${esc(alt)}</figcaption>`}`;
    fig.dataset.src = src;
    fig.querySelector('img')?.addEventListener('error', () => {
      fig.classList.add('cv-broken');
      const miss = el('span', 'md-img-missing');
      miss.textContent = t('Image not found: {name}', { name: src });
      fig.prepend(miss);
    });
    return fig;
  }

  function embedEl(d: B.MediaData): HTMLElement {
    const n = d.node;
    const target = n.t === 'embed' ? M.wikiParts(n.target).note : '';
    const p = resolve(target);
    const board = !!p && isBoard(p);
    const card = el('div', 'cv-embed' + (board ? ' kb' : '') + (p ? '' : ' broken'));
    card.tabIndex = 0;
    card.setAttribute('role', 'group');
    card.innerHTML = `<span class="cv-embed-ic">${board ? I.board : I.note}</span><span class="cv-embed-t"><b>${esc(p ? noteTitle(p) : target)}</b><small>${esc(
      p ? `${board ? t('Board') : t('Note')} · ${dirOf(p) || ROOT_LABEL}` : t('Not created yet'),
    )}</small></span><button type="button" class="btn sm ghost" data-open>${IC.open}<span>${t('Open')}</span></button>`;
    return card;
  }

  function withAlt(node: M.Atom, alt: string): M.Atom {
    if (node.t === 'img') {
      const old = node.alt;
      const raw = node.raw.startsWith('![' + old + ']') ? '![' + alt + node.raw.slice(2 + old.length) : node.raw;
      return { ...node, alt, raw };
    }
    if (node.t === 'embed') {
      if (node.opt && /^\d{1,4}(x\d{1,4})?$/.test(node.opt)) return node;
      const raw = `![[${node.target}${alt ? '|' + alt : ''}]]`;
      return { ...node, opt: alt || null, raw };
    }
    return node;
  }

  function tableEl(d: B.TableData): HTMLElement {
    const wrap = el('div', 'table-wrap cv-table');
    const table = document.createElement('table');
    d.rows.forEach((row, r) => {
      const tr = document.createElement('tr');
      row.forEach((cell) => {
        const c = document.createElement(r === 0 ? 'th' : 'td');
        c.contentEditable = 'true';
        c.appendChild(inlineDom(M.parseInline(cell)));
        fill(c);
        tr.appendChild(c);
      });
      (r === 0 ? table.createTHead() : table.tBodies[0] || table.createTBody()).appendChild(tr);
    });
    wrap.appendChild(table);
    const bar = el('div', 'cv-tbar');
    bar.contentEditable = 'false';
    bar.innerHTML = `<button type="button" class="cv-tb" data-addrow>${IC.plus}<span>${t('Add a row')}</span></button><button type="button" class="cv-tb" data-addcol>${IC.plus}<span>${t('Add a column')}</span></button>`;
    wrap.appendChild(bar);
    return wrap;
  }

  function addTableRow(v: View, col = 0): void {
    const d = readView(v);
    if (!d || d.kind !== 'table') return;
    const nv = replaceWith(v, B.writeBlock(B.tableAdd(d, 'row'), doc.eol), null);
    const cells = nv[0]?.body.querySelectorAll<HTMLElement>('tr:last-child td');
    if (cells?.[col]) focusCell(cells[col]);
  }

  function rawEl(src: string, fm: boolean): HTMLElement {
    const box = el('div', 'cv-rawbox' + (fm ? ' cv-fm' : ''));
    box.innerHTML = `<div class="cv-raw-l">${fm ? t('Properties') : t('Markdown')}</div><textarea class="cv-raw" spellcheck="false" aria-label="${attr(t('Markdown'))}"></textarea>`;
    const ta = box.querySelector('textarea')!;
    ta.value = fm ? src.split(/\r?\n/).slice(1, -1).join('\n') : src.split(/\r?\n/).join('\n');
    requestAnimationFrame(() => autosize(ta));
    return box;
  }

  function propsEl(d: B.FmData): HTMLElement {
    const box = el('div', 'cv-props');
    box.innerHTML = `<div class="cv-props-h">${IC.tag.replace('vx-i', 'vx-i cv-pi')}<span>${t('Properties')}</span></div><div class="cv-prows"></div><button type="button" class="cv-tb" data-addprop>${IC.plus}<span>${t('Add a property')}</span></button>`;
    const rows = box.querySelector<HTMLElement>('.cv-prows')!;
    d.rows!.forEach((r) => rows.appendChild(propRow(r)));
    box.querySelector<HTMLElement>('[data-addprop]')!.onclick = () => {
      const row = propRow({ key: '', value: '', raw: null });
      rows.appendChild(row);
      row.querySelector<HTMLInputElement>('.cv-pk')!.focus();
    };
    return box;
  }

  function propRow(r: B.FmRow): HTMLElement {
    const row = el('div', 'cv-prow');
    if (r.raw !== null) row.dataset.raw = r.raw;
    const tags = /^tags?$/i.test(r.key);
    row.innerHTML = `<input class="cv-pk" spellcheck="false" aria-label="${attr(t('Property'))}" placeholder="${attr(t('Property'))}" value="${attr(r.key)}">${
      tags ? '<div class="cv-ptags"></div>' : `<input class="cv-pv" aria-label="${attr(t('Value'))}" placeholder="${attr(t('Value'))}" value="${attr(r.value)}">`
    }<button type="button" class="vx-icon-btn cv-px" aria-label="${attr(t('Remove'))}" title="${attr(t('Remove'))}">${I.close}</button>`;
    row.querySelector<HTMLElement>('.cv-px')!.onclick = () => {
      const v = viewOf(row);
      row.remove();
      if (v) edited(v, true);
    };
    if (tags) drawTags(row, r.value);
    return row;
  }

  /** Tags as chips with a field to add one; the row keeps the value in its list style. */
  function drawTags(row: HTMLElement, value: string): void {
    row.dataset.tags = '1';
    row.dataset.value = value;
    const box = row.querySelector<HTMLElement>('.cv-ptags')!;
    const bracketed = /^\[.*\]$/.test(value.trim()) || !value.trim();
    const list = (bracketed ? value.trim().slice(1, -1) : value)
      .split(',')
      .map((x) => x.trim().replace(/^["']|["']$/g, '').replace(/^#/, ''))
      .filter(Boolean);
    const write = (items: string[]): void => {
      const v = bracketed ? `[${items.join(', ')}]` : items.join(', ');
      drawTags(row, v);
      const view = viewOf(row);
      if (view) edited(view, true);
    };
    box.innerHTML = `${list
      .map((x, i) => `<span class="cv-ptag">#${esc(x)}<button type="button" data-i="${i}" aria-label="${attr(t('Remove {name}', { name: '#' + x }))}">${I.close}</button></span>`)
      .join('')}<input class="cv-ptag-in" spellcheck="false" aria-label="${attr(t('Add a tag'))}" placeholder="${attr(t('Add a tag'))}">`;
    box.querySelectorAll<HTMLElement>('button[data-i]').forEach((b) => {
      b.onclick = () => write(list.filter((_, i) => i !== Number(b.dataset.i)));
    });
    const input = box.querySelector<HTMLInputElement>('input')!;
    input.onkeydown = (e) => {
      if ((e.key === 'Enter' || e.key === ',') && input.value.trim()) {
        e.preventDefault();
        e.stopPropagation();
        const add = input.value.trim().replace(/^#/, '').replace(/[,\s]+/g, '-');
        write([...list, add]);
        row.querySelector<HTMLInputElement>('.cv-ptag-in')?.focus();
      } else if (e.key === 'Backspace' && !input.value && list.length) {
        e.preventDefault();
        e.stopPropagation();
        write(list.slice(0, -1));
        row.querySelector<HTMLInputElement>('.cv-ptag-in')?.focus();
      }
    };
  }

  // ── images, boards, paste and drop ─────────────────────────────────────────────────────────

  function pickImages(v: View | null): void {
    const pick = document.createElement('input');
    pick.type = 'file';
    pick.accept = IMAGE_ACCEPT;
    pick.multiple = true;
    pick.onchange = () => void addImages(v, Array.from(pick.files || []));
    pick.click();
  }

  async function addImages(v: View | null, files: File[]): Promise<void> {
    const lines = await h.uploadImages(files);
    if (!lines.length || destroyed) return;
    const at = (v && live(v)) || views[views.length - 1] || null;
    if (at && at.b.kind === 'paragraph' && !at.b.src.trim()) replaceWith(at, lines.join(doc.eol), null);
    else insertAfter(at, lines.join(doc.eol), null);
  }

  function addBoard(v: View): void {
    const id = v.b.id;
    h.addBoard(v.el, (line) => {
      const at = views.find((x) => x.b.id === id) || views[views.length - 1] || null;
      if (at && at.b.kind === 'paragraph' && !at.b.src.trim()) replaceWith(at, line, null);
      else insertAfter(at, line, null);
    });
  }

  root.addEventListener('paste', (e) => {
    const target = e.target as HTMLElement;
    const v = viewOf(target);
    if (!v) return;
    const dt = e.clipboardData;
    const files = Array.from(dt?.files || []).filter((f) => f.type.startsWith('image/'));
    if (files.length) {
      e.preventDefault();
      void addImages(v, files);
      return;
    }
    // Fields (code, Markdown, properties) take plain text as it is.
    if (!(target.isContentEditable || target.closest('[contenteditable=true]'))) return;
    e.preventDefault();
    const html = dt?.getData('text/html') || '';
    const plain = dt?.getData('text/plain') || '';
    // Text copied from a code editor comes as styled lines: its plain text is the better copy.
    const codeLike = /white-space:\s*pre/i.test(html) && !/<(p|h[1-6]|li|table|blockquote)\b/i.test(html);
    const md = (html && !codeLike ? htmlToMarkdown(html) : '') || plain;
    if (!md) return;
    const cell = target.closest<HTMLElement>('th,td,figcaption');
    if (cell) {
      document.execCommand('insertText', false, md.replace(/\s*\n\s*/g, ' '));
      return;
    }
    pasteMarkdown(v, md);
  });

  /** Paste Markdown at the caret: one line goes into the text, more lines become blocks. */
  function pasteMarkdown(v: View, md: string): void {
    const sel = selection(v.body);
    const inl = domInline(v.body);
    const s = sel ? sel.s : M.inlineLength(inl);
    const e = sel ? sel.e : s;
    const [l] = M.splitInline(inl, s);
    const [, r] = M.splitInline(inl, e);
    const text = md.replace(/\r\n?/g, '\n').replace(/\n+$/, '');
    if (!text.includes('\n') && v.b.kind !== 'quote' && !B.shortcutFor(text.slice(0, 2)) && !/^(#{1,6} |> |```|- |\d+\. )/.test(text)) {
      const add = M.parseInline(text);
      v.body.innerHTML = '';
      v.body.appendChild(inlineDom([...l, ...add, ...r]));
      fill(v.body);
      setCaret(v.body, s + M.inlineLength(add));
      edited(v, true);
      return;
    }
    if (v.b.kind === 'quote') {
      document.execCommand('insertText', false, text);
      return;
    }
    // Split the block at the caret and put the pasted blocks between the halves.
    const d = B.readBlock(v.b);
    const here = d.kind === 'paragraph' || d.kind === 'heading' || d.kind === 'item' ? B.writeBlock({ ...d, inl: l }, doc.eol) : v.b.src;
    const rest = M.inlineLength(r) ? B.writeBlock({ kind: 'paragraph', lead: '', inl: r, trail: '' }, doc.eol) : null;
    const empty = !M.inlineLength(l);
    let anchor: View | null;
    if (empty) {
      const i = views.indexOf(v);
      anchor = i > 0 ? views[i - 1] : null;
      B.removeBlock(doc, indexOf(v));
      views.splice(i, 1);
      v.el.remove();
    } else {
      v.b.src = here;
      const nv = redraw(v);
      anchor = nv[nv.length - 1] || v;
    }
    const added = insertAfter(anchor, text, null);
    const last = added[added.length - 1];
    if (rest && last) insertAfter(last, rest, null);
    if (last) focusBlock(views.indexOf(last), -1);
  }

  root.addEventListener('dragover', (e) => {
    if (Array.from(e.dataTransfer?.items || []).some((i) => i.kind === 'file')) e.preventDefault();
  });
  root.addEventListener('drop', (e) => {
    const files = Array.from(e.dataTransfer?.files || []).filter((f) => f.type.startsWith('image/'));
    if (!files.length) return;
    e.preventDefault();
    const v = viewOf(document.elementFromPoint(e.clientX, e.clientY)) || views[views.length - 1] || null;
    void addImages(v, files);
  });

  // Block handles and table buttons keep the caret where it is.
  root.addEventListener('mousedown', (e) => {
    if ((e.target as HTMLElement).closest('.cv-h,.cv-tbar')) e.preventDefault();
  });

  // Copying from a block copies its Markdown, so links, tags and mentions paste back as they were.
  const copyOut = (e: ClipboardEvent, cut: boolean): void => {
    const v = viewOf(e.target as Node);
    const ed = v && (v.body.isContentEditable ? v.body : (e.target as HTMLElement).closest<HTMLElement>('th,td'));
    if (!v || !ed || !e.clipboardData) return;
    const sel = selection(ed);
    if (!sel || sel.s === sel.e) return;
    const inl = domInline(ed);
    const part = M.splitInline(M.splitInline(inl, sel.e)[0], sel.s)[1];
    e.preventDefault();
    e.clipboardData.setData('text/plain', M.serializeInline(part));
    if (cut) document.execCommand('delete');
  };
  root.addEventListener('copy', (e) => copyOut(e, false));
  root.addEventListener('cut', (e) => copyOut(e, true));

  // ── focus: chips come back when the caret leaves a block ───────────────────────────────────

  root.addEventListener('focusin', (e) => {
    const v = viewOf(e.target as Node);
    views.forEach((x) => x.el.classList.toggle('on', x === v));
  });
  root.addEventListener('focusout', (e) => {
    const v = viewOf(e.target as Node);
    const to = (e as FocusEvent).relatedTarget as Node | null;
    if (!v || (to && v.el.contains(to))) return;
    if (pop && pop.view === v && to && pop.box.contains(to)) return;
    setTimeout(() => {
      if (pop && pop.view === v) closePop();
    }, 150);
    if (!v.dirty || !views.includes(v)) return;
    v.dirty = false;
    // Drawn again from its Markdown: typed `[[links]]`, `#tags` and pasted text become chips,
    // and edited Markdown takes the blocks it now reads as.
    if (v.body.isContentEditable || v.b.kind === 'raw' || v.b.kind === 'table') redraw(v);
  });
  root.addEventListener('keyup', (e) => {
    if (!pop || !['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) return;
    const v = viewOf(e.target as Node);
    if (v) suggest(v);
  });

  // ── dragging blocks ────────────────────────────────────────────────────────────────────────

  root.addEventListener('pointerdown', (e) => {
    const grip = (e.target as HTMLElement).closest<HTMLElement>('[data-grip]');
    if (!grip || e.button !== 0) return;
    const v = viewOf(grip);
    if (!v) return;
    e.preventDefault();
    const y0 = e.clientY;
    let dragging = false;
    let to = -1;
    const line = el('div', 'cv-drop');
    const scroller = root.closest<HTMLElement>('.vx-note-scroll');
    grip.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent): void => {
      if (!dragging && Math.abs(ev.clientY - y0) < 5) return;
      if (!dragging) {
        dragging = true;
        v.el.classList.add('cv-dragging');
        root.appendChild(line);
      }
      if (scroller) {
        const sb = scroller.getBoundingClientRect();
        if (ev.clientY < sb.top + 48) scroller.scrollBy(0, -12);
        else if (ev.clientY > sb.bottom - 48) scroller.scrollBy(0, 12);
      }
      const base = root.getBoundingClientRect();
      to = views.length;
      for (let i = 0; i < views.length; i++) {
        const r = views[i].el.getBoundingClientRect();
        if (ev.clientY < r.top + r.height / 2) {
          to = i;
          break;
        }
      }
      const ref = views[to]?.el.getBoundingClientRect();
      const lastR = views[views.length - 1].el.getBoundingClientRect();
      line.style.top = (ref ? ref.top : lastR.bottom) - base.top - 1 + 'px';
    };
    const up = (): void => {
      grip.removeEventListener('pointermove', move);
      grip.removeEventListener('pointerup', up);
      grip.removeEventListener('pointercancel', up);
      line.remove();
      v.el.classList.remove('cv-dragging');
      if (!dragging) {
        blockMenu(v, grip);
        return;
      }
      const from = views.indexOf(v);
      if (to < 0 || to === from || to === from + 1) return;
      moveTo(v, to > from ? to - 1 : to);
    };
    grip.addEventListener('pointermove', move);
    grip.addEventListener('pointerup', up);
    grip.addEventListener('pointercancel', up);
  });

  /** Move view `v` so it ends at index `to`. */
  function moveTo(v: View, to: number): void {
    const from = views.indexOf(v);
    if (from < 0 || to < 0 || to >= views.length || to === from) return;
    B.moveBlock(doc, from, to);
    views.splice(from, 1);
    views.splice(to, 0, v);
    const ref = views[to + 1];
    page.insertBefore(v.el, ref ? ref.el : null);
    commit(true);
    editableOf(v).focus({ preventScroll: true });
  }

  function blockMenu(v: View, at: HTMLElement): void {
    const i = views.indexOf(v);
    const text = TEXT_KINDS.includes(v.b.kind);
    const turn = (label: string, icon: string, to: B.TurnInto): { label: string; icon: string; run: () => void } => ({ label, icon, run: withLive(v, (lv) => turnView(lv, to)) });
    openMenu(
      [
        ...(text
          ? [
              turn(t('Text'), IC.text, 'paragraph'),
              turn(t('Heading 1'), IC.h1, 'h1'),
              turn(t('Heading 2'), IC.h2, 'h2'),
              turn(t('Heading 3'), IC.h3, 'h3'),
              turn(t('Bulleted list'), I.list, 'ul'),
              turn(t('Numbered list'), IC.ol, 'ol'),
              turn(t('Task'), I.task, 'task'),
              turn(t('Quote'), I.quote, 'quote'),
              turn(t('Code block'), I.code, 'code'),
              { sep: true, label: '' },
            ]
          : []),
        { label: t('Move up'), icon: I.foldUp, disabled: i <= 0, run: withLive(v, (lv) => moveTo(lv, views.indexOf(lv) - 1)) },
        { label: t('Move down'), icon: I.foldDown, disabled: i >= views.length - 1, run: withLive(v, (lv) => moveTo(lv, views.indexOf(lv) + 1)) },
        { label: t('Duplicate'), icon: I.copy, run: withLive(v, (lv) => insertAfter(lv, lv.b.src, null)) },
        { label: t('Edit as Markdown'), icon: I.code, run: withLive(v, (lv) => editRaw(lv)) },
        { sep: true, label: '' },
        { label: t('Delete'), icon: I.trash, danger: true, run: withLive(v, (lv) => removeView(lv, 'prev')) },
      ],
      at,
    );
  }

  /** Edit one block as Markdown in place; it is read again when the caret leaves. */
  function editRaw(v: View): void {
    const box = rawEl(v.b.src, false);
    box.classList.add('cv-rawnow');
    v.body.replaceWith(box);
    v.body = box;
    const ta = box.querySelector('textarea')!;
    ta.addEventListener('input', () => {
      v.b.src = ta.value.split('\n').join(doc.eol);
      v.dirty = true;
      commit();
    });
    ta.addEventListener('blur', () => {
      if (!views.includes(v)) return;
      v.dirty = false;
      redraw(v);
      commit(true);
    });
    ta.focus();
  }

  // ── links and images ───────────────────────────────────────────────────────────────────────

  /** The note a wikilink target names (as the server resolves it: same folder first). */
  function resolve(target: string): string | null {
    const raw = target.trim().replace(/^\//, '');
    if (!raw) return null;
    const tl = raw.replace(/\.md$/i, '').toLowerCase();
    const notes = allNotes();
    const from = target.trim().startsWith('/') ? '' : dirOf(h.path() || '');
    if (tl.includes('/')) {
      const exact = notes.find((n) => n.path.replace(/\.md$/i, '').toLowerCase() === tl);
      if (exact) return exact.path;
      const suf = notes.filter((n) => n.path.replace(/\.md$/i, '').toLowerCase().endsWith('/' + tl));
      return suf[0]?.path || null;
    }
    const same = notes.filter((n) => n.name.toLowerCase() === tl || baseName(n.path).replace(/\.md$/i, '').toLowerCase() === tl);
    if (!same.length) return null;
    return (same.find((n) => dirOf(n.path) === from) || same.find((n) => dirOf(n.path) === '') || same[0]).path;
  }

  function imageUrl(src: string, byName: boolean): string | null {
    const s = src.trim();
    if (/^https?:\/\//i.test(s)) {
      const host = s.split('://')[1]?.split(/[/?#]/)[0] || '';
      if (/\s/.test(s) || host.includes('@') || /\.svgz?$/i.test(s.split(/[?#]/)[0])) return null;
      return s;
    }
    if (/^data:/i.test(s)) {
      const c = s.replace(/\s/g, '');
      return /^data:image\/(png|jpe?g|gif|webp);base64,/i.test(c) ? c : null;
    }
    let name = s.replace(/^path:/i, '').trim();
    if (/^[a-z][\w+.-]*:/i.test(name) || name.startsWith('//')) return null;
    try {
      name = decodeURIComponent(name);
    } catch {
      /* written as is */
    }
    name = name.split(/[?#]/)[0];
    if (!IMAGE_EXT.test(name)) return null;
    const dir = dirOf(h.path() || '');
    const cands = [!name.startsWith('/') ? norm(dir ? dir + '/' + name : name) : null, norm(name.replace(/^\/+/, ''))].filter((x): x is string => !!x);
    for (const c of cands) {
      const u = images?.get(c.toLowerCase());
      if (u) return u;
    }
    if (byName && images) {
      const base = baseName(name).toLowerCase();
      for (const [p, u] of images) if (baseName(p) === base) return u;
    }
    const c = cands[0];
    return c ? '/api/vault/file?path=' + c.split('/').map(encodeURIComponent).join('/') : null;
  }

  function norm(p: string): string | null {
    const out: string[] = [];
    for (const seg of p.split('/')) {
      if (!seg || seg === '.') continue;
      if (seg === '..') {
        if (!out.length) return null;
        out.pop();
      } else out.push(seg);
    }
    return out.join('/') || null;
  }

  // The note's images (and its folder's), so `![[name.png]]` finds its file the way the reader does.
  const path0 = h.path();
  if (path0)
    void noteImages(path0)
      .then((r) => {
        if (destroyed) return;
        images = new Map<string, string>();
        const add = (x: VaultImage): void => void images!.set(x.path.toLowerCase(), x.url);
        r.images.forEach(add);
        r.folder_images.forEach(add);
        // Pictures drawn before the list came: look again.
        root.querySelectorAll<HTMLElement>('[data-src]').forEach((x) => {
          const img = x.querySelector('img');
          const u = imageUrl(x.dataset.src || '', true);
          if (img && u && img.getAttribute('src') !== u) img.src = u;
        });
      })
      .catch(() => {
        /* the guessed addresses stay */
      });

  // ── the toolbar ────────────────────────────────────────────────────────────────────────────

  function current(): View | null {
    const v = viewOf(document.activeElement);
    return v || views[views.length - 1] || null;
  }

  function format(k: string): void {
    const v = current();
    if (!v) return;
    if (!views.includes(v)) return;
    const text = v.body.isContentEditable;
    switch (k) {
      case 'b':
      case 'i':
        if (text) mark(v, k === 'b' ? 'strong' : 'em');
        break;
      case 'code': {
        const sel = text ? selection(v.body) : null;
        if (sel && sel.s !== sel.e) mark(v, 'code');
        else if (text) turnView(v, 'code');
        break;
      }
      case 'h':
        if (text) turnView(v, 'h2');
        break;
      case 'ul':
      case 'task':
      case 'quote':
        if (text) turnView(v, k);
        break;
      case 'hl':
        if (text) highlightPrompt(v);
        break;
      case 'link':
        if (text) linkPrompt(v);
        break;
      case 'wiki':
        if (text) typeText(v, '[[');
        else insertAfter(v, '', 0).forEach((x) => typeText(x, '[['));
        break;
      case 'img':
        pickImages(v);
        break;
      case 'board':
        addBoard(v);
        break;
    }
  }

  // ── the API ────────────────────────────────────────────────────────────────────────────────

  function blockStart(i: number): number {
    let n = doc.lead.length;
    for (let k = 0; k < i; k++) {
      const b = doc.blocks[k];
      if (b.kind === 'paragraph' && !b.src.trim()) continue;
      n += b.src.length + (b.eol || doc.eol).length + b.gap.length;
    }
    return n;
  }

  /** Characters of syntax before a block's text (`## `, `- [ ] `, `> `). */
  function prefixLen(b: B.Block): number {
    const d = B.readBlock(b);
    if (d.kind === 'heading') return d.lead.length + d.level + d.sep.length;
    if (d.kind === 'item') return d.indent.length + d.marker.length + d.sep.length + (d.task !== null ? 3 + d.tsep.length : 0);
    if (d.kind === 'quote') return 2;
    if (d.kind === 'paragraph') return d.lead.length;
    if (d.kind === 'code') return d.open.length + 1;
    return 0;
  }

  drawAll();

  return {
    root,
    text: () => B.serializeDoc(doc),
    setText(next: string): void {
      if (next === B.serializeDoc(doc)) return;
      const at = caretSnap();
      const had = root.contains(document.activeElement);
      doc = B.parseDoc(next);
      closePop();
      drawAll();
      hist.stack = [{ text: next, at }];
      hist.i = 0;
      if (had) focusBlock(Math.min(at.i, views.length - 1), at.off);
    },
    format,
    focus: () => {
      const i = views.findIndex((v) => TEXT_KINDS.includes(v.b.kind) && v.b.kind !== 'quote');
      focusBlock(i < 0 ? 0 : i, -1);
    },
    sourceOffset(): number {
      const v = viewOf(document.activeElement) || views[0];
      if (!v) return 0;
      const i = indexOf(v);
      const sel = v.body.isContentEditable ? selection(v.body) : null;
      const inside = sel ? Math.min(v.b.src.length, prefixLen(v.b) + sel.e) : 0;
      return blockStart(i) + inside;
    },
    focusSource(offset: number): void {
      let i = 0;
      while (i < doc.blocks.length - 1 && blockStart(i + 1) <= offset) i++;
      const b = doc.blocks[i];
      if (!b) return;
      const off = Math.max(0, offset - blockStart(i) - prefixLen(b));
      const v = views[i];
      if (v?.body.isContentEditable) focusBlock(i, Math.min(off, visibleLength(v.body)));
      else focusBlock(i, off);
    },
    destroy(): void {
      destroyed = true;
      closePop();
      closeChipPop();
      root.remove();
    },
  };
}
