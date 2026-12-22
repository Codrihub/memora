// A colour wheel: hue around the circle, strength from its centre, a slider for lightness and the
// hex code. Works with a mouse, a finger and the arrow keys.

import { t } from '../i18n';
import { attr, el, useStyles } from '../dom';

const CSS = `
.cw{display:grid;grid-template-columns:128px minmax(0,1fr);gap:18px;align-items:center}
.cw-disc{position:relative;width:128px;height:128px;border-radius:50%;cursor:crosshair;touch-action:none;
  background:radial-gradient(circle closest-side,hsl(0 0% var(--l)),transparent),conic-gradient(from 90deg,hsl(0 100% var(--l)),hsl(60 100% var(--l)),hsl(120 100% var(--l)),hsl(180 100% var(--l)),hsl(240 100% var(--l)),hsl(300 100% var(--l)),hsl(360 100% var(--l)))}
.cw-knob{position:absolute;width:20px;height:20px;margin:-10px 0 0 -10px;box-sizing:border-box;border:3px solid #fff;border-radius:50%;background:var(--c);outline:1px solid rgba(15,23,42,.35);pointer-events:none}
.cw-disc:focus-visible{outline:2px solid var(--accent);outline-offset:3px;box-shadow:none;border-radius:50%}
.cw label{display:block;font-size:12.5px;color:var(--muted)}
.cw input[type=range]{display:block;appearance:none;-webkit-appearance:none;width:100%;height:14px;margin:9px 0 14px;border-radius:9px;outline-offset:3px;
  background:linear-gradient(90deg,#000,hsl(var(--h) var(--s) 50%),#fff)}
.cw input[type=range]::-webkit-slider-thumb{appearance:none;-webkit-appearance:none;width:22px;height:22px;border:3px solid #fff;border-radius:50%;background:var(--c);outline:1px solid rgba(15,23,42,.35)}
.cw input[type=range]::-moz-range-thumb{width:16px;height:16px;border:3px solid #fff;border-radius:50%;background:var(--c);outline:1px solid rgba(15,23,42,.35)}
.cw-hex{display:flex;align-items:center;gap:9px;height:38px;padding:0 11px;border:1px solid var(--line-strong);border-radius:10px}
.cw-hex i{flex:none;width:18px;height:18px;border-radius:50%;background:var(--c)}
.cw-hex input{width:100%;min-width:0;border:0;outline:0;background:none;color:var(--fg);font:600 13.5px var(--mono)}
.cw-hex:focus-within{border-color:var(--accent)}
.cw-hex.bad{border-color:var(--danger)}
@media (max-width:760px){.cw-hex{height:44px}.cw-hex input{font-size:16px}}
`;

type HSL = [h: number, s: number, l: number];

export function hexToHsl(hex: string): HSL {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  const d = max - min;
  if (!d) return [0, 0, l * 100];
  const h = max === r ? ((g - b) / d + 6) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [h * 60, (d / (1 - Math.abs(2 * l - 1))) * 100, l * 100];
}

export function hslToHex([h, s, l]: HSL): string {
  const a = (s / 100) * Math.min(l / 100, 1 - l / 100);
  const part = (n: number): string => {
    const k = (n + h / 30) % 12;
    const v = l / 100 - a * Math.max(-1, Math.min(k - 3, 9 - k, 1));
    return Math.round(v * 255).toString(16).padStart(2, '0');
  };
  return '#' + part(0) + part(8) + part(4);
}

/** A wheel showing `value` ("#rrggbb"); `changed` runs on every move. */
export function colorWheel(value: string, changed: (hex: string) => void): HTMLElement {
  useStyles('color-wheel', CSS);
  const root = el('div', 'cw');
  root.innerHTML = `<div class="cw-disc" tabindex="0" role="application" aria-label="${attr(t('Pick any color'))}"><span class="cw-knob"></span></div>
    <div><label>${t('Lightness')}<input type="range" min="4" max="97" step="1"></label>
    <div class="cw-hex"><i></i><input type="text" maxlength="7" spellcheck="false" aria-label="${attr(t('Hex color'))}"></div></div>`;
  const disc = root.querySelector<HTMLElement>('.cw-disc')!;
  const knob = root.querySelector<HTMLElement>('.cw-knob')!;
  const light = root.querySelector<HTMLInputElement>('input[type=range]')!;
  const hex = root.querySelector<HTMLInputElement>('.cw-hex input')!;
  let hsl = hexToHsl(value);

  const paint = (): string => {
    const [h, s, l] = hsl;
    const code = hslToHex(hsl);
    const turn = (h / 180) * Math.PI;
    knob.style.left = 50 + (Math.cos(turn) * s) / 2 + '%';
    knob.style.top = 50 + (Math.sin(turn) * s) / 2 + '%';
    light.value = String(Math.round(l));
    for (const [k, v] of [['--c', code], ['--h', String(h)], ['--s', s + '%'], ['--l', l + '%']]) root.style.setProperty(k, v);
    return code;
  };
  const move = (next: HSL): void => {
    hsl = next;
    const code = paint();
    hex.value = code;
    hex.parentElement!.classList.remove('bad');
    changed(code);
  };
  const point = (e: PointerEvent): void => {
    const r = disc.getBoundingClientRect();
    const x = (e.clientX - r.left) / r.width - 0.5;
    const y = (e.clientY - r.top) / r.height - 0.5;
    move([((Math.atan2(y, x) * 180) / Math.PI + 360) % 360, Math.min(100, Math.hypot(x, y) * 200), hsl[2]]);
  };
  disc.onpointerdown = (e) => {
    disc.setPointerCapture(e.pointerId);
    point(e);
  };
  disc.onpointermove = (e) => {
    if (disc.hasPointerCapture(e.pointerId)) point(e);
  };
  disc.onkeydown = (e) => {
    const [h, s, l] = hsl;
    const step: Record<string, HSL> = {
      ArrowRight: [(h + 5) % 360, s, l],
      ArrowLeft: [(h + 355) % 360, s, l],
      ArrowUp: [h, Math.min(100, s + 5), l],
      ArrowDown: [h, Math.max(0, s - 5), l],
    };
    if (!step[e.key]) return;
    e.preventDefault();
    move(step[e.key]);
  };
  light.oninput = () => move([hsl[0], hsl[1], Number(light.value)]);
  hex.oninput = () => {
    const v = '#' + hex.value.trim().replace(/^#/, '').toLowerCase();
    const ok = /^#[0-9a-f]{6}$/.test(v);
    hex.parentElement!.classList.toggle('bad', !ok);
    if (!ok) return;
    hsl = hexToHsl(v);
    paint();
    changed(v);
  };
  hex.value = value;
  paint();
  return root;
}
