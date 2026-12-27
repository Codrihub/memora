// What changed between two texts, line by line. No DOM, so it is tested under Node.

export interface DiffLine {
  kind: 'add' | 'del' | 'ctx' | 'hunk';
  text: string;
}

/** Unchanged lines kept around a change. */
const AROUND = 3;
/** Above this many cells the middle is shown as one replaced block instead of matched line by line. */
const CELLS_MAX = 4_000_000;

const linesOf = (s: string): string[] => (s ? s.replace(/\r\n/g, '\n').replace(/\n$/, '').split('\n') : []);

/** Every line of both texts, in order, as kept, removed or added. */
function match(a: string[], b: string[]): DiffLine[] {
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (end < a.length - start && end < b.length - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  const x = a.slice(start, a.length - end);
  const y = b.slice(start, b.length - end);
  const out: DiffLine[] = a.slice(0, start).map((text) => ({ kind: 'ctx', text }));
  if (x.length * y.length > CELLS_MAX) {
    x.forEach((text) => out.push({ kind: 'del', text }));
    y.forEach((text) => out.push({ kind: 'add', text }));
  } else {
    // Longest common lines, counted from the end so the walk below reads forwards.
    const w = y.length + 1;
    const len = new Uint32Array((x.length + 1) * w);
    for (let i = x.length - 1; i >= 0; i--)
      for (let j = y.length - 1; j >= 0; j--)
        len[i * w + j] = x[i] === y[j] ? len[(i + 1) * w + j + 1] + 1 : Math.max(len[(i + 1) * w + j], len[i * w + j + 1]);
    let i = 0;
    let j = 0;
    while (i < x.length || j < y.length) {
      if (i < x.length && j < y.length && x[i] === y[j]) {
        out.push({ kind: 'ctx', text: x[i] });
        i++;
        j++;
      } else if (j >= y.length || (i < x.length && len[(i + 1) * w + j] >= len[i * w + j + 1])) out.push({ kind: 'del', text: x[i++] });
      else out.push({ kind: 'add', text: y[j++] });
    }
  }
  a.slice(a.length - end).forEach((text) => out.push({ kind: 'ctx', text }));
  return out;
}

/** The changes with a few lines around them; a `hunk` stands for the lines left out. */
export function lineDiff(before: string, after: string): DiffLine[] {
  const all = match(linesOf(before), linesOf(after));
  const near = new Uint8Array(all.length);
  all.forEach((l, i) => {
    if (l.kind !== 'ctx') near.fill(1, Math.max(0, i - AROUND), Math.min(all.length, i + AROUND + 1));
  });
  const out: DiffLine[] = [];
  let skipped = false;
  all.forEach((l, i) => {
    if (near[i]) {
      if (skipped) out.push({ kind: 'hunk', text: '' });
      out.push(l);
    }
    skipped = !near[i];
  });
  if (skipped && out.length) out.push({ kind: 'hunk', text: '' });
  return out;
}
