// Value noise for drawn backdrops: the Overview head and the chat backgrounds.

/** Seeded value noise, so a drawing looks the same on every load. */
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

export const { noise, fbm } = makeNoise();
