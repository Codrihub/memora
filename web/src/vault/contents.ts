// What a note holds beside its text. Contents is the outline and, under a line, a row for links,
// mentions, images and details: a column or panel beside the page on wide screens, a panel under its
// button on tablets, a bottom sheet on phones. A row opens its section in the note's place, with a
// way back, so nothing long is squeezed into the side.

import { attr, el, esc } from '../dom';
import { t } from '../i18n';
import { I } from './icons';
import { closePanel, openPanel } from './panel';
import { noteTitle } from '../state';
import { dirOf, folderColor, ROOT_LABEL } from './store';
import { fadeScroll } from '../ui/scroll-fade';
import { galleryGrid, noteImages, type NoteImages } from './images';

export interface ContentsData {
  heads: HTMLElement[];
  backlinks: { path: string; name: string }[];
  outs: { name: string; path: string | null }[];
  /** Rendered wikilinks in the body, in reading order. */
  links: HTMLElement[];
  /** The Details section: property rows (folder, tags, dates, counts) as HTML. */
  details: string;
  /** The note's path, for its image gallery. */
  path: string;
  /** How many vault images the note shows. */
  images: number;
}

interface ContentsActions {
  open: (path: string) => void;
  create: (name: string, at: HTMLElement) => void;
  jump: (target: HTMLElement) => void;
  /** The heading being read right now (-1: none). */
  current: () => number;
  /** The section shown in the note's place (null: the note). */
  section: () => SectionId | null;
  show: (k: SectionId | null) => void;
  /** Details: a folder or a tag was picked. */
  folder: (path: string) => void;
  tag: (tag: string) => void;
}

/** What opens in the note's place, from its row in Contents. */
export type SectionId = 'out' | 'back' | 'img' | 'info';

const LS_OPEN = 'memora.reader.contents';

/** Whether Contents is open beside a wide reader (default: open). */
export function contentsOpen(): boolean {
  try {
    return localStorage.getItem(LS_OPEN) !== '0';
  } catch {
    return true;
  }
}

export function setContentsOpen(open: boolean): void {
  try {
    localStorage.setItem(LS_OPEN, open ? '1' : '0');
  } catch {
    /* storage blocked */
  }
}

const JUMP = `<svg class="vx-i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 7h10M4 12h7M4 17h10"/><path d="M18 9v8M15 14l3 3 3-3"/></svg>`;

interface SectionRow {
  k: SectionId;
  label: string;
  icon: string;
  n?: number;
}

/** The sections a note has (a note without links has no Links). */
export function sectionsOf(d: ContentsData): SectionRow[] {
  const all: SectionRow[] = [
    { k: 'out', label: t('Links'), icon: I.link, n: d.outs.length },
    { k: 'back', label: t('Mentions'), icon: I.quote, n: d.backlinks.length },
    { k: 'img', label: t('Images'), icon: I.image },
    { k: 'info', label: t('Details'), icon: I.info },
  ];
  return all.filter((x) => x.n !== 0);
}

/** Contents: the outline, and under a line the sections that open in the note's place. `inPanel`
 *  closes the panel after a pick. */
export function contentsBody(d: ContentsData, act: ContentsActions, inPanel: boolean): HTMLElement {
  const body = el('div', 'vx-ct');
  const top = Math.min(...d.heads.map((h) => Number(h.tagName[1]) || 2), 6);
  const outline = d.heads
    .map((h, i) => {
      const lv = Math.max(0, Math.min(3, (Number(h.tagName[1]) || 2) - top));
      return `<button type="button" class="vx-ct-h" data-h="${i}" style="--lv:${lv}">${esc((h.textContent || '').trim())}</button>`;
    })
    .join('');
  const rows = sectionsOf(d)
    .map((x) => `<button type="button" class="vx-ct-go" data-sec="${x.k}">${x.icon}<span>${esc(x.label)}</span>${x.n ? `<small>${x.n}</small>` : ''}${I.caret}</button>`)
    .join('');
  body.innerHTML = `${outline ? `<nav class="vx-ct-toc" aria-label="${attr(t('Outline'))}"><b>${t('Contents')}</b>${outline}</nav>` : ''}<div class="vx-ct-more">${rows}</div>`;
  fadeScroll(body);
  markHead(body, act.current(), true);
  markSection(body, act.section());
  body.onclick = (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('button');
    if (!b) return;
    if (inPanel) closePanel();
    if (b.dataset.h) {
      markHead(body, Number(b.dataset.h), false);
      act.jump(d.heads[Number(b.dataset.h)]);
    } else if (b.dataset.sec) {
      const k = b.dataset.sec as SectionId;
      act.show(act.section() === k ? null : k);
    }
  };
  return body;
}

/** Mark the section shown in the note's place (null: the note itself). */
export function markSection(root: HTMLElement, k: SectionId | null): void {
  (root.matches('.vx-ct') ? root : root.querySelector('.vx-ct'))?.classList.toggle('away', !!k);
  root.querySelectorAll<HTMLElement>('.vx-ct-go').forEach((b) => {
    if (b.dataset.sec === k) b.setAttribute('aria-current', 'page');
    else b.removeAttribute('aria-current');
  });
}

/** One section with the room of the whole page, and the way back to the note on top. */
export function sectionPage(k: SectionId, d: ContentsData, act: ContentsActions): HTMLElement {
  const row = sectionsOf(d).find((x) => x.k === k)!;
  const root = el('section', 'vx-secp');
  root.setAttribute('aria-label', row.label);
  // Each link's places in the text, so its jump button walks through them.
  const spots = new Map<string, HTMLElement[]>();
  for (const a of d.links) {
    const key = (a.textContent || '').trim().toLowerCase();
    spots.set(key, [...(spots.get(key) || []), a]);
  }
  const note = (path: string): string =>
    `<i style="--fc:${attr(folderColor(dirOf(path)))}"></i><span><b>${esc(noteTitle(path))}</b><small>${esc(dirOf(path) || ROOT_LABEL)}</small></span>`;
  const link = (o: ContentsData['outs'][number]): string => {
    const n = spots.get(o.name.trim().toLowerCase())?.length || 0;
    const jump = n
      ? `<button type="button" class="vx-ct-jump" data-l="${attr(o.name)}" aria-label="${attr(t('Show “{name}” in the text', { name: o.name }))}" title="${attr(t('Show in the text'))}">${JUMP}${
          n > 1 ? `<b>${n}</b>` : ''
        }</button>`
      : '';
    return `<div class="vx-ct-row">${
      o.path
        ? `<button type="button" class="vx-ct-i" data-open="${attr(o.path)}">${note(o.path)}</button>`
        : `<button type="button" class="vx-ct-i missing" data-create="${attr(o.name)}" title="${attr(t('Create this note'))}"><i></i><span><b>${esc(
            o.name,
          )}</b><small>${t('Not created yet · create it')}</small></span></button>`
    }${jump}</div>`;
  };
  let scope: 'note' | 'folder' = d.images ? 'note' : 'folder';
  const inside: Record<SectionId, () => string> = {
    out: () => `<div class="vx-secp-list">${d.outs.map(link).join('')}</div>`,
    back: () => `<div class="vx-secp-list">${d.backlinks.map((b) => `<div class="vx-ct-row"><button type="button" class="vx-ct-i" data-open="${attr(b.path)}">${note(b.path)}</button></div>`).join('')}</div>`,
    img: () =>
      `<div class="vx-ct-scope" role="group" aria-label="${attr(t('Which images'))}">${(['note', 'folder'] as const)
        .map((x) => `<button type="button" data-scope="${x}" aria-pressed="${x === scope}">${x === 'note' ? t('This note') : t('This folder')}</button>`)
        .join('')}</div><div class="vx-secp-gal"></div>`,
    info: () => d.details,
  };
  root.innerHTML = `<div class="vx-secp-bar"><button type="button" class="vx-secp-back">${I.back}<span>${esc(t('Back to {place}', { place: noteTitle(d.path) }))}</span></button></div>
    <h1 class="vx-secp-t" tabindex="-1">${esc(row.label)}${row.n ? `<small>${row.n}</small>` : ''}</h1>${inside[k]()}`;

  if (k === 'img') {
    const gallery = root.querySelector<HTMLElement>('.vx-secp-gal')!;
    let found: Promise<NoteImages> | null = null;
    const fill = (): void => {
      if (!found) gallery.innerHTML = `<p class="vx-ct-none">${t('Loading the images…')}</p>`;
      found ||= noteImages(d.path);
      found.then(
        (g) => {
          const [images, none] = scope === 'note' ? [g.images, t('This note shows no image of its folder yet.')] : [g.folder_images, t('This folder has no images yet.')];
          gallery.replaceChildren(
            galleryGrid(images, none, () => {
              found = null;
              fill();
            }),
          );
        },
        (e: Error) => (gallery.innerHTML = `<p class="vx-ct-none">${t('Could not load the images: {error}', { error: esc(e.message) })}</p>`),
      );
    };
    fill();
    root.querySelectorAll<HTMLElement>('[data-scope]').forEach((b) => {
      b.onclick = () => {
        scope = b.dataset.scope as typeof scope;
        root.querySelectorAll<HTMLElement>('[data-scope]').forEach((x) => x.setAttribute('aria-pressed', String(x === b)));
        fill();
      };
    });
  }
  root.addEventListener('click', (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('button');
    if (!b) return;
    if (b.classList.contains('vx-secp-back')) act.show(null);
    else if (b.classList.contains('vx-meta-folder')) act.folder(b.dataset.f || '');
    else if (b.dataset.tag) act.tag(b.dataset.tag);
    else if (b.dataset.l != null) act.jump((spots.get(b.dataset.l.trim().toLowerCase()) || [])[0]);
    else if (b.dataset.open) act.open(b.dataset.open);
    else if (b.dataset.create) act.create(b.dataset.create, b);
  });
  return root;
}

/** Mark the heading being read; `reveal` scrolls it into the list's view. */
export function markHead(root: HTMLElement, i: number, reveal: boolean): void {
  let on: HTMLElement | null = null;
  root.querySelectorAll<HTMLElement>('.vx-ct-h').forEach((b) => {
    const cur = Number(b.dataset.h) === i;
    b.classList.toggle('on', cur);
    if (cur) {
      b.setAttribute('aria-current', 'location');
      on = b;
    } else b.removeAttribute('aria-current');
  });
  const lst = root.closest<HTMLElement>('.vx-ct') || root.querySelector<HTMLElement>('.vx-ct');
  const b = on as HTMLElement | null;
  if (!reveal || !b || !lst) return;
  // Only the list moves, never the page.
  requestAnimationFrame(() => {
    const top = b.getBoundingClientRect().top - lst.getBoundingClientRect().top + lst.scrollTop;
    if (top < lst.scrollTop + 8 || top + b.offsetHeight > lst.scrollTop + lst.clientHeight - 8)
      lst.scrollTop = Math.max(0, top - lst.clientHeight / 3);
  });
}

/** Where there is no room for the column: Contents under its button, or as a bottom sheet on phones. */
export function openContentsPanel(anchor: HTMLElement, d: ContentsData, act: ContentsActions): void {
  openPanel(anchor, t('This note'), contentsBody(d, act, true), 'vx-pop-ct');
}
