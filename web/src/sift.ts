// How every small list is searched (chats, tools, apps, tags, cards, folders, menus): all the words,
// in any order and wherever they stand, accents or not. A name written as one (`sonnet-claude`) is
// looked for as it is first. Only when nothing has them is a word taken
// apart, as the server does for notes (crates/core/src/near.rs): a slip of the finger, two words
// written as one, another form of the word. Pure: no DOM, no fetch.

/** Lower case, no accents, `_` and `-` as spaces. */
export const plain = (s: string): string =>
  s
    .normalize('NFD')
    .replace(/\p{M}/gu, '')
    .toLowerCase()
    .replace(/[\s_-]+/g, ' ')
    .trim();

const SHORTEST = 4;

/** Letters put in, left out, changed or swapped between `a` and `b`; more than `max` is `max + 1`. */
export function edits(a: string, b: string, max: number): number {
  const x = [...a];
  const y = [...b];
  if (Math.abs(x.length - y.length) > max) return max + 1;
  let before: number[] = [];
  let last = y.map((_, i) => i);
  last.push(y.length);
  for (let i = 1; i <= x.length; i++) {
    const row = [i];
    for (let j = 1; j <= y.length; j++) {
      row[j] = Math.min(last[j] + 1, row[j - 1] + 1, last[j - 1] + (x[i - 1] === y[j - 1] ? 0 : 1));
      if (i > 1 && j > 1 && x[i - 1] === y[j - 2] && x[i - 2] === y[j - 1]) row[j] = Math.min(row[j], before[j - 2] + 1);
    }
    if (Math.min(...row) > max) return max + 1;
    before = last;
    last = row;
  }
  return last[y.length];
}

/** How far `word` is from `there` (0 to 1, less is nearer), or -1 when they are different words. */
function far(word: string, there: string): number {
  const max = word.length <= 7 ? 1 : 2;
  const whole = edits(word, there, max);
  if (whole <= max) return whole * 0.2;
  // Still typing: the beginning of a longer word.
  if (there.length > word.length) {
    const start = edits(word, there.slice(0, word.length), 1);
    if (start <= 1) return 0.45;
  }
  // Another form: one inside of the other (`notes`, `note`; `pembayaran`, `bayar`).
  if (there.length >= SHORTEST && word.includes(there) && there.length * 2 >= word.length) return 0.5 + (1 - there.length / word.length) / 2;
  return -1;
}

/** The words of `query` as `texts` (already `plain`) have them: a word that stands nowhere becomes the
 *  nearest one that does, or stays. */
export function mend(query: string, texts: string[]): string[] {
  const words = plain(query).split(' ').filter(Boolean);
  let known: Set<string> | null = null;
  return words.flatMap((w) => {
    if (w.length < SHORTEST || /\d/.test(w) || texts.some((x) => x.includes(w))) return [w];
    known ??= new Set(texts.flatMap((x) => x.split(/[^\p{L}\p{N}]+/u)).filter((x) => x.length > 2));
    let best = '';
    let least = 2;
    for (const k of known) {
      const d = far(w, k);
      if (d >= 0 && (d < least || (d === least && k[0] === w[0] && best[0] !== w[0]))) [best, least] = [k, d];
    }
    if (best) return [best];
    for (let i = 3; i <= w.length - 3; i++) if (known.has(w.slice(0, i)) && known.has(w.slice(i))) return [w.slice(0, i), w.slice(i)];
    return [w];
  });
}

/** The items of `list` that `query` means, in their order; all of them without a query. */
export function sift<T>(list: readonly T[], query: string, text: (item: T) => string): T[] {
  const q = plain(query);
  if (!q) return [...list];
  const texts = list.map((x) => plain(text(x)));
  const having = (words: string[]): T[] => list.filter((_, i) => words.every((w) => texts[i].includes(w)));
  // One name, joined by its own signs: its words elsewhere are other names.
  if (q.includes(' ') && !/\s/.test(query.trim())) {
    const named = list.filter((_, i) => texts[i].includes(q));
    if (named.length) return named;
  }
  const exact = having(q.split(' '));
  return exact.length ? exact : having(mend(q, texts));
}

/** Whether `name`, or its last part after a `/`, is just what `query` says. */
export const isNamed = (name: string, query: string): boolean => {
  const q = plain(query);
  return !!q && (plain(name) === q || plain(name.split('/').pop() || '') === q);
};

/** Show the rows that `query` means, hide the others; how many show. */
export function siftRows(rows: Iterable<HTMLElement>, query: string, text: (row: HTMLElement) => string): number {
  const all = [...rows];
  const shown = new Set(sift(all, query, text));
  for (const r of all) r.hidden = !shown.has(r);
  return shown.size;
}
