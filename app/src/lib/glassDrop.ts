// The finished-download animation, as plain numbers: where everything is `t` milliseconds in.
// Three streams (ADM's mark) pour into a glass drop, and the file comes up out of the liquid.

/** All of it has come to rest by now. */
export const DROP_END = 3200;
/** How full the drop ends up, 0..1. */
export const DROP_LEVEL = 0.54;

export interface DropFrame {
  /** The part of the streams' way (0..1) that has liquid on it: from `tail` to `head`. */
  head: number;
  tail: number;
  level: number;
  /** Height of the waves in px. */
  wave: number;
  /** The file: 0 under the surface, 1 floating (a little over 1 while it bobs up). */
  file: number;
  check: number;
}

const part = (t: number, from: number, to: number) => Math.min(1, Math.max(0, (t - from) / (to - from)));
const smooth = (x: number) => x * x * (3 - 2 * x);
/** Goes past 1 and settles on it. */
const spring = (x: number) => (x <= 0 ? 0 : x >= 1 ? 1 : 1 - Math.cos(x * Math.PI * 2.5) * (1 - x) ** 2.2);

export function dropFrame(t: number): DropFrame {
  const calm = 1 - part(t, 1300, DROP_END);
  return {
    head: smooth(part(t, 0, 620)),
    tail: smooth(part(t, 820, 1420)),
    level: DROP_LEVEL * smooth(part(t, 420, 1500)),
    wave: 5 * part(t, 420, 700) * calm * calm,
    file: spring(part(t, 1150, 2500)),
    check: spring(part(t, 1750, 2500)),
  };
}

/** The liquid leaning to one side when the pointer pushes it: a damped swing. */
export interface Slosh {
  tilt: number;
  speed: number;
}

export function stepSlosh(s: Slosh, dt: number): Slosh {
  const d = Math.min(dt, 34) / 1000;
  const speed = (s.speed - s.tilt * 90 * d) * Math.exp(-2.6 * d);
  return { tilt: Math.max(-0.34, Math.min(0.34, s.tilt + speed * d)), speed };
}

export const isStill = (s: Slosh) => Math.abs(s.tilt) < 0.002 && Math.abs(s.speed) < 0.02;
