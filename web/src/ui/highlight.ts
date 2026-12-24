// Highlighted text: `==text==`, in a colour `=={blue}text==`, with what it means
// `=={blue: why it matters}text==`, or with a line under it `=={underline red: why}text==`. The server draws notes the same way
// (crates/core/src/vault/highlight.rs); this is for the Canvas editor and Mnemo's answers.

import { esc } from '../dom';

export const HL_COLORS: Record<string, string> = {
  yellow: '#facc15',
  orange: '#fb923c',
  red: '#f87171',
  pink: '#f472b6',
  purple: '#a78bfa',
  blue: '#60a5fa',
  cyan: '#22d3ee',
  teal: '#2dd4bf',
  green: '#4ade80',
  lime: '#a3e635',
  brown: '#b08968',
  gray: '#94a3b8',
  grey: '#94a3b8',
};
const DEFAULT = HL_COLORS.yellow;

/** A highlight in a line: its braces (1) and its text (2). */
export const HL_RE = /==(?:\{([^{}\n]*)\})?([^\s=](?:=?[^=])*)==/g;

/** True when `==` at `at` can open a highlight: not inside a word, unless one just closed there. */
export const hlOpens = (s: string, at: number, prevEnd: number): boolean => at === prevEnd || !/[\p{L}\p{N}=]/u.test(s[at - 1] ?? '');

function hexOf(name: string): string | null {
  const n = name.trim().toLowerCase();
  const known = Object.entries(HL_COLORS).find(([k]) => k === n);
  if (known) return known[1];
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6})$/.exec(n);
  return m ? '#' + (m[1].length === 3 ? m[1].replace(/./g, '$&$&') : m[1]) : null;
}

export interface HlLook {
  /** `#rrggbb`, or `currentcolor` for an underline in the text's own colour. */
  color: string;
  /** A line under the text instead of a background. */
  underline: boolean;
  /** What it means ('' when it does not say). */
  note: string;
}

/** A colour, `underline`, or both in any order. */
function lookOf(s: string): Omit<HlLook, 'note'> | null {
  let color = '';
  let underline = false;
  for (const w of s.trim().split(/\s+/)) {
    if (/^underline$/i.test(w)) underline = true;
    else {
      const hex = color ? null : hexOf(w);
      if (!hex) return null;
      color = hex;
    }
  }
  return color || underline ? { color: color || 'currentcolor', underline } : null;
}

/** What stands in the braces: a look, a look and a meaning, or only a meaning. */
export function hlSpec(spec: string): HlLook {
  const s = spec.trim();
  if (!s) return { color: DEFAULT, underline: false, note: '' };
  const only = lookOf(s);
  if (only) return { ...only, note: '' };
  const i = s.indexOf(':');
  const look = i > 0 ? lookOf(s.slice(0, i)) : null;
  return look ? { ...look, note: s.slice(i + 1).trim() } : { color: DEFAULT, underline: false, note: s.replace(/^:\s*/, '') };
}

/** The opening tag of a highlight, as the server writes it. */
export function hlTag(l: HlLook): string {
  return `<mark class="hl${l.underline ? ' ul' : ''}" style="--hl:${l.color}"${l.note ? ` data-note="${esc(l.note)}"` : ''}>`;
}

/** Number the highlights that say what they mean (`data-note`, as the renderer of answers leaves
 *  them) and list them at the end; the same colour and meaning keep one number. `why` renders a meaning. */
export function numberHighlights(html: string, title: string, why: (note: string) => string): string {
  const list: { looks: string; note: string; words: string }[] = [];
  const out = html.replace(/<mark (class="hl(?: ul)?" style="--hl:(?:#[0-9a-f]{6}|currentcolor)") data-note="([^"]*)">([\s\S]*?)<\/mark>/g, (_m, looks: string, note: string, inner: string) => {
    let n = list.findIndex((x) => x.looks === looks && x.note === note) + 1;
    if (!n) n = list.push({ looks, note, words: inner.replace(/<[^>]*>/g, '') });
    return `<mark ${looks} data-n="${n}" title="${note}">${inner}<sup data-n="${n}"></sup></mark>`;
  });
  if (!list.length) return html;
  const raw = (s: string): string => s.replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&amp;/g, '&');
  const rows = list.map((x, i) => {
    const words = raw(x.words);
    return `<li ${x.looks} data-n="${i + 1}"><q>${esc(words.length > 80 ? words.slice(0, 80).trimEnd() + '…' : words)}</q><span>${why(raw(x.note))}</span></li>`;
  });
  return `${out}\n<section class="hl-notes"><p class="hl-t" role="heading" aria-level="2">${esc(title)}</p><ol>${rows.join('')}</ol></section>`;
}

/** Looks of highlights and their list, under `root` (a note, the editor, a chat). */
export const highlightCSS = (root: string): string => `
${root} mark.hl{color:inherit;background:color-mix(in srgb,var(--hl) 34%,transparent);border-radius:3px;padding:.08em .16em;-webkit-box-decoration-break:clone;box-decoration-break:clone}
:root[data-theme=light] ${root} mark.hl{background:color-mix(in srgb,var(--hl) 42%,transparent)}
${root} mark.hl.ul,:root[data-theme=light] ${root} mark.hl.ul{padding:0;border-radius:0;background:none;text-decoration:underline 2px var(--hl);text-underline-offset:.22em;text-decoration-skip-ink:none}
:root[data-theme=light] ${root} mark.hl.ul:not([style*=currentcolor]){text-decoration-color:color-mix(in srgb,var(--hl) 82%,#000)}
${root} mark.hl.ul sup{display:inline-block;text-decoration:none}
${root} mark.hl[data-n]{cursor:pointer}
${root} .hl-notes li{cursor:pointer}
${root} mark.hl sup{margin-inline-start:.18em;line-height:0}
${root} mark.hl sup::before,${root} .hl-notes li::before{content:attr(data-n);font-size:.68em;font-weight:700;font-variant-numeric:tabular-nums}
${root} .hl-notes{margin:2.2em 0 0;padding-top:14px;border-top:1px solid var(--line)}
${root} .hl-notes .hl-t{margin:0 0 6px;font-size:13px;font-weight:650;letter-spacing:.02em;color:var(--text-2)}
${root} .hl-notes ol{margin:0;padding:0;list-style:none}
${root} .hl-notes li{display:grid;grid-template-columns:22px minmax(0,1fr);gap:2px 10px;margin:0;padding:8px 6px;border-radius:8px;font-size:.9em;line-height:1.5;scroll-margin:90px}
${root} .hl-notes li::before{grid-row:1/3;width:20px;height:20px;margin-top:1px;display:grid;place-items:center;border-radius:6px;font-size:11px;background:color-mix(in srgb,var(--hl) 42%,transparent)}
${root} .hl-notes li.ul::before{background:none;border-bottom:2px solid var(--hl);border-radius:0}
${root} .hl-notes q{quotes:none;color:var(--muted);font-size:.93em;overflow-wrap:anywhere}
${root} .hl-notes li>span{grid-column:2;overflow-wrap:anywhere}
${root} .hl-notes li.at,${root} mark.hl.at{outline:2px solid var(--hl);outline-offset:1px}
`;

/** The list's title, for a note the server drew. */
export function titleHighlights(root: HTMLElement, title: string): void {
  root.querySelector('.hl-notes')?.insertAdjacentHTML('afterbegin', `<p class="hl-t" role="heading" aria-level="2">${esc(title)}</p>`);
}

/** A click on a numbered highlight shows its meaning, one on a meaning shows its text. */
export function followHighlight(target: HTMLElement, root: HTMLElement): boolean {
  const from = target.closest<HTMLElement>('mark.hl[data-n],.hl-notes li');
  if (!from || !root.contains(from) || target.closest('a,button') || String(document.getSelection() ?? '')) return false;
  const n = from.dataset.n;
  const to = root.querySelector<HTMLElement>(from.tagName === 'LI' ? `mark.hl[data-n="${n}"]` : `.hl-notes li[data-n="${n}"]`);
  if (!to) return false;
  const calm = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  to.scrollIntoView({ block: 'center', behavior: calm ? 'auto' : 'smooth' });
  to.classList.add('at');
  window.setTimeout(() => to.classList.remove('at'), 1600);
  return true;
}
