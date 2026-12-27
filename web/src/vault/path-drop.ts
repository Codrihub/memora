// Phones: the path above a note or a folder is one button. A tap anywhere on it unfolds the whole
// path below, one step per line, so a deep folder never has to be read from cut-off names.

import { attr, el, esc } from '../dom';
import { t } from '../i18n';
import { noteTitle } from '../state';
import { openDrop, type Drop, type DropRow } from '../ui/drop-list';
import { folderGlyph, I } from './icons';
import { foldSteps, stepsTo } from './path-steps';
import { baseName, folderColor, folderIcon, notesUnder, ROOT_LABEL } from './store';

const PHONE = '(max-width: 760px)';

export interface PathSpot {
  folder: string;
  /** The note or board at the end of the path. */
  note?: { path: string; board: boolean };
  go: (folder: string) => void;
}

const SEP = '<span class="vx-crumb-sep" aria-hidden="true">/</span>';

/** The folders between the first crumb and the last one. Phones fold a long row of them into "…". */
export function betweenHTML(folders: string[]): string {
  const { folded, kept } = foldSteps(folders);
  const crumb = (p: string): string => `${SEP}<button class="vx-crumb" data-f="${attr(p)}"><span>${esc(baseName(p))}</span></button>`;
  if (!folded.length) return kept.map(crumb).join('');
  return `<span class="vx-crumb-dots" aria-hidden="true">/ …</span><span class="vx-crumb-mid">${folded.map(crumb).join('')}</span>${kept.map(crumb).join('')}`;
}

/** The path on screen that is unfolded, and what it leads to. */
let live: { key: string; bar: HTMLElement; arrow: HTMLButtonElement; drop?: Drop } | null = null;

const keyOf = (spot: PathSpot): string => `${spot.folder}|${spot.note?.path || ''}`;

function mark(on: boolean): void {
  live?.arrow.setAttribute('aria-expanded', String(on));
  live?.bar.classList.toggle('path-open', on);
}

/** Add the arrow to a path and let a tap on it unfold the steps (phones only; elsewhere its links work as they are). */
export function wirePath(bar: HTMLElement, spot: PathSpot): void {
  const arrow = el('button', 'vx-path-b', I.caret) as HTMLButtonElement;
  arrow.type = 'button';
  arrow.setAttribute('aria-label', t('Breadcrumb'));
  arrow.setAttribute('aria-haspopup', 'menu');
  arrow.setAttribute('aria-expanded', 'false');
  bar.appendChild(arrow);
  // The page was drawn again (an agent changed something): the open path stays, on the new bar.
  if (live?.key === keyOf(spot)) {
    live = { ...live, bar, arrow };
    live.drop?.move(bar);
    mark(true);
  } else live?.drop?.close(true);
  bar.addEventListener(
    'click',
    (e) => {
      if (!window.matchMedia(PHONE).matches || (e.target as HTMLElement).closest('.vx-up')) return;
      e.preventDefault();
      e.stopPropagation();
      if (arrow.getAttribute('aria-expanded') === 'true') live?.drop?.close();
      else open(bar, arrow, spot, e.detail === 0);
    },
    true,
  );
}

function rowsOf(spot: PathSpot): DropRow[] {
  const steps = ['', ...stepsTo(spot.folder)];
  const rows: DropRow[] = steps.map((p, i) => {
    const here = i === steps.length - 1;
    return {
      icon: p ? `<span style="color:${attr(folderColor(p))}">${folderGlyph(folderIcon(p), here)}</span>` : I.vault,
      text: p ? baseName(p) : ROOT_LABEL,
      end: notesUnder(p).length.toLocaleString(),
      cur: here && !spot.note,
      run: () => spot.go(p),
    };
  });
  if (spot.note) rows.push({ icon: spot.note.board ? I.board : I.note, text: noteTitle(spot.note.path), cur: true, run: () => undefined });
  return rows;
}

function open(bar: HTMLElement, arrow: HTMLButtonElement, spot: PathSpot, byKey: boolean): void {
  live?.drop?.close(true);
  live = { key: keyOf(spot), bar, arrow };
  mark(true);
  live.drop = openDrop(bar, t('Breadcrumb'), rowsOf(spot), {
    byKey,
    button: () => live?.arrow ?? arrow,
    onClose: () => {
      mark(false);
      live = null;
    },
  });
}
