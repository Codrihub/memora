// The cover on top of a note: a drawn scene, a plain colour or a picture, and the panel that picks one.

import { BACKDROPS, mountBackdrop, paintSwatch, SCENE_CSS } from '../assistant/backdrops';
import { attr, el, esc, useStyles } from '../dom';
import { t } from '../i18n';
import { colorWheel } from '../ui/color-wheel';
import { parseCover, type Cover } from './cover-model';
import { I } from './icons';
import { IMAGE_ACCEPT, noteImages, uploadImage } from './images';
import { openPanel } from './panel';
import { baseName, dirOf } from './store';
import { undoToast } from './ui';

const SCENES = BACKDROPS.filter((b) => b.id !== 'plain');
const SCENE_IDS = SCENES.map((s) => s.id);
const PLAIN = ['#dfe5ec', '#cfe3df', '#d8e4cf', '#f0e6cd', '#f3dccb', '#f1d5d8', '#ddd7ee', '#334155'];

const CSS = `
.vx-cover{position:relative;height:var(--cover-h);margin:calc(-1*var(--vx-pt)) calc(-1*var(--vx-px)) 0;overflow:hidden;border-radius:13px 13px 0 0;background:var(--bg)}
.vx-cover img{display:block;width:100%;height:100%;object-fit:cover}
.vx-cover-b{position:absolute;z-index:2;inset-inline-end:16px;top:calc(var(--cover-h) - 52px);display:inline-flex;align-items:center;gap:7px;height:36px;padding:0 14px;border:0;border-radius:99px;
  background:var(--paper);color:var(--fg);font:inherit;font-size:13px;font-weight:600;cursor:pointer;transition:opacity .15s}
.vx-cover-b .vx-i{width:15px;height:15px}
.vx-cover-b:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
/* The icon sits on the edge of the cover, in line with the text. */
.vx-note-icon{position:absolute;z-index:1;top:calc(var(--cover-h) - var(--icon)/2);inset-inline-start:calc(var(--vx-px) - 6px);box-sizing:border-box;display:grid;place-items:center;width:var(--icon);height:var(--icon);
  border:6px solid var(--paper);border-radius:28%;background:color-mix(in srgb,var(--fg) 7%,var(--paper));color:var(--fg)}
.vx-note-icon .vx-i{width:41%;height:41%;stroke-width:1.5}
.vx-note-icon .vx-emoji{font-size:calc(var(--icon)*.4);line-height:1}
.has-cover .vx-doc-head{padding-top:calc(var(--icon)/2 + 24px)}
.vx-paper:not(.has-cover) .vx-cover-b{position:static;margin:0 0 10px;margin-inline-start:-12px;padding:0 12px;background:none;color:var(--muted);font-weight:550}
.vx-paper:not(.has-cover) .vx-cover-b:hover{background:var(--hover);color:var(--fg)}
.vx-page:not(.editing) .vx-paper:not(.has-cover) .vx-cover-b{display:none}
/* Reading: the button waits for the mouse; touch screens have it in the note's menu. */
.vx-page:not(.editing) .vx-cover-b{opacity:0}
.vx-page .vx-paper:hover .vx-cover-b,.vx-page .vx-cover-b:is(:focus-visible,[aria-expanded=true]){opacity:1}
@media (hover:none){.vx-page:not(.editing) .vx-cover-b{display:none}}
.vx-pop.vx-pop-cover .vx-pop-card{width:432px;max-height:min(680px,calc(100dvh - 24px))}
.cvp{padding:2px 16px 16px}
.cvp h4{margin:14px 0 8px;font-size:12.5px;font-weight:600;color:var(--muted)}
.cvp h4:first-child{margin-top:2px}
.cvp-g{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:10px 8px}
.cvp button{font:inherit;color:inherit;cursor:pointer}
.cvp-s{display:grid;gap:5px;min-width:0;padding:0;border:0;background:none;font-size:12px;text-align:center}
.cvp-s i{display:block;height:56px;border:1px solid var(--line);border-radius:10px;overflow:hidden}
.cvp-s :is(canvas,img){display:block;image-rendering:pixelated}
.cvp-s img{width:100%;height:100%;object-fit:cover;image-rendering:auto}
.cvp-s[aria-checked=true]{font-weight:600}
.cvp-s[aria-checked=true] i,.cvp-c[aria-checked=true]{outline:2px solid var(--accent);outline-offset:2px}
.cvp-r{display:flex;flex-wrap:wrap;gap:9px}
.cvp-c{width:34px;height:34px;padding:0;border:1px solid var(--line-strong);border-radius:50%;background:var(--c)}
.cvp-c.any{border:0;background:conic-gradient(#ff5a5a,#ffd84d,#7be36b,#4fdbe3,#5a7bff,#d463ff,#ff5a5a)}
.cvp .cw{margin-top:14px;padding:14px;border:1px solid var(--line);border-radius:14px}
.cvp-o{display:grid;grid-template-columns:1fr 1fr;gap:8px}
.cvp-o>button,.cvp-none{display:flex;align-items:center;justify-content:center;gap:8px;height:42px;padding:0 12px;border:1px solid var(--line-strong);border-radius:11px;background:none;font-size:13.5px;font-weight:550}
.cvp-o .vx-i{width:16px;height:16px;color:var(--muted)}
.cvp-none{width:100%;margin-top:10px;border-color:transparent;color:var(--muted)}
:is(.cvp-o>button,.cvp-none):hover{background:var(--hover);color:var(--fg)}
.cvp button:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.cvp .cvp-s:focus-visible{outline:0}
.cvp-s:focus-visible i{outline:2px solid var(--fg);outline-offset:2px}
.cvp-pics{margin-top:12px}
.cvp-empty{margin:12px 0 0;font-size:13px;color:var(--muted)}
@media (max-width:760px){
  .cvp{padding-bottom:calc(16px + var(--safe-b))}
  .cvp-r{display:grid;grid-template-columns:repeat(9,minmax(0,1fr));gap:7px}
  .cvp-c{width:auto;height:auto;aspect-ratio:1}
  .cvp-o>button,.cvp-none{height:46px}
}
`;

const coverOf = (value: string, folder: string): Cover | null => parseCover(value, SCENE_IDS, folder);

function coverEl(cover: Cover): HTMLElement {
  const box = el('div', 'vx-cover');
  box.setAttribute('aria-hidden', 'true');
  if (cover.kind === 'color') box.style.background = cover.hex;
  else if (cover.kind === 'scene') mountBackdrop(box)(cover.id);
  else {
    const img = new Image();
    img.alt = '';
    img.decoding = 'async';
    img.src = cover.src;
    box.append(img);
  }
  return box;
}

export interface CoverSpot {
  /** Open the picker under `anchor` (its own button when left out). */
  choose: (anchor?: HTMLElement) => void;
}

/**
 * The top of a note's page: its cover, the icon on the cover's edge and the button that changes it.
 * `value` is what the frontmatter says; `save` gets a new one once the picker closes.
 */
export function mountCover(paper: HTMLElement, head: HTMLElement, opts: { path: string; icon: string; value: string; save: ((value: string) => void) | null }): CoverSpot {
  useStyles('vx-cover-css', CSS + SCENE_CSS);
  const icon = el('span', 'vx-note-icon', opts.icon);
  icon.setAttribute('aria-hidden', 'true');
  const button = el('button', 'vx-cover-b') as HTMLButtonElement;
  button.type = 'button';
  button.setAttribute('aria-haspopup', 'dialog');
  button.setAttribute('aria-expanded', 'false');
  let value = opts.value;

  const paint = (): void => {
    const cover = coverOf(value, dirOf(opts.path));
    paper.querySelector(':scope>.vx-cover')?.remove();
    paper.classList.toggle('has-cover', !!cover);
    if (cover) paper.prepend(coverEl(cover), icon);
    else icon.remove();
    button.innerHTML = `${I.image}<span>${cover ? t('Change cover') : t('Add a cover')}</span>`;
  };
  const choose = (anchor: HTMLElement = button): void => {
    openCoverPicker(anchor, opts.path, value, (next) => {
      value = next;
      paint();
    }).addEventListener('panelclose', () => {
      if (value === opts.value) return;
      opts.value = value;
      opts.save?.(value);
    });
  };
  if (opts.save) {
    button.onclick = () => choose();
    head.prepend(button);
  }
  paint();
  return { choose };
}

/**
 * Pick a cover for the note at `path`. `value` is what its frontmatter says now; `pick` gets the new
 * value ('' for none), again for every change while the panel is open. Returns the panel's body.
 */
function openCoverPicker(anchor: HTMLElement, path: string, value: string, pick: (value: string) => void): HTMLElement {
  const folder = dirOf(path);
  let now = coverOf(value, folder);
  const body = el('div', 'cvp');
  const isScene = (id: string): boolean => now?.kind === 'scene' && now.id === id;
  const isColor = (hex: string): boolean => now?.kind === 'color' && now.hex === hex;
  body.innerHTML = `<h4>${t('Scenes')}</h4><div class="cvp-g" role="radiogroup" aria-label="${attr(t('Scenes'))}">${SCENES.map(
    (s) => `<button type="button" class="cvp-s" role="radio" data-v="${s.id}"><i><canvas></canvas></i>${esc(s.label)}</button>`,
  ).join('')}</div>
    <h4>${t('Plain colour')}</h4><div class="cvp-r" role="radiogroup" aria-label="${attr(t('Plain colour'))}">${PLAIN.map(
      (c) => `<button type="button" class="cvp-c" role="radio" data-v="${c}" style="--c:${c}" aria-label="${c}"></button>`,
    ).join('')}<button type="button" class="cvp-c any" role="radio" data-any title="${attr(t('Any color'))}" aria-label="${attr(t('Any color'))}"></button></div><div data-wheel></div>
    <h4>${t('Your own')}</h4><div class="cvp-o"><button type="button" data-up>${I.image}<span>${t('Upload a picture')}</span></button><button type="button" data-folder>${I.folder}<span>${t('From this folder')}</span></button></div>
    <div data-pics></div><button type="button" class="cvp-none">${t('No cover')}</button>
    <input type="file" accept="${IMAGE_ACCEPT}" hidden>`;
  const wheel = body.querySelector<HTMLElement>('[data-wheel]')!;
  const pics = body.querySelector<HTMLElement>('[data-pics]')!;
  const file = body.querySelector<HTMLInputElement>('input[type=file]')!;

  const mark = (): void => {
    body.querySelectorAll<HTMLElement>('[data-v]').forEach((b) => b.setAttribute('aria-checked', String(isScene(b.dataset.v!) || isColor(b.dataset.v!) || b.dataset.v === value)));
    body.querySelector('[data-any]')!.setAttribute('aria-checked', String(now?.kind === 'color' && !PLAIN.includes(now.hex)));
    body.querySelector<HTMLElement>('.cvp-none')!.hidden = !now;
  };
  const choose = (v: string): void => {
    value = v;
    now = coverOf(v, folder);
    mark();
    pick(v);
  };
  const failed = (e: unknown): void => undoToast(t('Could not use that picture: {error}', { error: (e as Error).message }), null, 'err');
  const showWheel = (): void => {
    if (!wheel.firstChild) wheel.append(colorWheel(now?.kind === 'color' ? now.hex : '#f0b48c', choose));
    wheel.scrollIntoView({ block: 'nearest' });
  };
  const showFolder = async (): Promise<void> => {
    const { images, folder_images } = await noteImages(path);
    const all = [...new Map([...images, ...folder_images].map((x) => [x.path, x])).values()];
    pics.innerHTML = all.length
      ? `<div class="cvp-g cvp-pics">${all
          .map((x) => `<button type="button" class="cvp-s" data-v="${attr(x.name)}" title="${attr(x.name)}" aria-label="${attr(x.name)}"><i><img loading="lazy" alt="" src="${attr(x.url)}"></i></button>`)
          .join('')}</div>`
      : `<p class="cvp-empty">${t('This folder has no images yet.')}</p>`;
    mark();
  };

  body.onclick = (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('button');
    if (!b) return;
    if (b.dataset.v) choose(b.dataset.v);
    else if ('any' in b.dataset) {
      showWheel();
      if (now?.kind !== 'color') choose('#f0b48c');
    } else if ('up' in b.dataset) file.click();
    else if ('folder' in b.dataset) showFolder().catch(failed);
    else if (b.classList.contains('cvp-none')) choose('');
  };
  file.onchange = () => {
    const f = file.files?.[0];
    if (f) uploadImage(path, f).then((r) => choose(baseName(r.path)), failed);
  };
  mark();
  openPanel(anchor, t('Cover'), body, 'vx-pop-cover');
  if (now?.kind === 'color' && !PLAIN.includes(now.hex)) showWheel();
  requestAnimationFrame(() => body.querySelectorAll<HTMLCanvasElement>('.cvp-g canvas').forEach((c) => paintSwatch(c, c.closest<HTMLElement>('[data-v]')!.dataset.v!)));
  return body;
}
