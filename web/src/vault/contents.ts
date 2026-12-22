// What a note holds beside its text: the outline, links, mentions, images and details, as one quiet list of
// sections that open and close. A column beside the page on wide screens, a panel under its button on
// tablets, a bottom sheet on phones.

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
  /** Details: a folder or a tag was picked. */
  folder: (path: string) => void;
  tag: (tag: string) => void;
}

type Section = 'toc' | 'out' | 'back' | 'img' | 'info';
/** The sections left open, kept from note to note. */
const unfolded = new Set<Section>(['toc']);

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

/** The sections of the panel; empty ones are left out. `inPanel` closes the panel after a jump. */
export function contentsBody(d: ContentsData, act: ContentsActions, inPanel: boolean): HTMLElement {
  const body = el('div', 'vx-ct');
  // Each link's places in the text, so its jump button walks through them.
  const spots = new Map<string, HTMLElement[]>();
  for (const a of d.links) {
    const k = (a.textContent || '').trim().toLowerCase();
    spots.set(k, [...(spots.get(k) || []), a]);
  }
  const step = new Map<string, number>();

  const note = (path: string): string =>
    `<i style="--fc:${attr(folderColor(dirOf(path)))}"></i><span><b>${esc(noteTitle(path))}</b><small>${esc(dirOf(path) || ROOT_LABEL)}</small></span>`;
  const outline = (): string => {
    const top = Math.min(...d.heads.map((h) => Number(h.tagName[1]) || 2), 6);
    return `<nav aria-label="${attr(t('Outline'))}">${d.heads
      .map((h, i) => {
        const lv = Math.max(0, Math.min(3, (Number(h.tagName[1]) || 2) - top));
        return `<button type="button" class="vx-ct-h" data-h="${i}" style="--lv:${lv}">${esc((h.textContent || '').trim())}</button>`;
      })
      .join('')}</nav>`;
  };
  const link = (o: ContentsData['outs'][number]): string => {
    const n = spots.get(o.name.trim().toLowerCase())?.length || 0;
    const jump = n
      ? `<button type="button" class="vx-ct-jump" data-l="${attr(o.name)}" aria-label="${attr(t('Show “{name}” in the text', { name: o.name }))}" title="${attr(
          n > 1 ? t('Show in the text ({n} places)', { n }) : t('Show in the text'),
        )}">${JUMP}${n > 1 ? `<b>${n}</b>` : ''}</button>`
      : '';
    return `<div class="vx-ct-row">${
      o.path
        ? `<button type="button" class="vx-ct-i" data-open="${attr(o.path)}">${note(o.path)}</button>`
        : `<button type="button" class="vx-ct-i missing" data-create="${attr(o.name)}" title="${attr(t('Create this note'))}"><i></i><span><b>${esc(
            o.name,
          )}</b><small>${t('Not created yet · create it')}</small></span></button>`
    }${jump}</div>`;
  };
  const mention = (b: ContentsData['backlinks'][number]): string => `<button type="button" class="vx-ct-i" data-open="${attr(b.path)}">${note(b.path)}</button>`;

  let scope: 'note' | 'folder' = d.images ? 'note' : 'folder';
  const sections: { k: Section; label: string; n?: number; html: string }[] = [
    { k: 'toc', label: t('Contents'), html: d.heads.length ? outline() : '' },
    { k: 'out', label: t('Links'), n: d.outs.length, html: d.outs.map(link).join('') },
    { k: 'back', label: t('Mentions'), n: d.backlinks.length, html: d.backlinks.map(mention).join('') },
    {
      k: 'img',
      label: t('Images'),
      n: d.images,
      html: `<div class="vx-ct-scope" role="group" aria-label="${attr(t('Which images'))}">${(['note', 'folder'] as const)
        .map((k) => `<button type="button" data-scope="${k}" aria-pressed="${k === scope}">${k === 'note' ? t('This note') : t('This folder')}</button>`)
        .join('')}</div><div class="vx-ct-gal"></div>`,
    },
    { k: 'info', label: t('Details'), html: d.details },
  ];
  body.innerHTML = sections
    .filter((s) => s.html)
    .map(
      (s) =>
        `<details class="vx-ct-s" data-s="${s.k}"${unfolded.has(s.k) ? ' open' : ''}><summary>${esc(s.label)}${s.n ? `<small>${s.n}</small>` : ''}${I.caret}</summary>${s.html}</details>`,
    )
    .join('');
  fadeScroll(body);

  const gallery = body.querySelector<HTMLElement>('.vx-ct-gal')!;
  let found: Promise<NoteImages> | null = null;
  const fillImages = (): void => {
    if (!found) gallery.innerHTML = `<p class="vx-ct-none">${t('Loading the images…')}</p>`;
    found ||= noteImages(d.path);
    found.then(
      (g) => {
        const [images, none] = scope === 'note' ? [g.images, t('This note shows no image of its folder yet.')] : [g.folder_images, t('This folder has no images yet.')];
        gallery.replaceChildren(
          galleryGrid(images, none, () => {
            found = null;
            fillImages();
          }),
        );
      },
      (e: Error) => (gallery.innerHTML = `<p class="vx-ct-none">${t('Could not load the images: {error}', { error: esc(e.message) })}</p>`),
    );
  };
  body.querySelectorAll<HTMLDetailsElement>('.vx-ct-s').forEach((s) => {
    const k = s.dataset.s as Section;
    s.ontoggle = () => {
      if (s.open) unfolded.add(k);
      else unfolded.delete(k);
      if (k === 'img' && s.open) fillImages();
    };
  });
  if (unfolded.has('img')) fillImages();
  markHead(body, act.current(), true);

  body.onclick = (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('button');
    if (!b) return;
    const leave = (): void => {
      if (inPanel) closePanel();
    };
    if (b.dataset.scope) {
      scope = b.dataset.scope as typeof scope;
      body.querySelectorAll<HTMLElement>('[data-scope]').forEach((x) => x.setAttribute('aria-pressed', String(x === b)));
      fillImages();
    } else if (b.classList.contains('vx-meta-folder')) {
      leave();
      act.folder(b.dataset.f || '');
    } else if (b.dataset.tag) {
      leave();
      act.tag(b.dataset.tag);
    } else if (b.dataset.h) {
      markHead(body, Number(b.dataset.h), false);
      leave();
      act.jump(d.heads[Number(b.dataset.h)]);
    } else if (b.dataset.l != null) {
      const k = b.dataset.l.trim().toLowerCase();
      const at = spots.get(k) || [];
      if (!at.length) return;
      const i = ((step.get(k) ?? -1) + 1) % at.length;
      step.set(k, i);
      leave();
      act.jump(at[i]);
    } else if (b.dataset.open) {
      leave();
      act.open(b.dataset.open);
    } else if (b.dataset.create) act.create(b.dataset.create, b);
  };
  return body;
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
