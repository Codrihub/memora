import { el, esc } from '../dom';
import { dismissGroup, notify } from '../toast';
import { t } from '../i18n';

const P = (d: string): string =>
  `<svg viewBox="0 0 24 24" aria-hidden="true">${d}</svg>`;

export const ICON = {
  pointer: P('<path d="M5 3l14 8-6.2 1.6L10 19z"/>'),
  hand: P('<path d="M8 13V5.5a1.5 1.5 0 0 1 3 0V12M11 11V4.5a1.5 1.5 0 0 1 3 0V12M14 11.5V6a1.5 1.5 0 0 1 3 0v8a6 6 0 0 1-6 6h-.6a6 6 0 0 1-4.6-2.2L3.6 14.6a1.6 1.6 0 0 1 2.3-2.2L8 14.5"/>'),
  fit: P('<path d="M4 9V5a1 1 0 0 1 1-1h4M15 4h4a1 1 0 0 1 1 1v4M20 15v4a1 1 0 0 1-1 1h-4M9 20H5a1 1 0 0 1-1-1v-4"/>'),
  tidy: P('<rect x="4" y="4" width="6.5" height="6.5" rx="1.5"/><rect x="13.5" y="4" width="6.5" height="6.5" rx="1.5"/><rect x="4" y="13.5" width="6.5" height="6.5" rx="1.5"/><rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.5"/>'),
  link: P('<path d="M5 18c4 0 4-12 9-12h5"/><circle cx="5" cy="18" r="1.6"/><path d="m16 3 3 3-3 3"/>'),
  help: P('<circle cx="12" cy="12" r="9"/><path d="M9.6 9.3a2.4 2.4 0 1 1 3.3 2.2c-.8.4-1.1.9-1.1 1.7M12 16.6h.01"/>'),
  open: P('<path d="M14 4h6v6M20 4l-8.5 8.5M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/>'),
  alL: P('<path d="M4 3v18M8 7h10M8 13h6M8 17h8"/>'),
  alC: P('<path d="M12 3v18M6 7h12M8 12h8M5 17h14"/>'),
  alR: P('<path d="M20 3v18M6 7h10M10 12h6M8 17h8"/>'),
  alT: P('<path d="M3 4h18M7 8v10M12 8v6M17 8v8"/>'),
  alM: P('<path d="M3 12h18M7 6v12M12 8v8M17 5v14"/>'),
  alB: P('<path d="M3 20h18M7 6v10M12 10v6M17 8v8"/>'),
  disH: P('<path d="M4 4v16M20 4v16"/><rect x="9.5" y="7" width="5" height="10" rx="1"/>'),
  disV: P('<path d="M4 4h16M4 20h16"/><rect x="7" y="9.5" width="10" height="5" rx="1"/>'),
  close: P('<path d="M6 6l12 12M18 6 6 18"/>'),
  undo: P('<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11"/>'),
};

export const CURSOR_SVG =
  '<svg viewBox="0 0 18 18"><path d="M2 1.5l13 6.2-5.6 1.5L7 15z" fill="var(--ac)" stroke="#fff" stroke-width="1.3" stroke-linejoin="round"/></svg>';

export interface Chrome {
  tools: HTMLElement;
  zoom: HTMLElement;
  selbar: HTMLElement;
  toast: HTMLElement;
  help: HTMLElement;
  scrim: HTMLElement;
}

function btn(act: string, icon: string, title: string, extra = ''): string {
  return `<button class="cv-btn ${extra}" data-act="${act}" title="${esc(title)}" aria-label="${esc(title)}">${icon}</button>`;
}

export function buildChrome(root: HTMLElement): Chrome {
  // Editing tools only; the rest comes from the shared view chrome.
  const tools = el(
    'div',
    'cv-ui cv-tools',
    btn('tool-select', ICON.pointer, t('Select (V)'), 'on') +
      btn('tool-hand', ICON.hand, t('Hand (H, or hold Space)'), 'wide') +
      '<span class="cv-sep"></span>' +
      `<span class="cv-zoom wide" title="${t('Zoom level')}">100%</span>` +
      `<button class="cv-btn wide" data-act="fit" title="${t('Fit the whole board on screen (Shift+1)')}" aria-label="${t('Fit the whole board on screen')}">${ICON.fit}${t('Fit')}</button>` +
      `<button class="cv-btn" data-act="zoom-100" title="${t('Actual size, 100% (Shift+0)')}" aria-label="${t('Actual size, 100%')}">100%</button>` +
      '<span class="cv-sep"></span>' +
      btn('tidy', ICON.tidy, t('Tidy up (T: selection, Shift+T: whole board)')) +
      btn('links', ICON.link, t('Show links between notes (L)'), 'on') +
      btn('help', ICON.help, t('Keyboard shortcuts (?)')),
  );
  const zoom = tools.querySelector<HTMLElement>('.cv-zoom')!;
  const selbar = el(
    'div',
    'cv-ui cv-selbar hidden',
    '<span class="cnt"></span><span class="cv-fchips"></span>' +
      btn('sel-open', ICON.open, t('Preview and open (Enter)')) +
      btn('fit-sel', ICON.fit, t('Focus the selection (Shift+2)')) +
      '<span class="cv-sep"></span>' +
      btn('al-l', ICON.alL, t('Align left (Alt+A)')) +
      btn('al-c', ICON.alC, t('Align horizontal centers (Alt+H)')) +
      btn('al-r', ICON.alR, t('Align right (Alt+D)')) +
      btn('al-t', ICON.alT, t('Align top (Alt+W)')) +
      btn('al-m', ICON.alM, t('Align vertical centers (Alt+V)')) +
      btn('al-b', ICON.alB, t('Align bottom (Alt+S)')) +
      '<span class="cv-sep"></span>' +
      btn('dis-h', ICON.disH, t('Distribute horizontally (Alt+Shift+H)')) +
      btn('dis-v', ICON.disV, t('Distribute vertically (Alt+Shift+V)')) +
      '<span class="cv-sep"></span>' +
      btn('tidy', ICON.tidy, t('Tidy into a grid (T)')),
  );
  const toast = el('div', 'cv-ui cv-toast', '<span class="msg"></span>');
  toast.setAttribute('role', 'status');
  toast.setAttribute('aria-live', 'polite');
  const help = el('div', 'cv-ui cv-help hidden', helpHtml());
  help.setAttribute('role', 'dialog');
  help.setAttribute('aria-label', t('Canvas keyboard shortcuts'));
  const scrim = el('div', 'cv-scrim hidden');
  root.append(tools, selbar, toast, scrim, help);
  return { tools, zoom, selbar, toast, help, scrim };
}

function helpHtml(): string {
  const k = (s: string): string =>
    s
      .split(' ')
      .map((x) => `<kbd>${esc(x)}</kbd>`)
      .join('');
  const rows: [string, string][] = [
    [t('Pan'), 'Space+drag'],
    [t('Pan (mouse)'), t('Middle-drag')],
    [t('Zoom at cursor'), 'Ctrl+wheel'],
    [t('Zoom in / out'), '+ -'],
    [t('Zoom to fit'), 'Shift+1'],
    [t('Zoom to selection'), 'Shift+2'],
    [t('Zoom to 100%'), 'Shift+0'],
    [t('Select / Hand tool'), 'V H'],
    [t('Add to selection'), 'Shift+click'],
    [t('Select all'), 'Ctrl+A'],
    [t('Preview note'), 'Enter'],
    [t('Open note'), 'O'],
    [t('Rename'), 'F2'],
    [t('Nudge'), t('Arrows')],
    [t('Align left / right'), 'Alt+A Alt+D'],
    [t('Align top / bottom'), 'Alt+W Alt+S'],
    [t('Align centers'), 'Alt+H Alt+V'],
    [t('Distribute'), 'Alt+Shift+H/V'],
    [t('Tidy selection'), 'T'],
    [t('Tidy whole board'), 'Shift+T'],
    [t('Wikilinks'), 'L'],
    [t('Minimap'), 'M'],
    [t('Undo last move'), 'Ctrl+Z'],
    [t('Clear / close'), 'Esc'],
  ];
  return `${btn('help', ICON.close, t('Close'), 'cv-hx')}<h3>${t('Canvas shortcuts')}</h3>
  <p>${t('Drag a card into another folder frame to move the note on disk. Drag a frame by its name to rearrange the board; drop it onto another frame to move the whole folder there. Double-click a title to rename. On touch: drag to pan, pinch to zoom, long-press a card to move it, tap to preview.')}</p>
  <div class="cols">${rows.map(([a, b]) => `<div class="row"><span>${esc(a)}</span><span>${k(b)}</span></div>`).join('')}</div>`;
}

/** Undo-able notification in the app's notification stack, one at a time for the board. */
export class Toast {
  constructor(private node: HTMLElement) {}

  show(msg: string, opts: { undo?: () => void; err?: boolean; ms?: number } = {}): void {
    this.node.classList.remove('show');
    const undo = opts.undo;
    notify(
      msg,
      opts.err ? 'err' : 'info',
      opts.ms ?? (undo ? 7000 : 3600),
      undo ? { label: t('Undo'), icon: ICON.undo, run: () => undo() } : undefined,
      { group: 'canvas' },
    );
  }

  hide(): void {
    dismissGroup('canvas');
  }
}
