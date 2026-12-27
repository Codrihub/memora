// Chat backgrounds: small pixel-art landscapes, day in light mode and night in dark mode.
// Each is painted on a coarse grid (three screen pixels a dot) with dithered skies. The scenery
// is painted once per size and theme; water, clouds, rain and lights are redrawn a few times a
// second, and stand still for reduced motion.

import { t } from '../i18n';
import { fbm, noise } from '../ui/noise';

/** Colours as #rrggbb; a list is a ramp from its first tone to its last. */
type Palette = Record<string, string[]>;
type Inks = Record<string, number[]>;

/** The grid a scene paints on. */
interface Field {
  w: number;
  h: number;
  /** Size of the scenery in dots, so it keeps its shape on wide and tall screens. */
  k: number;
  px: Uint32Array;
  ink: Inks;
  dark: boolean;
}

interface Scene {
  id: string;
  label: string;
  /** Shown as characters instead of dots. */
  ascii?: boolean;
  light: Palette;
  dark: Palette;
  still: (f: Field) => void;
  /** Paints over a copy of the still picture; `base` is that picture. */
  live: (f: Field, time: number, base: Uint32Array) => void;
}

const DOT = 3;
const FPS = 8;
const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5].map((v) => (v + 0.5) / 16);
const CHARS = " .:-=+*coaO#%@";

const gate = (x: number, y: number): number => BAYER[(y & 3) * 4 + (x & 3)];
const clamp = (v: number): number => Math.max(0, Math.min(1, v));

/** #rrggbb as one canvas pixel. */
const pixel = (hex: string): number => {
  const v = parseInt(hex.slice(1), 16);
  return ((255 << 24) | ((v & 255) << 16) | (v & 0xff00) | (v >> 16)) >>> 0;
};

/** A steady pseudo-random number in 0..1 for a pair of numbers. */
const pick = (a: number, b: number): number => {
  const v = Math.sin(a * 127.1 + b * 311.7) * 43758.5453;
  return v - Math.floor(v);
};

/** The tone at `v` of a ramp, dithered between neighbours. */
function tone(ramp: number[], v: number, x: number, y: number): number {
  const at = clamp(v) * (ramp.length - 1);
  const i = Math.floor(at);
  return ramp[Math.min(ramp.length - 1, i + (at - i > gate(x, y) ? 1 : 0))];
}

function dot(f: Field, x: number, y: number, color: number): void {
  const cx = Math.round(x);
  const cy = Math.round(y);
  if (cx >= 0 && cy >= 0 && cx < f.w && cy < f.h) f.px[cy * f.w + cx] = color;
}

function box(f: Field, x: number, y: number, w: number, h: number, color: number): void {
  for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) dot(f, x + i, y + j, color);
}

/** Paint a small picture written as rows of text: `#` is `color`, `o` is `lit`. */
function sprite(f: Field, x: number, y: number, rows: string[], color: number, lit = color): void {
  rows.forEach((row, j) => [...row].forEach((c, i) => c !== ' ' && dot(f, x + i, y + j, c === 'o' ? lit : color)));
}

// ---- shared scenery: heights are shares of `k`, measured up from the bottom ----

const rowAt = (f: Field, height: number): number => Math.round(f.h - height * f.k);
const across = (f: Field, x: number): number => (x - f.w / 2) / f.k;

function sky(f: Field, bottom: number): void {
  const end = rowAt(f, bottom);
  const from = Math.max(0, end - f.k * 0.75);
  for (let y = 0; y < Math.min(f.h, end + 1); y++) for (let x = 0; x < f.w; x++) f.px[y * f.w + x] = tone(f.ink.sky, (y - from) / (end - from), x, y);
}

/** Sun or moon at a share of the width; the moon has craters and a shaded side. */
function orb(f: Field, at: number, height: number, size: number): void {
  const cx = Math.round(f.w * at);
  // On tall screens the heading sits mid-sky, so a high sun or moon moves up above it.
  const cy = height > 0.7 && f.h > f.w ? Math.round(f.h * 0.17) : rowAt(f, height);
  // Short covers and small previews still get a round one.
  const r = Math.max(5, size * f.k);
  for (let y = -Math.ceil(r); y <= r; y++) {
    for (let x = -Math.ceil(r); x <= r; x++) {
      const d = Math.hypot(x, y) / r;
      if (d > 1) continue;
      const shade = f.dark ? 0.15 + (x - y * 0.4) / r / 2.4 + (noise(x * 0.4 + 9, y * 0.4) > 0.66 ? 0.4 : 0) : (y / r + 1) * 0.45;
      dot(f, cx + x, cy + y, tone(f.ink.orb, shade, x + 64, y + 64));
    }
  }
}

function stars(f: Field, bottom: number, time: number): void {
  if (!f.dark) return;
  const end = rowAt(f, bottom);
  for (let i = 0; i < (f.w * end) / 420; i++) {
    const x = Math.floor(pick(i, 1) * f.w);
    const y = Math.floor(pick(i, 2) ** 1.4 * end);
    const glow = Math.sin(time * (0.6 + pick(i, 3)) + i * 2.4);
    if (glow < -0.5 || !f.ink.sky.includes(f.px[y * f.w + x])) continue;
    dot(f, x, y, f.ink.star[glow > 0.3 ? 1 : 0]);
    if (i % 11 === 0 && glow > 0.7) for (const [dx, dy] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) dot(f, x + dx, y + dy, f.ink.star[0]);
  }
}

/** Flat-bottomed clouds drifting over the open sky. */
function clouds(f: Field, low: number, high: number, time: number, much = 0.5): void {
  const top = Math.max(0, rowAt(f, high));
  const end = rowAt(f, low);
  for (let y = top; y < end; y++) {
    const v = (y - top) / (end - top);
    for (let x = 0; x < f.w; x++) {
      const u = across(f, x) * 5 + time * 0.02;
      const puff = fbm(u + 20, v * 4 + 3) - (1 - much) - (2 * v - 1) ** 4 * 0.4 - Math.abs(v - 0.5) * 0.2;
      if (puff < 0.02 || !f.ink.sky.includes(f.px[y * f.w + x])) continue;
      f.px[y * f.w + x] = tone(f.ink.cloud, puff * 6, x, y);
    }
  }
}

/** Jagged heights in 0..1. */
const crags = (u: number, seed: number): number => {
  const fold = (v: number): number => 1 - Math.abs(2 * v - 1);
  return fold(noise(u, seed)) * 0.62 + fold(noise(u * 2.3, seed + 5)) * 0.27 + fold(noise(u * 5.7, seed + 9)) * 0.11;
};

/** A mountain range, lit from the right, with snow above `snow` (a share of its height). */
function range(f: Field, base: number, rise: number, freq: number, seed: number, rock: number[], snow = 2): void {
  const heightAt = (x: number): number => base + rise * crags(across(f, x) * freq + seed, seed);
  for (let x = 0; x < f.w; x++) {
    const height = heightAt(x);
    const slope = (heightAt(x + 2) - heightAt(x - 2)) * f.k;
    const top = rowAt(f, height);
    for (let y = Math.max(0, top); y < f.h; y++) {
      const d = (y - top) / f.k;
      const rough = noise(x * 0.16 + d * f.k * (slope > 0 ? 0.12 : -0.12), y * 0.07 + seed);
      const shade = clamp(0.5 - slope * 0.22) * 0.6 + rough * 0.5;
      const white = height - d - base > rise * (snow + (rough - 0.5) * 0.35);
      f.px[y * f.w + x] = white ? tone(f.ink.snow, shade, x, y) : tone(rock, shade, x, y);
    }
  }
}

/** A conifer standing on row `foot`. */
function pine(f: Field, x: number, foot: number, tall: number, ink: number[]): void {
  for (let r = 0; r < tall; r++) {
    const down = r / tall;
    // Branches come in tiers: wide at the end of each, narrow at the start of the next.
    const half = down * tall * 0.26 * (0.62 + 0.38 * ((down * 6) % 1)) + (pick(r, x) - 0.5) * 1.2;
    for (let i = -Math.round(half); i <= half; i++) dot(f, x + i, foot - tall + r, tone(ink, 0.25 + (i / (half + 1)) * 0.45 + pick(i, r) * 0.25, x + i + 64, r));
  }
  box(f, x, foot, 1, 2, ink[0]);
}

function forest(f: Field, base: number, wave: number, tall: number, seed: number, ink: number[]): void {
  const gap = Math.max(2, tall * f.k * 0.26);
  const ground = (x: number): number => rowAt(f, base + wave * (noise(across(f, x) * 2.4 + seed, seed) - 0.5));
  for (let x = 0; x < f.w; x++) for (let y = Math.max(0, ground(x)); y < f.h; y++) f.px[y * f.w + x] = ink[0];
  for (let i = -1; i * gap < f.w + gap; i++) {
    const x = Math.round((i + pick(i, seed)) * gap);
    pine(f, x, ground(x) + 1, Math.round(tall * f.k * (0.6 + pick(i, seed + 3) * 0.6)), ink);
  }
}

/** Still water under row `line`: the picture above it, upside down and rippling. */
function lake(f: Field, line: number, time: number, base: Uint32Array): void {
  for (let y = line; y < f.h; y++) {
    const d = y - line;
    const from = line - 1 - Math.round(d * 1.15);
    const sway = Math.round(Math.sin(d * 0.9 + time * 1.6) * (0.4 + d * 0.045) + Math.sin(d * 0.31 - time) * 0.8);
    for (let x = 0; x < f.w; x++) {
      const sx = Math.max(0, Math.min(f.w - 1, x + sway));
      const seen = from >= 0 ? base[from * f.w + sx] : f.ink.sky[0];
      const glint = noise(x * 0.07 + time * 0.25, y * 0.9) > 0.8 - d * 0.0006;
      f.px[y * f.w + x] = glint ? f.ink.water[2] : gate(x, y) < 0.34 + (d / (f.h - line)) * 0.3 ? tone(f.ink.water, d / (f.h - line) / 2, x, y) : seen;
    }
  }
}

// ---- scenes ----

const LAKE = 0.17;

function drawAlps(f: Field): void {
  sky(f, 0.2);
  orb(f, 0.82, 0.74, 0.055);
  range(f, 0.2, 0.36, 2.1, 3, f.ink.far, 0.52);
  range(f, 0.15, 0.24, 2.9, 11, f.ink.mid, 0.74);
  forest(f, LAKE + 0.015, 0.03, 0.055, 6, f.ink.pine);
}

function liveAlps(f: Field, time: number, base: Uint32Array): void {
  stars(f, 0.4, time);
  clouds(f, 0.46, 0.74, time, f.dark ? 0.4 : 0.52);
  lake(f, rowAt(f, LAKE), time, base);
  // Tall pines on the near shore frame the view.
  for (const [at, tall] of [[0.02, 0.42], [0.075, 0.3], [0.13, 0.2], [0.985, 0.36], [0.93, 0.24]]) pine(f, Math.round(f.w * at), f.h, Math.round(tall * f.k), f.ink.shore);
}

const SEA = 0.4;
const SUN = 0.8;

function drawSea(f: Field): void {
  sky(f, SEA);
  orb(f, SUN, SEA + 0.12, 0.085);
  range(f, SEA - 0.02, 0.09, 1.3, 21, f.ink.isle);
}

function liveSea(f: Field, time: number): void {
  stars(f, SEA + 0.05, time);
  clouds(f, SEA + 0.1, SEA + 0.42, time * 1.4, f.dark ? 0.44 : 0.55);
  const line = rowAt(f, SEA);
  const sun = f.w * SUN;
  for (let y = line; y < f.h; y++) {
    const near = (y - line) / (f.h - line);
    const step = 0.19 - near * 0.145;
    for (let x = 0; x < f.w; x++) {
      const swell = noise(x * step + time * (0.35 + near * 0.5) + Math.sin(y * 0.6) * 0.8, y * (0.75 - near * 0.5) - time * 0.35);
      const path = Math.abs(x - sun + Math.sin(y * 0.8 + time * 2) * 1.5) < f.k * (0.05 + near * 0.09) * (0.5 + swell);
      let color = tone(f.ink.water, near * 0.75 + (swell - 0.5) * 0.5, x, y);
      if (swell > 0.79) color = f.ink.foam[0];
      if (path && swell > 0.42) color = tone(f.ink.orb, 0.2 + near * 0.6, x, y);
      f.px[y * f.w + x] = color;
    }
  }
  const x = ((time * 1.1 + f.w * 0.3) % (f.w + 40)) - 20;
  const y = rowAt(f, SEA - 0.075) + Math.round(Math.sin(time * 1.3) * 0.7);
  sprite(f, x, y - 12, ['     #      ', '     #o     ', '    o#oo    ', '    o#ooo   ', '   oo#oooo  ', '   oo#ooooo ', '  ooo#oooooo', '     #      ', '############', ' ########## ', '  ########  '], f.ink.boat[0], f.ink.boat[1]);
}

/** The buildings of row `n`: calls `each` with left edge, width, roof row and number. */
function towers(f: Field, n: number, each: (x: number, w: number, top: number, i: number) => void): void {
  const unit = f.k / 100;
  let x = -pick(n, 5) * 8 * unit;
  for (let i = 0; x < f.w; i++) {
    const w = Math.round((9 + pick(i, n + 11) * 9 + n * 2) * unit);
    const height = [0.3, 0.2, 0.08][n] + pick(i, n + 23) ** 1.6 * [0.34, 0.26, 0.2][n];
    each(Math.round(x), w, rowAt(f, height), i);
    x += w + Math.round(pick(i, n + 31) * [0, 2, 7][n] * unit);
  }
}

function drawCity(f: Field): void {
  sky(f, 0.12);
  orb(f, 0.17, 0.78, 0.06);
  [f.ink.far, f.ink.mid, f.ink.near].forEach((ink, n) => {
    towers(f, n, (x, w, top, i) => {
      const lit = Math.max(1, Math.round(w * 0.22));
      for (let y = top; y < f.h; y++) for (let c = 0; c < w; c++) dot(f, x + c, y, c >= w - lit ? ink[1] : ink[0]);
      if (pick(i, n + 41) > 0.55) box(f, x + (w >> 2), top - 2, w >> 1, 2, ink[0]);
      if (pick(i, n + 43) > 0.72) box(f, x + (w >> 1), top - Math.round(f.k * 0.05), 1, Math.round(f.k * 0.05), ink[0]);
      for (let y = top + 3; y < f.h - 1; y += 3 + (i % 2)) {
        for (let c = 1; c < w - lit - 1; c += 2 + (i % 2)) {
          const v = pick(x + c, y + n);
          if (v > 0.35) dot(f, x + c, y, v > (f.dark ? 0.62 : 0.86) ? f.ink.glass[1 + n % 2] : ink[2]);
        }
      }
    });
  });
}

function liveCity(f: Field, time: number): void {
  stars(f, 0.3, time);
  clouds(f, 0.5, 0.86, time, f.dark ? 0.4 : 0.52);
  towers(f, 2, (x, w, top, i) => {
    // A window goes on or off now and then, and masts blink.
    const beat = Math.floor(time / 3 + pick(i, 2) * 9);
    const c = 1 + 2 * Math.floor((pick(i, beat) * (w - 4)) / 2);
    dot(f, x + c, top + 3 + 3 * Math.floor((pick(beat, i) * (f.h - top - 5)) / 3), f.ink.glass[1]);
  });
  towers(f, 1, (x, w, top, i) => {
    if (pick(i, 44) > 0.72 && Math.sin(time * 2 + i) > 0.2) dot(f, x + (w >> 1), top - Math.round(f.k * 0.05), f.ink.beacon[0]);
  });
  // An airliner crossing, its light blinking.
  const x = f.w - ((time * 2.4) % (f.w + 60)) + 20;
  const y = rowAt(f, 0.84);
  sprite(f, x, y, ['      #', ' ######', '   #   '], f.ink.far[2]);
  if (Math.floor(time * 2) % 2) dot(f, x, y + 1, f.ink.beacon[0]);
}

const duneTop = (f: Field, n: number, x: number): number => {
  const u = across(f, x);
  return [0.4, 0.29, 0.17][n] + [0.09, 0.1, 0.09][n] * Math.sin(u * [3.1, 4.2, 3.3][n] + n * 2.2 + 0.6) + 0.05 * noise(u * 3 + n * 9, n);
};

function drawDunes(f: Field): void {
  sky(f, 0.34);
  orb(f, 0.8, 0.62, 0.1);
  range(f, 0.36, 0.13, 1.9, 31, f.ink.mesa);
  [f.ink.far, f.ink.mid, f.ink.near].forEach((ink, n) => {
    for (let x = 0; x < f.w; x++) {
      const top = rowAt(f, duneTop(f, n, x));
      const fall = (duneTop(f, n, x + 3) - duneTop(f, n, x - 3)) * f.k;
      for (let y = Math.max(0, top); y < f.h; y++) {
        const d = (y - top) / f.k;
        // Wind ripples follow the crest; the side away from the sun is in shade.
        const ripple = Math.sin((y - top) * 0.9 + noise(x * 0.05, n * 7) * 9) * 0.09;
        f.px[y * f.w + x] = tone(ink, 0.5 - fall * 0.3 - d * 1.5 + ripple, x, y);
      }
    }
  });
}

function liveDunes(f: Field, time: number): void {
  stars(f, 0.45, time);
  clouds(f, 0.6, 0.86, time * 0.7, f.dark ? 0.36 : 0.42);
  // A small caravan on the middle crest.
  for (let i = 0; i < 4; i++) {
    const x = ((time * 0.9 + f.w * 0.5) % (f.w + 90)) - 45 - i * 15;
    const legs = Math.floor(time * 2 + i) % 2 ? ['  # #  # #', '  # #  # #'] : ['  ## # ## ', '  #  # #  '];
    sprite(f, x, rowAt(f, duneTop(f, 1, x + 5)) - 7, ['   #     ##', '  ###   ###', ' ########  ', ' #######   ', ...legs], f.ink.walk[0]);
  }
}

const hillTop = (f: Field, n: number, x: number): number => {
  const u = across(f, x);
  return [0.36, 0.26, 0.13][n] + [0.06, 0.06, 0.05][n] * Math.sin(u * [4.2, 3, 3.6][n] + n * 1.9) + 0.04 * noise(u * 4 + n * 5, n + 2);
};

function tree(f: Field, x: number, foot: number, size: number, ink: number[]): void {
  box(f, x, foot - size, Math.max(1, size >> 3), size, f.ink.wood[0]);
  for (let y = -size; y <= size; y++) for (let i = -size; i <= size; i++) if (Math.hypot(i, y * 1.15) < size * (0.72 + noise(i * 0.35 + x, y * 0.35) * 0.4)) dot(f, x + i, foot - size * 1.5 + y, tone(ink, 0.5 + (i - y) / size / 2.6 + (pick(i, y) - 0.5) * 0.3, x + i + 64, y + 64));
}

function drawMeadow(f: Field): void {
  sky(f, 0.3);
  orb(f, 0.84, 0.78, 0.055);
  range(f, 0.3, 0.17, 1.7, 41, f.ink.peak);
  [f.ink.far, f.ink.mid, f.ink.near].forEach((ink, n) => {
    for (let x = 0; x < f.w; x++) {
      const top = rowAt(f, hillTop(f, n, x));
      for (let y = Math.max(0, top); y < f.h; y++) {
        const d = (y - top) / f.k;
        f.px[y * f.w + x] = tone(ink, 0.85 - d * 3.4 + (noise(x * 0.12, y * 0.3 + n * 8) - 0.5) * 0.7, x, y);
      }
    }
    const size = Math.max(2, Math.round(f.k * [0.016, 0.028, 0.055][n]));
    for (let i = 0; i < [16, 8, 3][n]; i++) {
      const x = Math.round((n === 2 ? [0.05, 0.95, 0.87][i] : pick(i, n + 51)) * f.w);
      tree(f, x, rowAt(f, hillTop(f, n, x)) + 2, size, f.ink.leaf);
    }
  });
  for (let i = 0; i < f.w / 3; i++) {
    const x = pick(i, 71) * f.w;
    const top = rowAt(f, hillTop(f, 2, x));
    dot(f, x, top + 3 + pick(i, 72) * (f.h - top), f.ink.bloom[i % f.ink.bloom.length]);
  }
}

function liveMeadow(f: Field, time: number): void {
  stars(f, 0.4, time);
  clouds(f, 0.5, 0.88, time * 1.3, f.dark ? 0.44 : 0.58);
  // The mill on the middle hill.
  const x = Math.round(f.w * 0.2);
  const foot = rowAt(f, hillTop(f, 1, x)) + 1;
  const tall = Math.round(f.k * 0.1);
  for (let r = 0; r < tall; r++) {
    const half = Math.round(tall * (0.13 + (r / tall) * 0.13));
    for (let i = -half; i <= half; i++) dot(f, x + i, foot - tall + r, i > half * 0.3 ? f.ink.mill[1] : f.ink.mill[0]);
  }
  dot(f, x, foot - Math.round(tall * 0.45), f.ink.mill[3]);
  for (let arm = 0; arm < 4; arm++) {
    const a = time * 0.7 + (arm * Math.PI) / 2;
    for (let r = 1; r < tall * 0.75; r++) {
      dot(f, x + Math.cos(a) * r, foot - tall + Math.sin(a) * r, f.ink.mill[2]);
      if (r > tall * 0.2) dot(f, x + Math.cos(a + 0.16) * r, foot - tall + Math.sin(a + 0.16) * r, f.ink.mill[2]);
    }
  }
  if (!f.dark) return;
  for (let i = 0; i < 26; i++) {
    if (Math.sin(time * 1.2 + i * 1.9) < 0) continue;
    dot(f, pick(i, 61) * f.w + Math.sin(time * 0.4 + i) * 5, rowAt(f, 0.02 + pick(i, 62) * 0.26) + Math.cos(time * 0.5 + i * 2) * 3, f.ink.star[2]);
  }
}

function drawMist(f: Field): void {
  sky(f, 0.1);
  orb(f, 0.8, 0.8, 0.06);
  range(f, 0.42, 0.24, 1.8, 51, f.ink.peak);
  [f.ink.f0, f.ink.f1, f.ink.f2, f.ink.f3].forEach((ink, n) => forest(f, 0.42 - n * 0.115, 0.13, 0.12 + n * 0.055, n * 7 + 2, ink));
}

function liveMist(f: Field, time: number): void {
  // Fog lies between the rows of trees and moves with the wind.
  const top = rowAt(f, 0.5);
  for (let y = top; y < f.h; y++) {
    const up = (f.h - y) / f.k;
    for (let x = 0; x < f.w; x++) {
      const bank = fbm(across(f, x) * 3 + time * 0.05, up * 9) + Math.sin(up * 26 + across(f, x) * 2) * 0.16 - 0.42 - (0.2 - up) * 0.4 - Math.max(0, up - 0.36) * 4;
      if (bank * 1.7 > gate(x, y)) f.px[y * f.w + x] = f.ink.fog[bank > 0.3 ? 1 : 0];
    }
  }
  for (let i = 0; i < f.w * 1.1; i++) {
    const speed = f.k * (0.7 + pick(i, 4) * 0.6);
    const y = (pick(i, 5) * f.h + time * speed) % f.h;
    const x = (pick(i, 6) * f.w - y * 0.22 + f.w * 2) % f.w;
    for (let r = 0; r < 3; r++) dot(f, x - r * 0.22, y + r, f.ink.rain[0]);
  }
}

function drawPlanet(f: Field): void {
  for (let y = 0; y < f.h; y++) {
    for (let x = 0; x < f.w; x++) {
      const u = across(f, x);
      const v = (f.h - y) / f.k;
      const band = 1 - Math.abs(v - 0.55 - u * 0.5) * 2.6;
      f.px[y * f.w + x] = tone(f.ink.sky, band * 0.6 * fbm(u * 4 + 5, v * 4) * 2.2, x, y);
    }
  }
}

function livePlanet(f: Field, time: number): void {
  const cx = f.w * (f.w > f.h ? 0.8 : 0.72);
  const cy = rowAt(f, 0.27);
  const r = f.k * 0.27;
  stars(f, 0, time);
  const ring = (front: boolean): void => {
    for (let a = 0; a < Math.PI; a += 0.35 / r) {
      for (let q = 1.32; q < 1.95; q += 0.8 / r) {
        if (q > 1.6 && q < 1.66) continue;
        const ex = Math.cos(a) * q * r;
        const ey = Math.sin(a) * q * r * 0.24 * (front ? 1 : -1);
        dot(f, cx + ex * 0.95 + ey * 0.3, cy + ey * 0.95 - ex * 0.3, tone(f.ink.ring, noise(q * 16, 3) * 1.1, Math.round(cx + ex), Math.round(cy + ey)));
      }
    }
  };
  ring(false);
  for (let y = -Math.ceil(r); y <= r; y++) {
    for (let x = -Math.ceil(r); x <= r; x++) {
      const d2 = (x * x + y * y) / (r * r);
      if (d2 > 1) continue;
      const z = Math.sqrt(1 - d2);
      const lat = (y * 0.95 + x * 0.3) / r;
      const swirl = fbm(((x / r) / (z + 0.6)) * 2 + time * 0.03, lat * 5 + 9);
      const light = clamp((-x * 0.62 - y * 0.5) / r + z * 0.55);
      dot(f, cx + x, cy + y, tone(f.ink.globe, light * 0.85 + Math.sin(lat * 15 + swirl * 5) * 0.1, Math.round(cx + x), Math.round(cy + y)));
    }
  }
  ring(true);
  const a = time * 0.05 + 3.6;
  const m = f.k * 0.032;
  for (let y = -Math.ceil(m); y <= m; y++) for (let x = -Math.ceil(m); x <= m; x++) if (Math.hypot(x, y) <= m) dot(f, cx + Math.cos(a) * r * 2.3 + x, cy + Math.sin(a) * r * 1.5 + y, tone(f.ink.ring, 0.6 - (x + y) / m / 2.5, x + 64, y + 64));
}

const HILLS = ['#dcebdc', '#c2dcc0', '#a5caa3', '#8ab88b'];

const SCENES: Scene[] = [
  {
    id: 'alps',
    label: t('Alpine lake'),
    light: {
      sky: ['#eef4fb', '#e2eefa', '#d3e6f7', '#f6e6d8'], orb: ['#fff3c9', '#ffe19a', '#ffcf7d'], cloud: ['#f2f7fc', '#ffffff'],
      far: ['#8fa6c4', '#a6bad3', '#bccbe0'], mid: ['#64809f', '#7b97b3', '#97b0c8'], snow: ['#d6e4f2', '#ffffff'], pine: ['#4d7568', '#63907f', '#7da794'],
      shore: ['#2f5249', '#3f6a5d', '#578576'], water: ['#b9d5ea', '#9dc1dc', '#eef7fd'],
    },
    dark: {
      sky: ['#090d18', '#0d1424', '#142036', '#22304c'], orb: ['#f4efdc', '#d9d3bf', '#a8a595'], cloud: ['#18243a', '#23324c'], star: ['#55688c', '#dfe8fb'],
      far: ['#1d2a44', '#273756', '#334669'], mid: ['#141f35', '#1b2944', '#253553'], snow: ['#5f769d', '#a9bddc'], pine: ['#0c1a20', '#122630', '#1a3440'],
      shore: ['#050b0f', '#0a151b', '#112129'], water: ['#0f1a2e', '#0b1424', '#4a6189'],
    },
    still: drawAlps,
    live: liveAlps,
  },
  {
    id: 'sea',
    label: t('Sea'),
    light: {
      sky: ['#eef6fb', '#e3f0f8', '#fbe9d9', '#fcd9bd'], orb: ['#fff1c4', '#ffd58a', '#ffb76b'], cloud: ['#fbf1ea', '#ffffff'], isle: ['#93b0c4', '#a8c1d1', '#bdd1dd'],
      water: ['#a9d3e2', '#82bdd4', '#5ba3c3', '#458db1'], foam: ['#eefafd'], boat: ['#7a4a35', '#ffffff'],
    },
    dark: {
      sky: ['#080c18', '#0c1326', '#141d3a', '#26284e'], orb: ['#fbf3da', '#e0d5b4', '#aea58d'], cloud: ['#171f3b', '#252d50'], star: ['#4f5d8a', '#e2e8ff'], isle: ['#0f1730', '#151f3d', '#1c284c'],
      water: ['#1b2b52', '#142142', '#0e1933', '#091126'], foam: ['#50699f'], boat: ['#05080f', '#c9cfe2'],
    },
    still: drawSea,
    live: liveSea,
  },
  {
    id: 'city',
    label: t('City'),
    light: {
      sky: ['#f3f3fa', '#ecebf7', '#f7e6e6', '#fbdccb'], orb: ['#fff0cd', '#ffd9a1', '#ffc081'], cloud: ['#faf4f4', '#ffffff'], far: ['#cfcde2', '#dcdaec', '#bfbdd6'],
      mid: ['#aba9cb', '#bebcd9', '#9997bd'], near: ['#7f7da9', '#9593bb', '#6d6b98'], glass: ['#d5d4ea', '#ffe9b8', '#f4f4ff'], beacon: ['#e5624f'],
    },
    dark: {
      sky: ['#0a0a16', '#100f22', '#1b1733', '#342247'], orb: ['#f7ecd2', '#d8cbb0', '#a69b8b'], cloud: ['#1a1730', '#272141'], star: ['#565480', '#e6e4ff'], far: ['#1f1b38', '#282347', '#2d284f'],
      mid: ['#16142b', '#1d1a38', '#25214a'], near: ['#0c0b1a', '#131126', '#1b1836'], glass: ['#2e2a4e', '#ffcf7a', '#ff9f6b'], beacon: ['#ff5f56'],
    },
    still: drawCity,
    live: liveCity,
  },
  {
    id: 'dunes',
    label: t('Dunes'),
    light: {
      sky: ['#fbf5ec', '#fbeedd', '#fbe2c8', '#f9cfa9'], orb: ['#fff4d6', '#ffe0a3', '#ffc877'], cloud: ['#fdf3e7', '#ffffff'], mesa: ['#dba883', '#e6b994', '#efcaa9'],
      far: ['#d9a06d', '#e6b582', '#f0c999', '#f7dbb3'], mid: ['#c88753', '#d99e68', '#e8b77f', '#f3cd99'], near: ['#ad6b3d', '#c48250', '#d99b67', '#ebb780'], walk: ['#6d3f26'],
    },
    dark: {
      sky: ['#0f0b16', '#181022', '#2a172c', '#4a2633'], orb: ['#fbe6c4', '#eebf8c', '#c98a63'], cloud: ['#23162a', '#352036'], star: ['#6a5578', '#f3e4e8'], mesa: ['#2c1a2a', '#382132', '#452a3a'],
      far: ['#33202c', '#452b35', '#5b3a3f', '#744c49'], mid: ['#22151f', '#321f29', '#462c33', '#5d3d3e'], near: ['#140c13', '#20131b', '#301e25', '#432b2f'], walk: ['#0c070b'],
    },
    still: drawDunes,
    live: liveDunes,
  },
  {
    id: 'meadow',
    label: t('Meadow'),
    light: {
      sky: ['#eaf5fc', '#dceffb', '#cbe6f8', '#f3f4e2'], orb: ['#fff6cd', '#ffe795', '#ffd76f'], cloud: ['#f1f8fd', '#ffffff'], peak: ['#a9c3d2', '#bcd2dd', '#cfe0e8'], far: HILLS, mid: ['#7fb37c', '#93c28c', '#aad29f', '#c4e2b4'],
      near: ['#5c9a5f', '#73ae70', '#8dc284', '#aad79a'], leaf: ['#437a50', '#5b9563', '#7bb07a'], wood: ['#7a5a43'], bloom: ['#ffffff', '#ffd866', '#f39ab0'], mill: ['#f4ead9', '#ffffff', '#8f6a50', '#6b4c3b'],
    },
    dark: {
      sky: ['#070d17', '#0a1522', '#102133', '#1b3443'], orb: ['#f6f2dd', '#d8d6c1', '#a6a899'], cloud: ['#132334', '#1e3244'], star: ['#4a6784', '#e2f0fb', '#e6f08a'], peak: ['#13253a', '#182d44', '#1f3750'],
      far: ['#11262c', '#163036', '#1c3b40', '#244849'], mid: ['#0d1f21', '#122a2a', '#183634', '#20433f'], near: ['#081516', '#0c1e1d', '#122a27', '#193733'], leaf: ['#07130f', '#0d2019', '#163226'], wood: ['#1b1512'],
      bloom: ['#3c5a56', '#5a6b4c', '#5a4a60'], mill: ['#2d3b44', '#465761', '#7d8b8f', '#ffd27a'],
    },
    still: drawMeadow,
    live: liveMeadow,
  },
  {
    id: 'mist',
    label: t('Misty forest'),
    light: {
      sky: ['#f1f5f5', '#e8efef', '#dde8e7', '#d2e0df'], orb: ['#ffffff', '#fdf5e0', '#f8ebcb'], peak: ['#c4d5d5', '#cedcdc', '#d8e4e3'], f0: ['#adc5c3', '#bbcfcd', '#c8d9d7'], f1: ['#86a8a4', '#97b5b1', '#a9c3bf'],
      f2: ['#5c847e', '#6f958f', '#84a7a0'], f3: ['#365c55', '#477068', '#5c867d'], fog: ['#e3ecec', '#f1f6f6'], rain: ['#bccfd3'],
    },
    dark: {
      sky: ['#0a0f12', '#0e1519', '#141e23', '#1c292e'], orb: ['#dfe6e2', '#b9c4c1', '#8b9997'], peak: ['#19262b', '#1e2d33', '#24353b'], f0: ['#17262a', '#1c2e32', '#22373b'], f1: ['#111e21', '#16272a', '#1c3033'],
      f2: ['#0b1618', '#101e20', '#162729'], f3: ['#050b0c', '#091315', '#0f1c1e'], fog: ['#1d2b30', '#2a3b41'], rain: ['#3f5560'],
    },
    still: drawMist,
    live: liveMist,
  },
  {
    id: 'planet',
    label: t('Planet'),
    light: {
      sky: ['#f4f2fb', '#ebe7f8', '#e0dbf5', '#f7e4ee'], globe: ['#6e5fa8', '#8f7cc0', '#b59bd2', '#dfb8cf', '#fbdcc6', '#fff0dc'], ring: ['#c0aede', '#d9c4e6', '#f1d9dd'],
    },
    dark: {
      sky: ['#07070f', '#0b0a18', '#130f26', '#201636'], star: ['#54508a', '#ecebff', '#ffd9a0'], globe: ['#0d0b1c', '#1f1840', '#43306f', '#7d4d8f', '#c77a93', '#f3bd9b'], ring: ['#3d3463', '#6d5a92', '#b594b4'],
    },
    still: drawPlanet,
    live: livePlanet,
  },
  {
    id: 'ascii',
    label: t('ASCII sea'),
    ascii: true,
    light: {
      sky: ['#f6fafb', '#eef6f8', '#e3f0f3', '#d3e6ec'], orb: ['#f0a24f', '#e98a4b', '#dd6f4d'], cloud: ['#c9dde4', '#a5c4cf'], isle: ['#7ba3b3', '#8db1bf', '#a0c0cb'],
      water: ['#8fbccb', '#5f9db3', '#3a7f9a', '#23657f'], foam: ['#1b5a74'], boat: ['#274450', '#d9744a'],
    },
    dark: {
      sky: ['#070b10', '#09121a', '#0d1b26', '#122735'], orb: ['#eafcff', '#a6eef4', '#6fd5e0'], cloud: ['#1a3a4a', '#2b5b6c'], star: ['#41606f', '#d8f7fb'], isle: ['#1d4152', '#255266', '#2f667c'],
      water: ['#2a7f93', '#23687f', '#275a86', '#3a4f94'], foam: ['#8df0f2'], boat: ['#c7f6fa', '#ffb27a'],
    },
    still: drawSea,
    live: liveSea,
  },
];

/** The backgrounds on offer, Plain first. */
export const BACKDROPS: { id: string; label: string }[] = [{ id: 'plain', label: t('Plain') }, ...SCENES.map(({ id, label }) => ({ id, label }))];

const isDark = (): boolean => document.documentElement.dataset.theme !== 'light';

interface Stage {
  /** Paint the picture as it stands at `time` seconds. */
  show: (time: number) => void;
}

/** Set `scene` up on `canvas`, filling a box of `w` by `h` px with dots of `size` px. */
function stage(canvas: HTMLCanvasElement, scene: Scene, w: number, h: number, size: number, dark = isDark()): Stage | null {
  const g = canvas.getContext('2d');
  if (!g || !w || !h) return null;
  const ink: Inks = Object.fromEntries(Object.entries(dark ? scene.dark : scene.light).map(([k, v]) => [k, v.map(pixel)]));
  const cell = scene.ascii ? { w: size * 2.4, h: size * 4 } : { w: size, h: size };
  const cols = Math.ceil(w / cell.w);
  const rows = Math.ceil(h / cell.h);
  const image = new ImageData(cols, rows);
  const px = new Uint32Array(image.data.buffer);
  const f: Field = { w: cols, h: rows, k: Math.min(rows, (cols * 2.4 * cell.w) / cell.h), px, ink, dark };
  scene.still(f);
  const base = px.slice();
  if (!scene.ascii) {
    canvas.width = cols;
    canvas.height = rows;
    canvas.style.width = cols * size + 'px';
    canvas.style.height = rows * size + 'px';
    return {
      show: (time) => {
        px.set(base);
        scene.live(f, time, base);
        g.putImageData(image, 0, 0);
      },
    };
  }
  const ratio = Math.min(2, window.devicePixelRatio || 1);
  canvas.width = Math.round(w * ratio);
  canvas.height = Math.round(h * ratio);
  canvas.style.width = w + 'px';
  canvas.style.height = h + 'px';
  g.setTransform(ratio, 0, 0, ratio, 0, 0);
  g.font = `600 ${cell.h}px ui-monospace, "SF Mono", Menlo, Consolas, monospace`;
  g.textBaseline = 'top';
  const sheet = (dark ? scene.dark : scene.light).sky[0];
  const quiet = new Set(ink.sky);
  return {
    show: (time) => {
      px.set(base);
      scene.live(f, time, base);
      g.fillStyle = sheet;
      g.fillRect(0, 0, w, h);
      for (let y = 0; y < rows; y++) {
        for (let x = 0; x < cols; x++) {
          const c = px[y * cols + x];
          if (quiet.has(c)) continue;
          const [r, gr, b] = [c & 255, (c >> 8) & 255, (c >> 16) & 255];
          const luma = (r * 0.3 + gr * 0.59 + b * 0.11) / 255;
          const weight = clamp((dark ? luma * 1.15 : 1.12 - luma) + (noise(x * 0.4 + time * 0.4, y * 0.6) - 0.5) * 0.3);
          g.fillStyle = `rgb(${r},${gr},${b})`;
          g.fillText(CHARS[1 + Math.floor(weight * (CHARS.length - 2))], x * cell.w, y * cell.h);
        }
      }
    },
  };
}

/** A small still of background `id`, for the picker. */
export function paintSwatch(canvas: HTMLCanvasElement, id: string): void {
  const scene = SCENES.find((x) => x.id === id);
  const box = canvas.parentElement;
  if (scene && box) stage(canvas, scene, box.clientWidth, box.clientHeight, scene.ascii ? 1.5 : 1)?.show(6);
}

/** Put the backdrop behind the chat in `host`; the returned function changes the scene (`night`: its
 *  night side in either theme). It only lives while it can be seen: out of sight it stops drawing
 *  and gives its memory back, and it is drawn anew when the page is opened again. `keep`: the host
 *  comes back after it was taken off the page (the chat is one element for as long as the app is
 *  open); any other host is let go of for good. */
export function mountBackdrop(host: HTMLElement, keep = false): (id: string, night?: boolean) => void {
  const wrap = document.createElement('div');
  wrap.className = 'mnp-scene';
  wrap.setAttribute('aria-hidden', 'true');
  const canvas = document.createElement('canvas');
  wrap.append(canvas);
  host.prepend(wrap);
  const calm = window.matchMedia('(prefers-reduced-motion: reduce)');
  let scene: Scene | undefined;
  let dark = false;
  let view: Stage | null = null;
  let onScreen = false;
  let been = false;
  let raf = 0;
  let last = 0;
  const life = new AbortController();

  const tick = (now: number): void => {
    raf = 0;
    if (!onScreen || document.hidden || calm.matches || !view) return;
    if (now - last >= 1000 / FPS) {
      last = now;
      view.show(now / 1000);
    }
    raf = requestAnimationFrame(tick);
  };
  const run = (): void => {
    if (!raf) raf = requestAnimationFrame(tick);
  };
  const stop = (): void => {
    cancelAnimationFrame(raf);
    raf = 0;
  };
  const rest = (): void => {
    stop();
    view = null;
    canvas.width = canvas.height = 0;
  };
  const paint = (): void => {
    wrap.hidden = !scene;
    if (!scene || !host.isConnected || !host.clientWidth || !host.clientHeight) return rest();
    view = stage(canvas, scene, host.clientWidth, host.clientHeight, DOT, dark || isDark());
    view?.show(performance.now() / 1000);
    run();
  };

  const sized = new ResizeObserver(() => {
    // It is also told of a host that is not on the page yet: that one is still to come.
    if (host.isConnected) been = true;
    if (host.isConnected || keep || !been) return paint();
    rest();
    sized.disconnect();
    seen.disconnect();
    theme.disconnect();
    life.abort();
  });
  sized.observe(host);
  const seen = new IntersectionObserver((list) => {
    onScreen = list[list.length - 1].isIntersecting;
    if (!onScreen) stop();
    else if (view) run();
    else paint();
  });
  seen.observe(host);
  const theme = new MutationObserver(paint);
  theme.observe(document.documentElement, { attributeFilter: ['data-theme'] });
  // A browser may empty the canvas of a tab it put to sleep: drawn again when the tab is back.
  const back = (): void => (document.hidden ? stop() : paint());
  document.addEventListener('visibilitychange', back, { signal: life.signal });
  canvas.addEventListener('contextrestored', paint, { signal: life.signal });
  calm.addEventListener('change', run, { signal: life.signal });

  return (id, night = false) => {
    const next = SCENES.find((x) => x.id === id);
    if (next === scene && night === dark && (view || !scene)) return;
    scene = next;
    dark = night;
    paint();
  };
}

/** What every drawn scene needs, wherever it is shown. */
export const SCENE_CSS = `
.mnp-scene{position:absolute;inset:0;overflow:hidden;pointer-events:none;transition:opacity .4s var(--ease)}
.mnp-scene[hidden]{display:none}
.mnp-scene canvas{display:block;image-rendering:pixelated}
`;

/** Each scene brings its own page colour, so everything that sits on the chat follows it. */
export const BACKDROP_CSS =
  SCENES.map(
    (s) =>
      `.mnp[data-bg=${s.id}]:not(.fleeting) .mnp-chat{--bg:${s.dark.sky[0]}}` + `:root[data-theme=light] .mnp[data-bg=${s.id}]:not(.fleeting) .mnp-chat{--bg:${s.light.sky[0]}}`,
  ).join('\n') +
  SCENE_CSS +
  `
.mnp-chat{position:relative;overflow:hidden;background-color:var(--bg)}
.mnp-bgsw canvas{display:block;image-rendering:pixelated}
/* Behind an open conversation the scene steps back, so the text stays easy to read. */
.mnp-chat:not(:has(.mn-hello)) .mnp-scene{opacity:.5}
/* A new chat has small print under the message box: the scene fades into the page colour behind it.
   The note goes once the chat has begun, and the fade with it. */
.mnp:not([data-bg=plain]) .mn-chat:has(.mn-hello) .mn-comp::before{content:"";position:absolute;z-index:-1;inset:auto 0 calc(-1*var(--under,0px));height:calc(96px + var(--under,0px));pointer-events:none;
  background:linear-gradient(to bottom,transparent,var(--bg) 62%)}
.mnp:not([data-bg=plain]) .mn-under .mn-fine{color:var(--text-2)}
`;
