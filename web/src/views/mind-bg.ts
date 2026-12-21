// "Your AIs today" backdrop: an ASCII head with a drifting thought cloud inside, memory ripples spreading out and sparks of ideas.
// Drawn on a canvas behind the card; it runs only while the card is on screen and the tab is visible, and stands still for reduced motion.

type RGB = readonly [number, number, number];

const CYAN: RGB = [94, 230, 238];
const INDIGO: RGB = [150, 160, 255];
const WHITE: RGB = [226, 250, 252];
const RAMP = " .'`-:;=+*xX#%@";
const CELL_W = 5.2;
const CELL_H = 8;
const FPS = 12;

/** Seeded value noise, so the cloud looks the same on every load. */
function makeNoise(): {
  noise: (x: number, y: number) => number;
  fbm: (x: number, y: number) => number;
} {
  let seed = 9;
  const rnd = (): number => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const perm: number[] = [];
  for (let i = 0; i < 512; i++) perm.push(Math.floor(rnd() * 256));
  const hash = (x: number, y: number): number => perm[(perm[x & 255] + y) & 255] / 255;
  const ease = (t: number): number => t * t * (3 - 2 * t);
  const noise = (x: number, y: number): number => {
    const xi = Math.floor(x);
    const yi = Math.floor(y);
    const u = ease(x - xi);
    const v = ease(y - yi);
    const a = hash(xi, yi);
    const b = hash(xi + 1, yi);
    const c = hash(xi, yi + 1);
    const d = hash(xi + 1, yi + 1);
    return a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v;
  };
  const fbm = (x: number, y: number): number => noise(x, y) * 0.55 + noise(x * 2.1, y * 2.1) * 0.28 + noise(x * 4.3, y * 4.3) * 0.17;
  return { noise, fbm };
}

const { noise, fbm } = makeNoise();

/** A head in profile, facing right, as a cols×rows coverage map. */
function headMask(cols: number, rows: number, hx: number, hy: number, k: number): Float32Array {
  const off = document.createElement('canvas');
  off.width = cols;
  off.height = rows;
  const q = off.getContext('2d');
  const out = new Float32Array(cols * rows);
  if (!q) return out;
  q.fillStyle = '#000';
  q.fillRect(0, 0, cols, rows);
  q.fillStyle = '#fff';
  q.save();
  q.translate(hx, hy);
  q.scale(CELL_H / CELL_W, 1);
  q.beginPath();
  q.moveTo(-14 * k, 60 * k);
  q.lineTo(-14 * k, 34 * k);
  q.bezierCurveTo(-34 * k, 26 * k, -40 * k, 2 * k, -38 * k, -14 * k);
  q.bezierCurveTo(-34 * k, -46 * k, 8 * k, -56 * k, 26 * k, -34 * k);
  q.bezierCurveTo(32 * k, -24 * k, 32 * k, -12 * k, 36 * k, -6 * k);
  q.lineTo(48 * k, 6 * k);
  q.lineTo(36 * k, 10 * k);
  q.lineTo(38 * k, 16 * k);
  q.lineTo(34 * k, 19 * k);
  q.bezierCurveTo(37 * k, 24 * k, 34 * k, 32 * k, 14 * k, 32 * k);
  q.lineTo(12 * k, 60 * k);
  q.closePath();
  q.fill();
  q.restore();
  const px = q.getImageData(0, 0, cols, rows).data;
  for (let i = 0; i < out.length; i++) out[i] = px[i * 4] / 255;
  return out;
}

/** Put the backdrop into `card` (a positioned element). Returns a stop function. */
export function mountMindBackdrop(card: HTMLElement): () => void {
  const wrap = document.createElement('div');
  wrap.className = 'ov-mind';
  wrap.setAttribute('aria-hidden', 'true');
  const canvas = document.createElement('canvas');
  wrap.appendChild(canvas);
  card.prepend(wrap);
  const g = canvas.getContext('2d');
  if (!g) return () => wrap.remove();

  const still = window.matchMedia('(prefers-reduced-motion: reduce)');
  let w = 0;
  let h = 0;
  let cols = 0;
  let rows = 0;
  let mask: Float32Array = new Float32Array(0);
  let bx = 0;
  let by = 0;
  let k = 1;
  let sources: [number, number, number][] = [];
  let onScreen = false;
  let raf = 0;
  let last = 0;
  const start = performance.now();
  const sx = CELL_H / CELL_W;

  // Keep the numbers on the left readable; on a narrow card the picture starts further right.
  const fadeIn = (x: number): number => Math.max(0, Math.min(1, (x / cols - (w < 520 ? 0.5 : 0.32)) / 0.3));
  const put = (x: number, y: number, ch: string, alpha: number, rgb: RGB): void => {
    const a = alpha * 0.85;
    if (a <= 0.02 || ch === ' ') return;
    g.fillStyle = `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${a.toFixed(3)})`;
    g.fillText(ch, Math.round(x) * CELL_W, Math.round(y) * CELL_H);
  };

  const layout = (): void => {
    const r = card.getBoundingClientRect();
    if (!r.width || !r.height) return;
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    w = r.width;
    h = r.height;
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.font = "600 8px 'Geist Mono', ui-monospace, monospace";
    g.textBaseline = 'top';
    cols = Math.ceil(w / CELL_W);
    rows = Math.ceil(h / CELL_H);
    const hx = cols * 0.64;
    const hy = rows * 0.66;
    k = rows / 125;
    mask = headMask(cols, rows, hx, hy, k);
    bx = hx - 2 * k * sx;
    by = hy - 22 * k;
    sources = [
      [bx, by, 0],
      [bx, by, 1.4],
      [bx, by, 2.8],
      [cols * 0.95, rows * 0.15, 2],
      [cols * 0.55, rows * 0.85, 3.3],
    ];
  };

  const frame = (t: number): void => {
    if (!cols) return;
    g.clearRect(0, 0, w, h);
    const at = (x: number, y: number): number => (x < 0 || y < 0 || x >= cols || y >= rows ? 0 : mask[y * cols + x]);
    for (let y = 0; y < rows; y++) {
      for (let x = 0; x < cols; x++) {
        const f = fadeIn(x);
        if (f <= 0) continue;
        if (at(x, y) > 0.5) {
          if (at(x - 1, y) < 0.5 || at(x + 1, y) < 0.5 || at(x, y - 1) < 0.5 || at(x, y + 1) < 0.5) {
            put(x, y, '#', 0.8 * f, CYAN);
            continue;
          }
          // The thought cloud: noise warped by noise, drifting slowly.
          const px = x * 0.05;
          const py = y * 0.08;
          const q1 = fbm(px + t * 0.05, py);
          const q2 = fbm(px + 5.2, py + 1.3 - t * 0.04);
          const cloud = fbm(px + 4 * q1 + 1.7, py + 4 * q2 + 9.2 + t * 0.03);
          const fromMind = Math.hypot((x - bx) / sx, y - by) / (k * 30);
          const v = Math.min(1, Math.pow(cloud, 1.8) * 2.1 * Math.max(0.15, 1 - fromMind * 0.8));
          if (v < 0.08) put(x, y, '·', 0.1 * f, INDIGO);
          else put(x, y, RAMP[Math.min(14, Math.floor(v * 15))], (0.15 + 0.8 * v) * f, v > 0.72 ? WHITE : q1 > 0.52 ? CYAN : INDIGO);
          continue;
        }
        if (x % 2) continue;
        // Memory ripples on a quiet dot field.
        let wave = 0;
        for (const [ox, oy, phase] of sources) {
          const age = (t * 0.45 + phase) % 4.2;
          const d = Math.hypot((x - ox) / sx, y - oy) / rows;
          wave = Math.max(wave, Math.exp(-Math.pow((d - age * 0.3) * 14, 2)) * Math.max(0, 1 - age / 4.2));
        }
        const v = Math.min(1, 0.07 + 0.05 * noise(x * 0.08, y * 0.12 + t * 0.1) + wave * 0.85);
        put(x, y, v > 0.7 ? 'o' : v > 0.4 ? '+' : '·', v * f, v > 0.6 ? WHITE : v > 0.25 ? CYAN : INDIGO);
      }
    }
    // Ideas leaving the mind.
    for (let i = 0; i < 10; i++) {
      const age = (t * 0.5 + i * 0.37) % 3;
      const angle = -1.9 + ((i * 0.618) % 1) * 1.6;
      const d = k * 30 + age * rows * 0.22;
      const x = bx + Math.cos(angle) * d * sx;
      const y = by + Math.sin(angle) * d;
      if (y > 0) put(x, y, age < 0.4 ? '*' : '+', Math.max(0, 1 - age / 3) * fadeIn(x), WHITE);
    }
  };

  const tick = (now: number): void => {
    raf = 0;
    if (!onScreen || document.hidden || still.matches) return;
    if (now - last >= 1000 / FPS) {
      last = now;
      frame((now - start) / 1000);
    }
    raf = requestAnimationFrame(tick);
  };
  const run = (): void => {
    if (still.matches) frame(1.5);
    else if (!raf && onScreen && !document.hidden) raf = requestAnimationFrame(tick);
  };

  const sizer = new ResizeObserver(() => {
    layout();
    frame((performance.now() - start) / 1000);
  });
  sizer.observe(card);
  const seen = new IntersectionObserver((entries) => {
    onScreen = entries.some((e) => e.isIntersecting);
    run();
  });
  seen.observe(card);
  const onVisible = (): void => run();
  document.addEventListener('visibilitychange', onVisible);
  still.addEventListener('change', onVisible);

  return () => {
    if (raf) cancelAnimationFrame(raf);
    sizer.disconnect();
    seen.disconnect();
    document.removeEventListener('visibilitychange', onVisible);
    still.removeEventListener('change', onVisible);
    wrap.remove();
  };
}
