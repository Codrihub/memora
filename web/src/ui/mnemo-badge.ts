// Mnemo's badge: the one drawing of its sign on its colours, wherever Mnemo stands for itself among
// agents, in lists, in chats and in settings. Its sign has a class of its own, so no rule a page has
// for icons ever recolours or resizes it.

import { faceHTML, type Mood } from '../assistant/mascot';
import { iconPaths } from './icons';

interface BadgeOptions {
  /** More classes, for where it stands. */
  cls?: string;
  /** The mascot at work instead of the sign. */
  mood?: Mood;
  /** The mascot at rest. */
  rest?: boolean;
}

/** `size` in px; without it the class says how large (`--s`). */
export function mnemoBadge(size: number | null, o: BadgeOptions = {}): string {
  const inside = o.mood || o.rest ? faceHTML(o.mood ?? '', o.rest) : `<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false">${iconPaths('mnemo')}</svg>`;
  return `<span class="mn-badge${o.cls ? ' ' + o.cls : ''}" aria-hidden="true"${size ? ` style="--s:${size}px"` : ''}><span class="mn-badge-g${o.mood || o.rest ? ' face' : ''}">${inside}</span></span>`;
}

export const MNEMO_BADGE_CSS = `
.mn-badge,:root[data-theme=light] .mn-badge{position:relative;display:inline-grid;place-items:center;flex:none;width:var(--s,32px);height:var(--s,32px);border-radius:28%;
  color:#fff;background:linear-gradient(145deg,#5eead4 0%,#14b8a6 32%,#4f46e5 100%);box-shadow:none}
/* Dark: flat, as every button of the brand there; the large one that greets keeps its colours. */
:root:not([data-theme=light]) .mn-badge:not(.xl){color:var(--on-primary);background:var(--primary)}
.mn-badge>.mn-badge-g{display:grid;place-items:center;width:62%;height:62%;margin:0;color:inherit}
.mn-badge>.mn-badge-g.face{width:68%;height:68%}
.mn-badge>.mn-badge-g>svg{display:block;width:100%;height:100%;margin:0;fill:none;stroke:currentColor;stroke-width:2.1;stroke-linecap:round;stroke-linejoin:round}
`;
