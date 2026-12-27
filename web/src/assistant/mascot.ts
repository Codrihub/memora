// Mnemo's mascot. The mark itself never changes: at rest it is the plain icon, and while Mnemo is at
// something the icon flows into a small robot, then into a picture of what it does (a thought, a
// looking glass, a pencil) and back into the icon, over and over. <mn-face> does it by itself
// wherever it stands; its `mood` says what for.
//
// Everything that moves is a number that eases after a target, so nothing ever jumps, however often
// the mood changes. It draws only while it is seen and has something to do.

export type Mood = 'think' | 'work' | 'write' | 'ask' | 'happy' | 'oops';
type Shape = 'icon' | 'pet' | 'think' | 'work' | 'write' | 'note';
/** What the robot does; a mood is one thing, a round goes through several. */
type Doing = Mood | 'read' | 'edit' | 'joy';

/** Each shape is one line in five parts: the left side, the turn at its top, the middle, the other
 *  turn and the right side. A part of one flows into the same part of the next, so the legs of the
 *  icon stay where they are and become the sides of the robot, while its bowl rises to be the top. */
const PARTS: Record<Shape, string[]> = {
  icon: ['M4 18v-8', 'M4 10a2.6 2.6 0 0 1 5.2 0', 'M9.2 10v4.2a2.8 2.8 0 0 0 5.6 0V10', 'M14.8 10a2.6 2.6 0 0 1 5.2 0', 'M20 10v8'],
  // The body of a small robot, open below, where its feet are.
  pet: ['M6.6 18.4a2.6 2.6 0 0 1-2.6-2.6v-5', 'M4 10.8a4.2 4.2 0 0 1 4.2-4.2', 'M8.2 6.6h7.6', 'M15.8 6.6a4.2 4.2 0 0 1 4.2 4.2', 'M20 10.8v5a2.6 2.6 0 0 1-2.6 2.6'],
  think: ['M12 18.6H7.5a4 4 0 0 1-3.95-4.6', 'M3.55 14a4 4 0 0 1 3.35-3.36', 'M6.9 10.64a5.4 5.4 0 0 1 10.3-1.2', 'M17.2 9.44A4.6 4.6 0 0 1 21.1 14', 'M21.1 14a4.6 4.6 0 0 1-4.5 4.6H12'],
  // The handle grows out of the right side and back into it.
  work: ['M10.7 17.6a6.5 6.5 0 0 1-6.5-6.5', 'M4.2 11.1a6.5 6.5 0 0 1 3.25-5.63', 'M7.45 5.47a6.5 6.5 0 0 1 6.5 0', 'M13.95 5.47a6.5 6.5 0 0 1 1.346 10.226', 'M15.296 15.696L20 20.4L15.296 15.696A6.5 6.5 0 0 1 10.7 17.6'],
  write: ['M4.5 19.5l1.1-4.3L10.65 10.15', 'M10.65 10.15L15.7 5.1', 'M15.7 5.1a2.05 2.05 0 0 1 2.9 0l.3.3a2.05 2.05 0 0 1 0 2.9', 'M18.9 8.3L13.85 13.35', 'M13.85 13.35L8.8 18.4L4.5 19.5'],
  note: ['M12 20H7.4a1.9 1.9 0 0 1-1.9-1.9V12', 'M5.5 12V5.9A1.9 1.9 0 0 1 7.4 4', 'M7.4 4h9.2', 'M16.6 4a1.9 1.9 0 0 1 1.9 1.9V12', 'M18.5 12v6.1a1.9 1.9 0 0 1-1.9 1.9H12'],
};
/** The whole line, for when nothing moves. */
const LINE = Object.fromEntries(Object.entries(PARTS).map(([k, p]) => [k, p[0] + p.slice(1).map((x) => x.replace(/^M[\d.]+ [\d.]+/, '')).join('')])) as Record<Shape, string>;

const EACH = 32;
const DOTS = EACH * 5;
const NS = 'http://www.w3.org/2000/svg';
const sampled = new Map<Shape, Float32Array>();

/** Points at even steps along each part of a shape. */
function points(s: Shape): Float32Array {
  let a = sampled.get(s);
  if (a) return a;
  a = new Float32Array(DOTS * 2);
  PARTS[s].forEach((d, k) => {
    const p = document.createElementNS(NS, 'path');
    p.setAttribute('d', d);
    const len = p.getTotalLength();
    for (let i = 0; i < EACH; i++) {
      const q = p.getPointAtLength((len * i) / (EACH - 1));
      a![(k * EACH + i) * 2] = q.x;
      a![(k * EACH + i) * 2 + 1] = q.y;
    }
  });
  sampled.set(s, a);
  return a;
}

/** How long one shape takes to flow into the next: at work it is brisk, at rest it takes its time. */
const MORPH = { work: 0.6, rest: 0.95 };
type Step = [Shape, number, Doing?];
/** What a Mnemo at something goes through, in seconds, the same whatever the job is, so there is
 *  always something new to see. Every face keeps the same time. */
const ROUND: Step[] = [
  ['icon', 0.9],
  ['pet', 1.8, 'think'],
  ['pet', 1.6, 'write'],
  ['think', 1.3],
  ['pet', 1.9, 'work'],
  ['pet', 1.5, 'read'],
  ['write', 1.2],
  ['pet', 1.9, 'edit'],
  ['pet', 1.2, 'joy'],
  ['note', 1.5],
];
/** The welcome screen, from the moment it opens: the icon, then the robot for a good while. */
const REST: Step[] = [
  ['icon', 1.1],
  ['pet', 21.2],
];

/** What it can hold or have around it. */
type Prop = 'thought' | 'glass' | 'pencil' | 'paper' | 'question' | 'drop' | 'burst' | 'sleep';
const PROPS: Prop[] = ['thought', 'glass', 'pencil', 'paper', 'question', 'drop', 'burst', 'sleep'];

/** Where everything is, or should be: the body, the eyes, the arms (0 hangs, 110 is up), the feet,
 *  and how much of the robot shows. */
interface Pose {
  x: number;
  y: number;
  turn: number;
  wide: number;
  tall: number;
  ex: number;
  ey: number;
  /** How far each eye is open. */
  l: number;
  r: number;
  left: number;
  right: number;
  /** How high each foot is off the ground. */
  fl: number;
  fr: number;
  pet: number;
  smile: number;
  dots: number;
  spark: number;
  /** The spark is the plus of the icon (1) or the diamond of the robot (0). */
  plus: number;
  /** Turns of the spark, in degrees a second. */
  spin: number;
  /** The light on its chest, from 0 to 1 along its slot. */
  light: number;
  talk: number;
  /** The lines on the note. */
  text: number;
}
/** How fast each goes after its target, per second. */
const PACE: Pose = { x: 14, y: 16, turn: 9, wide: 16, tall: 16, ex: 11, ey: 11, l: 26, r: 26, left: 15, right: 15, fl: 22, fr: 22, pet: 9, smile: 13, dots: 12, spark: 12, plus: 7, spin: 4, light: 12, talk: 14, text: 12 };
const KEYS = Object.keys(PACE) as (keyof Pose)[];
type Aim = Pose & { prop: Prop | null; with: Prop | null };
const calm = (): Aim => ({ x: 0, y: 0, turn: 0, wide: 1, tall: 1, ex: 0, ey: 0, l: 1, r: 1, left: 0, right: 0, fl: 0, fr: 0, pet: 0, smile: 0, dots: 0, spark: 1, plus: 0, spin: 0, light: 0.5, talk: 0, text: 0, prop: null, with: null });

const { sin, cos, abs, exp, PI, max, min, round, floor } = Math;
/** 0 to 1 and back to 0 while `t` runs from `a` to `b`, soft at both ends. */
const bump = (t: number, a: number, b: number): number => (t <= a || t >= b ? 0 : sin((PI * (t - a)) / (b - a)) ** 2);
/** 1 between `a` and `b`. */
const hold = (t: number, a: number, b: number): number => (t > a && t < b ? 1 : 0);

/** A hop: down first, up, and a soft landing. `u` runs from 0 to 1. */
function hop(p: Aim, u: number, high: number): void {
  if (u <= 0 || u >= 1) return;
  const crouch = bump(u, 0, 0.3) + bump(u, 0.78, 1);
  const air = u > 0.2 && u < 0.85 ? sin((PI * (u - 0.2)) / 0.65) : 0;
  p.y -= air * high;
  p.tall += air * 0.06 - crouch * 0.14;
  p.wide += crouch * 0.1 - air * 0.04;
}

const shut = (p: Aim, v = 0.05): void => void (p.l = p.r = v);

/** What it does while it waits, one thing after the other. */
const PASTIMES: ((p: Aim, t: number) => void)[] = [
  // Waves.
  (p, t) => {
    const up = hold(t, 0.1, 2.7);
    p.right = up * (96 + 22 * sin(t * 11));
    p.turn = up * -4;
    p.smile = up;
  },
  // Looks left, then right, on its toes.
  (p, t) => {
    p.ex = -1.2 * hold(t, 0.3, 1.4) + 1.2 * hold(t, 1.6, 2.8);
    p.turn = p.ex * 2.5;
    p.left = 45 * hold(t, 0.3, 1.4);
    p.right = 45 * hold(t, 1.6, 2.8);
  },
  // Reads a note.
  (p, t) => {
    const on = hold(t, 0.1, 3.2);
    p.prop = on ? 'paper' : null;
    p.left = p.right = on * 22;
    p.ey = on * 1;
    p.ex = on * 0.9 * sin(t * 4);
  },
  // Hops twice.
  (p, t) => {
    hop(p, (t - 0.4) / 0.75, 2.6);
    hop(p, (t - 1.2) / 0.75, 1.8);
    p.left = p.right = 60 * (bump(t, 0.4, 1.2) + bump(t, 1.2, 1.9));
    p.fl = p.fr = -0.5 * (bump(t, 0.5, 1.1) + bump(t, 1.3, 1.8));
  },
  // Winks.
  (p, t) => {
    const on = hold(t, 0.4, 2.4);
    p.turn = on * 7;
    p.right = on * 62;
    if (hold(t, 0.9, 1.5)) p.r = 0.05;
    p.spin = on * 220;
  },
  // Sways as if to a song.
  (p, t) => {
    const on = hold(t, 0.1, 3.2);
    const s = sin(t * 5);
    p.turn = on * 7 * s;
    p.left = on * (35 + 30 * s);
    p.right = on * (35 - 30 * s);
    p.y -= on * 0.4 * abs(s);
    p.fl = on * max(0, s) * 0.9;
    p.fr = on * max(0, -s) * 0.9;
    p.smile = on;
  },
  // Has an idea.
  (p, t) => {
    const on = hold(t, 0.3, 2.9);
    p.prop = on ? 'thought' : null;
    p.ey = on * -1.1;
    p.ex = on * 0.9;
    p.right = on * (84 + 8 * sin(t * 9));
    p.spin = on * 160;
  },
  // Stretches.
  (p, t) => {
    const up = bump(t, 0.3, 3);
    p.left = p.right = 108 * up;
    p.tall += 0.09 * up;
    p.wide -= 0.04 * up;
    if (hold(t, 1, 2.3)) shut(p);
  },
  // Leans in to see better.
  (p, t) => {
    const on = hold(t, 0.2, 3);
    p.prop = on ? 'glass' : null;
    p.right = on * (52 + 10 * sin(t * 2.4));
    p.ex = on * (0.7 + 0.5 * sin(t * 2.4));
    p.ey = on * 0.4;
    p.turn = on * 5;
  },
  // Nods off, and wakes with a start.
  (p, t) => {
    const on = hold(t, 0.1, 2.5);
    p.prop = on ? 'sleep' : null;
    if (on) shut(p);
    p.turn = on * (4 + 3 * sin(t * 2));
    p.y += on * 0.3;
    p.tall -= on * 0.05;
    hop(p, (t - 2.55) / 0.6, 1.3);
  },
];
const PASTIME = 3.45;

/** The robot at something. `t` is the time on the clock, `since` since this mood began. */
function act(p: Aim, mood: Doing | null, t: number, since: number): void {
  p.pet = 1;
  p.tall += 0.022 * sin(t * 2.6);
  p.wide -= 0.012 * sin(t * 2.6);
  // Blinks, now and then twice.
  const b = t % 7.3;
  if (hold(b, 2, 2.12) || hold(b, 5.1, 5.22) || hold(b, 5.42, 5.54)) shut(p);
  if (mood === 'think') {
    // A hand at its head, eyes up, from one side to the other, and a thought that rises.
    p.prop = 'thought';
    p.ex = 1.1 * sin(t * 1.5);
    p.ey = -1.1;
    p.turn = 5 * sin(t * 1.5);
    p.right = 84 + 9 * sin(t * 9);
    p.left = 12;
    p.spin = 120;
    p.light = 0.5 + 0.5 * sin(t * 1.5);
    p.x = -0.8;
  } else if (mood === 'work') {
    // Runs with its looking glass, and looks where it points.
    const s = sin(t * 8);
    p.prop = 'glass';
    p.ex = 0.5 + 0.8 * sin(t * 2.2);
    p.x = -0.8 + 0.8 * sin(t * 2.2);
    p.turn = 4 + 3 * sin(t * 2.2);
    p.y -= 0.55 * abs(s);
    p.fl = max(0, s) * 1.3;
    p.fr = max(0, -s) * 1.3;
    p.left = 40 + 34 * s;
    p.right = 56 + 12 * sin(t * 2.2);
    p.light = (t * 0.9) % 1;
  } else if (mood === 'write') {
    // Follows its own pencil along the line.
    p.prop = 'pencil';
    p.ex = 0.4 + 0.8 * sin(t * 2.1);
    p.ey = 1;
    p.turn = 4 + 2 * sin(t * 2.1);
    p.right = 14 + 9 * sin(t * 15);
    p.left = 10;
    p.y += 0.15 * sin(t * 6.5);
    p.x = -1.4 + 0.5 * sin(t * 2.1);
    p.light = (t * 0.67) % 1;
  } else if (mood === 'read') {
    // Holds a note and follows its lines.
    p.prop = 'paper';
    p.left = p.right = 22;
    p.ex = 1 * sin(t * 6);
    p.ey = 1;
    p.turn = 2 * sin(t * 2);
  } else if (mood === 'edit') {
    // A note in one hand, the pencil in the other.
    p.prop = 'paper';
    p.with = 'pencil';
    p.left = 24;
    p.right = 30 + 14 * sin(t * 14);
    p.ex = 0.4 + 0.5 * sin(t * 4);
    p.ey = 1;
    p.turn = 3 + 2 * sin(t * 3);
    p.light = (t * 0.9) % 1;
  } else if (mood === 'joy') {
    hop(p, since / 0.7, 2.4);
    p.left = p.right = 90 * bump(since, 0, 0.9);
    p.smile = 1;
    p.spin = 300;
  } else if (mood === 'ask') {
    p.prop = 'question';
    p.turn = 7 * sin(t * 2);
    p.right = 92 + 12 * sin(t * 7);
    p.ey = -0.5;
  } else if (mood === 'happy') {
    hop(p, (since - 0.45) / 0.7, 3.2);
    hop(p, (since - 1.2) / 0.7, 2.4);
    p.left = p.right = 98 + 14 * sin(t * 14);
    p.smile = 1;
    p.spin = 400;
    p.prop = since > 0.35 ? 'burst' : null;
  } else if (mood === 'oops') {
    p.prop = 'drop';
    p.x = 1.2 * sin(since * 20) * exp(-since * 2.2);
    p.l = p.r = 0.16;
    p.ey = 0.8;
    p.tall -= 0.04;
  } else PASTIMES[floor(since / PASTIME) % PASTIMES.length](p, since % PASTIME);
}

const still = (): boolean => window.matchMedia('(prefers-reduced-motion: reduce)').matches;
/** Starts and ends without a jerk: speed and its change are both nothing there. */
const ease = (x: number): number => x * x * x * (x * (x * 6 - 15) + 10);
const n2 = (v: number): string => v.toFixed(2);

const part = (p: string, tag: string, at: string): string => `<${tag} data-p="${p}" ${at}/>`;
const DRAWING = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round">
${part('shade', 'ellipse', 'class="mm-v" cx="12" cy="21.9" rx="6.2" ry=".8"')}
<g data-p="body">
<g data-p="ears" class="mm-f"><rect x="1.5" y="9.5" width="3" height="4.6" rx="1.4"/><rect x="19.5" y="9.5" width="3" height="4.6" rx="1.4"/></g>
${part('left', 'path', 'stroke-width="1.9" d=""')}${part('lhand', 'circle', 'class="mm-f" r="0"')}
${part('feet', 'path', 'stroke-width="2.7" d=""')}${part('stem', 'path', 'stroke-width="1.1" d=""')}
${part('line', 'path', `fill="currentColor" fill-opacity="0" d="${LINE.icon}"`)}
<g data-p="spark">${part('plus', 'path', 'd="M12 2.8v2.6M10.7 4.1h2.6"')}${part('gem', 'path', 'fill="currentColor" stroke-width="1.2" d="M12 2.7l1.4 1.4L12 5.5l-1.4-1.4z"')}</g>
<g data-p="face"><rect class="mm-v" x="6.2" y="8.8" width="11.6" height="7" rx="3.2"/><path class="mm-x mm-w" d="M8.1 10.7q.4-.7 1.2-.8"/>
<g data-p="eyes" class="mm-i"><g data-p="lids">${part('leye', 'rect', 'x="8.35" y="10.9" width="1.8" height="2.9" rx=".9"')}${part('reye', 'rect', 'x="13.85" y="10.9" width="1.8" height="2.9" rx=".9"')}</g>
${part('joy', 'path', 'class="mm-n" d="M7.95 12.9q1.3-2 2.6 0M13.45 12.9q1.3-2 2.6 0"')}</g>${part('mouth', 'ellipse', 'class="mm-i" cx="12" cy="14.5" rx=".95" ry=".2"')}
<g class="mm-x"><rect class="mm-v" x="9.9" y="17.05" width="4.2" height="1.1" rx=".55"/>${part('light', 'circle', 'class="mm-i" cx="12" cy="17.6" r=".55"')}</g></g>
<g data-p="paper"><rect class="mm-i" x="7.7" y="14.9" width="8.6" height="6.2" rx="1"/><path class="mm-k" d="M9.4 16.9h5.2M9.4 18.3h5.2M9.4 19.7h3"/></g>
${part('right', 'path', 'stroke-width="1.9" d=""')}${part('rhand', 'circle', 'class="mm-f" r="0"')}
<g data-p="glass"><path stroke-width="1.3" d="M0 0L1.5-1.5"/><circle class="mm-l" cx="3.2" cy="-3.2" r="2.3"/></g>
<g data-p="pencil"><path class="mm-f" d="M-2.5 3.1l.5-1.9L2.6-3.4l1.4 1.4L-.6 2.6z"/></g>
</g>
${part('lines', 'path', 'class="mm-x" stroke-width="1.1" pathLength="1" d="M17.5 21.9h6.2"')}
<g data-p="thought" class="mm-f"><circle cx="20.8" cy="5.4" r=".75"/><circle cx="22.5" cy="2.9" r="1.15"/><circle cx="25" cy="-.6" r="1.9"/></g>
<g data-p="question"><path stroke-width="1.5" d="M20.9 1.3a1.9 1.9 0 1 1 2.5 1.8c-.5.2-.6.5-.6 1.1M22.8 6.1v.05"/></g>
${part('drop', 'path', 'class="mm-f" d="M21.5 5.5c.9 1.2 1.3 1.9 1.3 2.5a1.3 1.3 0 0 1-2.6 0c0-.6.4-1.3 1.3-2.5z"')}
<g data-p="burst" class="mm-f">${[0, 1, 2, 3, 4, 5].map(() => '<circle r=".75"/>').join('')}</g>
<g data-p="sleep"><path stroke-width="1.1" d="M20.3 4.6h1.8l-1.8 2h1.8"/><path stroke-width="1.2" d="M22.6-.4h2.4l-2.4 2.7h2.4"/></g>
<g data-p="text"><path stroke-width="1.5" pathLength="1" d="M8.8 8.6h6.4"/><path stroke-width="1.5" pathLength="1" d="M8.8 12h6.4"/><path stroke-width="1.5" pathLength="1" d="M8.8 15.4h3.6"/></g>
${['8.4', '12', '15.6'].map((x) => part('dot', 'circle', `cx="${x}" cy="13.9" r="1.05"`)).join('')}
</svg>`;
type Bits = Record<
  'shade' | 'body' | 'ears' | 'left' | 'right' | 'lhand' | 'rhand' | 'feet' | 'stem' | 'line' | 'spark' | 'plus' | 'gem' | 'face' | 'eyes' | 'lids' | 'leye' | 'reye' | 'joy' | 'mouth' | 'light' | 'lines' | 'text' | Prop,
  SVGElement
>;

class Face extends HTMLElement {
  static observedAttributes = ['mood'];
  private el!: Bits;
  private dots: SVGElement[] = [];
  private kids!: Record<'thought' | 'burst' | 'sleep' | 'text', SVGElement[]>;
  private timer = 0;
  private frame = 0;
  private last = 0;
  private born = 0;
  private talkTo = 0;
  private now: Pose = { ...calm(), plus: 1 };
  private held = Object.fromEntries(PROPS.map((p) => [p, 0])) as Record<Prop, number>;
  private twirl = 0;
  private shape: Shape = 'icon';
  private from: Float32Array | null = null;
  private drawn: Float32Array | null = null;
  private morphAt = 0;
  private pace = MORPH.rest;
  /** What the robot does in this step of the round, and since when. */
  private doing: Doing | null = null;
  private doingAt = 0;
  /** How full the body is, now and when the flow began: it goes with the line, not after it. */
  private full = 0;
  private wasFull = 0;
  private gaze: [number, number, number] = [0, 0, 0];
  private follow: ((e: PointerEvent) => void) | null = null;

  connectedCallback(): void {
    this.born = performance.now() / 1000;
    if (!this.el) {
      this.setAttribute('aria-hidden', 'true');
      this.innerHTML = DRAWING;
      const el: Partial<Record<string, SVGElement>> = {};
      this.querySelectorAll<SVGElement>('[data-p]').forEach((x) => (el[x.dataset.p!] = x));
      this.el = el as Bits;
      this.dots = [...this.querySelectorAll<SVGElement>('[data-p=dot]')];
      const kids = (p: Prop | 'text'): SVGElement[] => [...this.el[p].children] as SVGElement[];
      this.kids = { thought: kids('thought'), burst: kids('burst'), sleep: kids('sleep'), text: kids('text') };
      this.paint(this.born);
    }
    if (still()) return;
    // Drawn again in the middle of a round (a list that repaints): it goes on from there.
    const [s, , doing] = this.next();
    this.doing = doing;
    this.doingAt = this.born;
    if (s !== 'icon') {
      this.settle(s);
      this.morphAt = this.born - 9;
      this.now = this.aim(this.born);
    }
    if (this.hasAttribute('rest')) this.watch();
    this.wake();
  }

  disconnectedCallback(): void {
    window.clearTimeout(this.timer);
    cancelAnimationFrame(this.frame);
    this.frame = 0;
    if (this.follow) document.removeEventListener('pointermove', this.follow);
    this.follow = null;
  }

  attributeChangedCallback(_n: string, was: string | null, now: string | null): void {
    if (!this.el || !this.isConnected || was === now || still()) return;
    this.wake();
  }

  /** Its mouth moves for as long as `text` takes to say. */
  speak(text: string): void {
    this.talkTo = performance.now() / 1000 + 0.35 + min(3.2, text.length * 0.05);
  }

  private mood(): Mood | null {
    return this.getAttribute('mood') as Mood | null;
  }

  /** The shape it should have now, for how long yet (0: until told otherwise), and what the robot does. */
  private next(): [Shape, number, Doing | null] {
    const mood = this.mood();
    if (mood === 'ask' || mood === 'happy' || mood === 'oops') return ['pet', 0, mood];
    const steps = mood ? ROUND : this.hasAttribute('rest') ? REST : null;
    if (!steps) return ['icon', 0, null];
    const t = performance.now() / 1000;
    let at = (mood ? t : t - this.born) % steps.reduce((n, r) => n + r[1], 0);
    for (const [shape, s, doing] of steps) {
      if (at < s) return [shape, s - at, doing || null];
      at -= s;
    }
    return ['icon', 0, null];
  }

  private wake(): void {
    window.clearTimeout(this.timer);
    if (this.frame) return;
    this.last = 0;
    this.frame = requestAnimationFrame(this.tick);
  }

  private tick = (ms: number): void => {
    this.frame = 0;
    const t = ms / 1000;
    // Nobody sees it: look again in a while.
    const box = this.getClientRects()[0];
    if (!box) {
      this.timer = window.setTimeout(() => this.wake(), 900);
      return;
    }
    // Small: only what can still be made out.
    this.classList.toggle('mm-small', box.width < 30);
    const dt = this.last ? min(0.05, t - this.last) : 0.016;
    this.last = t;
    const [shape, left, doing] = this.next();
    if (doing !== this.doing) {
      this.doing = doing;
      this.doingAt = t;
    }
    if (shape !== this.shape) this.flow(shape, t);
    const brisk = this.mood() ? 1.4 : 1;
    const aim = this.aim(t);
    let off = 0;
    for (const k of KEYS) {
      const d = aim[k] - this.now[k];
      this.now[k] += d * (1 - exp(-dt * brisk * PACE[k]));
      if (k !== 'light') off = max(off, abs(d));
    }
    for (const k of PROPS) {
      const d = (aim.prop === k || aim.with === k ? 1 : 0) - this.held[k];
      this.held[k] += d * (1 - exp(-dt * brisk * 8));
      off = max(off, abs(d));
    }
    // The spark turns, and comes to rest upright (it looks the same every quarter).
    this.twirl += this.now.spin * dt;
    if (!aim.spin) this.twirl += (round(this.twirl / 90) * 90 - this.twirl) * (1 - exp(-dt * 6));
    this.paint(t);
    // The icon at rest needs no drawing until its next turn.
    if (this.shape === 'icon' && !this.from && !this.mood() && off < 0.004) {
      if (left) this.timer = window.setTimeout(() => this.wake(), left * 1000);
      return;
    }
    this.frame = requestAnimationFrame(this.tick);
  };

  private settle(s: Shape): void {
    this.shape = s;
    this.dataset.shape = s;
    this.from = null;
    this.drawn = points(s);
    this.full = s === 'pet' ? 1 : 0;
    this.el.line.setAttribute('d', LINE[s]);
  }

  /** Begin to flow into `to`, from whatever is on screen. */
  private flow(to: Shape, t: number): void {
    this.from = Float32Array.from(this.drawn || points(this.shape));
    this.drawn = new Float32Array(DOTS * 2);
    this.wasFull = this.full;
    this.shape = to;
    this.dataset.shape = to;
    this.morphAt = t;
    this.pace = this.mood() ? MORPH.work : MORPH.rest;
  }

  /** Where everything should be at `t`. */
  private aim(t: number): Aim {
    const p = calm();
    const mood = this.mood();
    const into = this.from ? (t - this.morphAt) / this.pace : 1;
    // Between two shapes it gathers itself a little.
    const gather = bump(into, 0, 1);
    p.tall -= 0.045 * gather;
    p.wide += 0.02 * gather;
    if (this.shape === 'pet') {
      if (into > 0.5) act(p, this.doing, t, max(0, t - (this.doing ? this.doingAt : this.born + REST[0][1] + 0.5)));
      if (t < this.talkTo) p.talk = 1;
      // It wakes up when it is whole: the eyes open last.
      if (t - this.morphAt < this.pace * 1.12) shut(p);
      const [gx, gy, at] = this.gaze;
      if (!mood && !p.prop && t - at < 4) {
        p.ex = gx;
        p.ey = gy;
        p.turn += gx * 2;
      }
    } else if (this.shape === 'icon') {
      p.plus = 1;
      if (mood) p.y = 0.35 * sin(t * 3);
    } else {
      p.spark = 0;
      if (this.shape === 'think') {
        p.dots = into > 0.75 ? 1 : 0;
        p.y = 0.7 * sin(t * 2.2);
        p.x = 0.5 * sin(t * 1.1);
      } else if (this.shape === 'work') {
        p.x = 1.7 * cos(t * 2.8);
        p.y = 1.3 * sin(t * 2.8);
        p.turn = 5 * sin(t * 2.8);
      } else if (this.shape === 'note') {
        p.text = into > 0.7 ? 1 : 0;
        p.y = 0.5 * sin(t * 2.4);
        p.turn = 3 * sin(t * 2.4);
      } else {
        p.x = 1.8 * sin(t * 2.4);
        p.y = 0.5 * sin(t * 12);
        p.turn = 5 * sin(t * 12);
      }
    }
    return p;
  }

  private paint(t: number): void {
    const { now: p, el, held } = this;
    if (this.from && this.drawn) {
      const x = (t - this.morphAt) / this.pace;
      if (x >= 1) this.settle(this.shape);
      else {
        const k = ease(max(0, x));
        const to = points(this.shape);
        let d = '';
        for (let i = 0; i < to.length; i += 2) {
          this.drawn[i] = this.from[i] + (to[i] - this.from[i]) * k;
          this.drawn[i + 1] = this.from[i + 1] + (to[i + 1] - this.from[i + 1]) * k;
          d += (i ? 'L' : 'M') + n2(this.drawn[i]) + ' ' + n2(this.drawn[i + 1]);
        }
        this.full = this.wasFull + ((this.shape === 'pet' ? 1 : 0) - this.wasFull) * k;
        el.line.setAttribute('d', d);
      }
    }
    const move = (e: SVGElement, v: string): void => e.setAttribute('transform', v);
    const show = (e: SVGElement, v: number): void => void (e.style.opacity = n2(max(0, min(1, v))));
    /** Scale by `sx`, `sy` around a point. */
    const about = (x: number, y: number, sx: number, sy = sx): string => `translate(${x} ${y}) scale(${sx.toFixed(3)} ${sy.toFixed(3)}) translate(${-x} ${-y})`;
    // The parts of the robot grow out of the body, and back into it.
    const grown = max(0, min(1, p.pet));
    // With arms and ears it is wider than the icon: a little smaller, so all of it has room.
    const size = 1 - 0.13 * grown;
    move(el.body, `translate(${n2(12 + p.x)} ${n2(20.6 + p.y)}) rotate(${n2(p.turn)}) scale(${(p.wide * size).toFixed(3)} ${(p.tall * size).toFixed(3)}) translate(-12 -20.6)`);
    // Its shadow stays on the ground and shrinks while it is in the air.
    show(el.shade, grown * (0.2 + 0.03 * min(0, p.y)));
    move(el.shade, `translate(${n2(p.x)} 0) ${about(12, 21.9, grown * (1 + 0.09 * min(0, p.y)))}`);
    el.line.setAttribute('fill-opacity', n2(this.full));
    const top = 4.1 - 2.1 * p.pet;
    move(el.spark, `translate(12 ${n2(top)}) rotate(${n2(this.twirl)}) scale(${n2(p.spark)}) translate(-12 -4.1)`);
    // The plus of the icon draws in and is a small diamond on the robot.
    move(el.plus, about(12, 4.1, max(0, p.plus)));
    show(el.plus, p.plus * 3);
    move(el.gem, about(12, 4.1, 1 - p.plus));
    show(el.gem, (1 - p.plus) * 3);
    el.stem.setAttribute('d', `M12 5.8V${n2(min(5.8, top + 0.4))}`);
    show(el.stem, grown * 2);
    move(el.ears, about(12, 11.8, 0.7 + 0.3 * grown, 1));
    show(el.ears, grown * 3);
    show(el.face, grown * 1.6);
    move(el.face, about(12, 12.35, 0.55 + 0.45 * grown));
    move(el.eyes, `translate(${n2(p.ex)} ${n2(p.ey)})`);
    move(el.leye, about(9.25, 12.35, 1, p.l));
    move(el.reye, about(14.75, 12.35, 1, p.r));
    show(el.lids, p.smile > 0.5 ? 0 : 1);
    show(el.joy, p.smile > 0.5 ? 1 : 0);
    show(el.mouth, p.talk);
    el.mouth.setAttribute('ry', n2(0.14 + 0.5 * p.talk * abs(sin(t * 12) * cos(t * 4.3))));
    el.light.setAttribute('cx', n2(10.45 + 3.1 * p.light));
    const foot = (x: number, up: number): string => `M${x} 17.9V${n2(17.9 + 1.7 * grown - up)}`;
    show(el.feet, grown * 40);
    el.feet.setAttribute('d', foot(8.5, p.fl) + foot(15.5, p.fr));
    this.arm(el.left, el.lhand, -1, p.left, grown);
    const [hx, hy] = this.arm(el.right, el.rhand, 1, p.right, grown);

    const g = (k: Prop): number => max(0, held[k] < 0.01 ? 0 : held[k]) * grown;
    show(el.paper, g('paper') * 2);
    move(el.paper, `translate(0 ${n2(1.2 + 3 * (1 - g('paper')))}) ${about(12, 18, 0.6 + 0.4 * g('paper'))}`);
    show(el.glass, g('glass') * 2);
    move(el.glass, `translate(${n2(hx)} ${n2(hy)}) rotate(${n2(6 * sin(t * 3))}) scale(${n2(0.4 + 0.6 * g('glass'))})`);
    show(el.pencil, g('pencil') * 2);
    move(el.pencil, `translate(${n2(hx + 0.6)} ${n2(hy - 0.4)}) rotate(${n2(5 * sin(t * 15))}) scale(${n2(0.4 + 0.6 * g('pencil'))})`);
    // The line it writes: drawn, kept a moment, wiped.
    const w = (t * 0.67) % 1;
    show(el.lines, g('pencil') * (w > 0.85 ? (1 - w) / 0.15 : 1));
    el.lines.setAttribute('stroke-dasharray', `${n2(min(1, w / 0.75))} 2`);
    show(el.question, g('question') * 2);
    move(el.question, about(22.8, 4, 0.5 + 0.5 * g('question') + 0.07 * sin(t * 5)));
    const fall = (t * 0.7) % 1;
    show(el.drop, g('drop') * (1 - fall) * 1.6);
    move(el.drop, `translate(0 ${n2(4 * fall * fall)})`);
    show(el.thought, g('thought') * 3);
    this.kids.thought.forEach((c, i) => {
      // One after the other they come up, float, and go.
      const u = (t * 0.42) % 1;
      const s = bump(u, 0.08 + i * 0.1, 1.02) ** 0.45 * g('thought');
      move(c, `translate(${n2(0.35 * sin(t * 2 + i))} ${n2(0.5 * sin(t * 1.7 + i))}) ${about(+c.getAttribute('cx')!, +c.getAttribute('cy')!, s || 0)}`);
    });
    show(el.sleep, g('sleep') * 3);
    this.kids.sleep.forEach((c, i) => {
      const u = (t * 0.55 + i * 0.45) % 1;
      move(c, `translate(${n2(u * 1.2)} ${n2(-2.4 * u)})`);
      show(c, sin(PI * u));
    });
    const out = min(1, max(0, (t - this.doingAt - 0.75) / 1.1));
    show(el.burst, g('burst') * 3 * (1 - out));
    this.kids.burst.forEach((c, i) => {
      const a = (i * PI) / 3 + 0.5;
      const far = 8 + 7 * (1 - (1 - out) ** 3);
      move(c, `translate(${n2(12 + far * cos(a))} ${n2(12 + far * sin(a) + 3 * out * out)}) scale(${n2(1 - out * 0.6)})`);
    });

    // Three lines, written one after the other.
    show(el.text, p.text);
    const written = this.shape === 'note' ? max(0, (t - this.morphAt - this.pace * 0.7) / 0.75) * 3 : 3;
    this.kids.text.forEach((c, i) => c.setAttribute('stroke-dasharray', `${n2(max(0.001, min(1, written - i)))} 2`));
    this.dots.forEach((c, i) => {
      const up = max(0, sin(t * 5.2 - i * 0.9));
      move(c, `translate(0 ${n2(-1.4 * up * p.dots)})`);
      show(c, p.dots * (0.5 + 0.5 * up));
    });
  }

  /** An arm from its shoulder, `lift` degrees up from where it hangs, and the hand; says where that is. */
  private arm(el: SVGElement, hand: SVGElement, side: -1 | 1, lift: number, much: number): [number, number] {
    const a = ((56 - lift) * PI) / 180;
    const len = 4.4 * much;
    const x = 12 + side * 7.6;
    const hx = x + side * cos(a) * len;
    const hy = 14.9 + sin(a) * len;
    el.style.opacity = hand.style.opacity = much > 0.02 ? '1' : '0';
    el.setAttribute('d', `M${n2(x)} 14.9L${n2(hx)} ${n2(hy)}`);
    hand.setAttribute('cx', n2(hx));
    hand.setAttribute('cy', n2(hy));
    hand.setAttribute('r', n2(1.4 * much));
    return [hx, hy];
  }

  /** The eyes go after the mouse for a while. */
  private watch(): void {
    this.follow = (e) => {
      if (e.pointerType !== 'mouse') return;
      const r = this.getBoundingClientRect();
      const dx = e.clientX - r.left - r.width / 2;
      const dy = e.clientY - r.top - r.height / 2;
      const far = max(160, Math.hypot(dx, dy));
      this.gaze = [(dx / far) * 1.4, (dy / far) * 1.2, performance.now() / 1000];
    };
    document.addEventListener('pointermove', this.follow, { passive: true });
  }
}
if (!customElements.get('mn-face')) customElements.define('mn-face', Face);

/** `rest`: turns into the robot by itself now and then, and looks after the mouse. */
export const faceHTML = (mood: Mood | '' = '', rest = false): string => `<mn-face${mood ? ` mood="${mood}"` : ''}${rest ? ' rest' : ''}></mn-face>`;

/** Mnemo at work, small, for a line that says so (a schedule that runs). */
export const workingHTML = (): string => `<span class="mm-in">${faceHTML('work')}</span>`;

/** What the face in `el` is about; null: at rest. */
export function setMood(el: HTMLElement, mood: Mood | null): void {
  const f = el.querySelector('mn-face');
  if (!f) return;
  if (!mood) f.removeAttribute('mood');
  else if (f.getAttribute('mood') !== mood) f.setAttribute('mood', mood);
}

const moodOf = (el: HTMLElement): string => el.querySelector('mn-face')?.getAttribute('mood') || '';

/** The robot smiles for a moment, then it is the icon again. */
export function smile(el: HTMLElement, ms = 2700): void {
  setMood(el, 'happy');
  window.setTimeout(() => moodOf(el) === 'happy' && setMood(el, null), ms);
}

/** Say something from a cloud beside the robot of `el`, one line after the other. */
export function chatter(el: HTMLElement, lines: string[]): () => void {
  const box = document.createElement('span');
  box.className = 'mm-say';
  box.setAttribute('aria-hidden', 'true');
  box.innerHTML = '<i></i><i></i><b></b>';
  const text = box.querySelector('b')!;
  el.append(box);
  let at = 0;
  let timer = 0;
  const say = (): void => {
    window.clearTimeout(timer);
    if (!el.isConnected) return;
    if (document.hidden || !el.getClientRects().length) {
      timer = window.setTimeout(say, 1500);
      return;
    }
    box.classList.remove('on');
    timer = window.setTimeout(() => {
      text.textContent = lines[at++ % lines.length];
      el.querySelector<Face>('mn-face')?.speak(text.textContent);
      box.classList.add('on');
      timer = window.setTimeout(say, 7600);
    }, 320);
  };
  timer = window.setTimeout(say, 900);
  return say;
}

export const MASCOT_CSS = `
mn-face{display:block;width:100%;height:100%;--mm-ink:#083344;--mm-eye:#5eead4}
mn-face svg{display:block;width:100%;height:100%;overflow:visible}
.mm-in{display:inline-grid;flex:none;width:20px;height:20px;color:var(--accent)}
/* On the page itself the robot has the accent colour, and its eyes the colour of the page. */
:is(.mm-in,.mn-live) mn-face{--mm-ink:var(--surface-1);--mm-eye:currentColor}
/* Dark: the button and Mnemo's mark in lists are dark on bright, so the eyes are the bright part. */
:root:not([data-theme=light]) :is(.mnf-fab,.mn-badge:not(.xl)) mn-face{--mm-ink:var(--primary);--mm-eye:currentColor}
mn-face :is(.mm-v,.mm-i,.mm-f){stroke:none}
mn-face .mm-v{fill:var(--mm-ink)}
mn-face .mm-i{fill:var(--mm-eye)}
mn-face .mm-f{fill:currentColor}
mn-face .mm-n{fill:none;stroke:var(--mm-eye);stroke-width:1.3}
mn-face .mm-w{stroke:#fff;stroke-width:.7;opacity:.45}
mn-face .mm-k{stroke:var(--mm-ink);stroke-width:.8}
mn-face .mm-l{stroke-width:1.2;fill:var(--mm-eye);fill-opacity:.35}
mn-face [data-p=dot]{fill:currentColor;stroke:none}
mn-face.mm-small .mm-x{display:none}
.mm-say{position:absolute;inset-inline-start:calc(100% + 20px);bottom:46%;width:max-content;max-width:min(300px,34vw);padding:10px 14px;border-radius:18px;
  background:var(--surface-1);border:1px solid var(--line-strong);color:var(--fg);font-size:13.5px;line-height:1.45;text-align:start;
  opacity:0;transform:translate(-8px,8px) scale(.9);transform-origin:0 100%;transition:opacity .28s ease,transform .42s cubic-bezier(.2,.9,.3,1.2)}
.mm-say.on{opacity:1;transform:none}
.mm-say b{font-weight:500}
.mm-say i{position:absolute;border-radius:50%;background:var(--surface-1);border:1px solid var(--line-strong)}
.mm-say i:nth-child(1){width:9px;height:9px;inset-inline-start:-7px;bottom:-5px}
.mm-say i:nth-child(2){width:5px;height:5px;inset-inline-start:-14px;bottom:-11px}
[dir=rtl] .mm-say{transform-origin:100% 100%}
@media (max-width:760px){
  /* Above the mark, where the room is kept for it (styles.ts), so nothing moves when it speaks. */
  .mm-say{inset-inline-start:auto;left:50%;bottom:calc(100% + 16px);max-width:86vw;padding:8px 14px;font-size:13px;text-align:center;transform:translate(-50%,8px) scale(.92);transform-origin:50% 100%}
  .mm-say.on{transform:translate(-50%,0)}
  .mm-say i:nth-child(1){inset-inline-start:calc(50% - 5px);bottom:-6px}
  .mm-say i:nth-child(2){inset-inline-start:calc(50% - 2px);bottom:-13px}
}
@media (prefers-reduced-motion:reduce){.mm-say{transition:none}}
`;
