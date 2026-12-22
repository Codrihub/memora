// The art of the star note: steam over a cup of tea gathers into an ASCII star, turns once and
// drifts apart again. After a few rounds only the steam is left. Still for reduced motion.

type RGB = string;
type Vec = readonly [number, number, number];
interface Point {
  x: number;
  y: number;
  lit: number;
  /** Two steady random numbers, so every point has a pace of its own. */
  a: number;
  b: number;
}

const CELL_W = 3.1;
const CELL_H = 4.9;
const FPS = 14;
/** One round, in seconds, and how many play before the tea is left in peace. */
const ROUND = 9;
const ROUNDS = 3;
/** The part of a round in which the star is whole. */
const WHOLE = [0.4, 0.7] as const;
const RADIUS = 25;
/** Half the star's thickness at its centre, for an outer radius of 1. */
const DEPTH = 0.42;
const LIGHT: Vec = [-0.42, -0.55, 0.72];
const RAMP = '.:-=+*xX#%@';
/** In shade, itself, in the light: the brand's cyan on a light and a dark card. */
const TONES = {
  light: ['#8fd3da', '#1ba3b0', '#04606b'],
  dark: ['#0d7886', '#0ac2cf', '#c2f6fa'],
} as const;
const TAU = Math.PI * 2;

const RIM: Vec[] = Array.from({ length: 10 }, (_, i) => {
  const r = i % 2 ? 0.44 : 1;
  const a = -Math.PI / 2 + (i * Math.PI) / 5;
  return [r * Math.cos(a), r * Math.sin(a), 0];
});

const ease = (v: number): number => {
  const c = Math.max(0, Math.min(1, v));
  return c * c * (3 - 2 * c);
};
const random = (i: number): number => {
  const v = Math.sin(i * 91.7 + 3.1) * 43758.5;
  return v - Math.floor(v);
};
const tone = (lit: number, tones: readonly RGB[]): RGB => tones[lit > 0.86 ? 2 : lit > 0.38 ? 1 : 0];
const mark = (lit: number): string => RAMP[Math.min(RAMP.length - 1, Math.floor(lit * RAMP.length))];

/** The cells the star covers at an angle, by a cell key, nearest facet first. */
function starCells(spin: number): Map<string, { x: number; y: number; z: number; lit: number }> {
  const cells = new Map<string, { x: number; y: number; z: number; lit: number }>();
  const turn = ([x, y, z]: Vec): Vec => [x * Math.cos(spin) + z * Math.sin(spin), y, z * Math.cos(spin) - x * Math.sin(spin)];
  const rim = RIM.map(turn);
  for (const tip of [turn([0, 0, DEPTH]), turn([0, 0, -DEPTH])])
    rim.forEach((p, i) => {
      const q = rim[(i + 1) % rim.length];
      const u: Vec = [p[0] - tip[0], p[1] - tip[1], p[2] - tip[2]];
      const v: Vec = [q[0] - tip[0], q[1] - tip[1], q[2] - tip[2]];
      const n: Vec = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
      if (Math.abs(n[2]) < 1e-4) return;
      // Every facet is lit on the side that faces the viewer.
      const face = Math.sign(n[2]) / Math.hypot(...n);
      const lit = 0.14 + 0.86 * Math.max(0, face * (n[0] * LIGHT[0] + n[1] * LIGHT[1] + n[2] * LIGHT[2]));
      const cols = [tip, p, q].map((c) => (c[0] * RADIUS) / CELL_W);
      const rows = [tip, p, q].map((c) => (c[1] * RADIUS) / CELL_H);
      for (let y = Math.floor(Math.min(...rows)); y <= Math.max(...rows); y++)
        for (let x = Math.floor(Math.min(...cols)); x <= Math.max(...cols); x++) {
          const dx = (x * CELL_W) / RADIUS - tip[0];
          const dy = (y * CELL_H) / RADIUS - tip[1];
          const b = (dx * v[1] - v[0] * dy) / n[2];
          const c = (u[0] * dy - dx * u[1]) / n[2];
          if (b < 0 || c < 0 || b + c > 1) continue;
          const z = tip[2] + b * u[2] + c * v[2];
          const key = `${x},${y}`;
          if (z > (cells.get(key)?.z ?? -Infinity)) cells.set(key, { x, y, z, lit });
        }
    });
  return cells;
}

/** Play the art on `canvas`; pointing at `card` brings the star back. Returns a stop function. */
export function mountTea(canvas: HTMLCanvasElement, card: HTMLElement): () => void {
  const g = canvas.getContext('2d');
  if (!g) return () => undefined;
  const still = window.matchMedia('(prefers-reduced-motion: reduce)');
  const points: Point[] = [...starCells(0).values()].map((c, i) => ({ x: c.x, y: c.y, lit: c.lit, a: random(i), b: random(i + 500) }));
  let raf = 0;
  let last = 0;
  let time = 0;
  /** When the running set of rounds began, and how many it has. */
  let from = 0;
  let rounds = ROUNDS;

  const frame = (): void => {
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    const tones = TONES[document.documentElement.dataset.theme === 'light' ? 'light' : 'dark'];
    const cx = w / 2;
    const cy = Math.round((RADIUS + 3) / CELL_H) * CELL_H;
    g.clearRect(0, 0, w, h);
    const put = (ch: string, x: number, y: number, color: RGB, alpha: number): void => {
      if (alpha < 0.04) return;
      g.globalAlpha = Math.min(1, alpha);
      g.fillStyle = color;
      g.fillText(ch, x, y);
    };
    const star = (spin: number): void => {
      for (const c of starCells(spin).values()) put(mark(c.lit), cx + c.x * CELL_W, cy + c.y * CELL_H, tone(c.lit, tones), 1);
    };
    if (still.matches) return star(0.45);

    const played = (time - from) / ROUND;
    const t = played < rounds ? played % 1 : 0;
    const [start, end] = WHOLE;
    // Whole: one unhurried turn that begins and ends face on, where the points take over.
    if (t >= start && t <= end) return star(ease((t - start) / (end - start)) * TAU);
    const drift = time / ROUND;
    points.forEach((o, i) => {
      const low = (o.y * CELL_H) / RADIUS / 2 + 0.5;
      const gather = ease((t - 0.12 - 0.08 * (1 - low) - 0.04 * o.a) / 0.15);
      const leave = ease((t - end - 0.09 * low - 0.05 * o.b) / 0.14);
      const m = gather * (1 - leave);
      // Where this point is while it is steam: one of three trails, rising from the rim.
      const p = (o.a + drift * 4) % 1;
      const trail = (i % 3) - 1;
      const sx = cx + trail * 8 * (0.55 + 0.6 * p) + Math.sin(TAU * (p * 1.25 + drift * 2 + trail * 0.3)) * 3.6;
      const sy = h - p * (h - 2);
      const lift = leave < 1 ? 7 * Math.sin(Math.PI * leave) : 0;
      const x = sx + (cx + o.x * CELL_W - sx) * m;
      const y = sy + (cy + o.y * CELL_H - sy) * m - lift;
      const seen = i % 4 ? 0 : Math.min(1, Math.sin(Math.PI * p) * 1.3);
      const ch = m > 0.75 ? mark(o.lit) : m > 0.35 ? '+' : p < 0.35 ? ')' : p < 0.6 ? '(' : p < 0.82 ? ':' : '.';
      put(ch, cx + Math.round((x - cx) / CELL_W) * CELL_W, Math.round(y / CELL_H) * CELL_H, m > 0.75 ? tone(o.lit, tones) : tones[1], seen * (1 - m) + m * m);
    });
  };

  const tick = (now: number): void => {
    raf = 0;
    if (document.hidden || still.matches || !canvas.clientHeight) return;
    if (now - last >= 1000 / FPS) {
      time += Math.min(0.2, (now - last) / 1000);
      last = now;
      frame();
    }
    raf = requestAnimationFrame(tick);
  };
  const run = (): void => {
    if (!canvas.clientHeight) return;
    if (still.matches) frame();
    else if (!raf && !document.hidden) raf = requestAnimationFrame(tick);
  };
  const again = (): void => {
    if (time - from < rounds * ROUND) return;
    // Skip the wait at the start of a round: the pointer asked for the star.
    from = time - 0.1 * ROUND;
    rounds = 1;
  };

  // Also fires when the note steps aside (no size) and when it comes back.
  const sizer = new ResizeObserver(() => {
    const dpr = Math.min(3, window.devicePixelRatio || 1);
    canvas.width = canvas.clientWidth * dpr;
    canvas.height = canvas.clientHeight * dpr;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.font = `700 ${CELL_H}px 'Geist Mono',ui-monospace,monospace`;
    g.textAlign = 'center';
    g.textBaseline = 'middle';
    run();
  });
  sizer.observe(canvas);
  const theme = new MutationObserver(() => {
    if (still.matches) frame();
  });
  theme.observe(document.documentElement, { attributeFilter: ['data-theme'] });
  document.addEventListener('visibilitychange', run);
  still.addEventListener('change', run);
  card.addEventListener('pointerenter', again);
  return () => {
    if (raf) cancelAnimationFrame(raf);
    sizer.disconnect();
    theme.disconnect();
    document.removeEventListener('visibilitychange', run);
    still.removeEventListener('change', run);
  };
}
