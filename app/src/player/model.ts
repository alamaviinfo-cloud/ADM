// Rules of the film window: what is shown when, and what keys do. No page and no window in here.

export interface Adm {
  /** What can be watched, in parts of `size`: bytes, or milliseconds of a stream. `speed` counts the same. */
  ranges: { start: number; end: number }[];
  size: number | null;
  speed: number;
  status: "downloading" | "paused" | "failed" | "done" | "gone";
  error: string | null;
  /** The film asked for bytes that aren't there yet. */
  waiting: boolean;
}

export type Track = [id: number, name: string];

export interface Vlc {
  time: number;
  length: number;
  state: "nothing" | "opening" | "buffering" | "playing" | "paused" | "stopped" | "ended" | "error";
  /** A picture is drawn. */
  shows: boolean;
  volume: number;
  muted: boolean;
  rate: number;
  full: boolean;
  audio: Track[];
  audioId: number;
  subs: Track[];
  subId: number;
}

export type Does =
  | { do: "ready" | "drag" | "subfile" | "resume" | "retry" | "show" | "close" }
  | { do: "pause" | "mute" | "full" | "controls"; on: boolean }
  | { do: "seek"; ms: number }
  | { do: "volume" | "rate"; to: number }
  | { do: "audio" | "sub"; id: number };

const HIDE_AFTER = 3_000;
const STEP = 10_000;
/** Shorter stops happen at every jump; nobody has to be told. */
const STANDS = 600;
export const RATES = [0.5, 0.75, 1, 1.25, 1.5, 2];

export function shown(s: { now: number; moved: number; paused: boolean; held: boolean; says: boolean }): boolean {
  return s.paused || s.held || s.says || s.now - s.moved < HIDE_AFTER;
}

/** The filled parts of the line, from 0 to 1. Gaps nobody could see are closed. */
export function filled(ranges: Adm["ranges"], size: number | null): { from: number; to: number }[] {
  if (!size) return [];
  const all: { from: number; to: number }[] = [];
  for (const r of ranges) {
    const [from, to] = [r.start / size, Math.min(1, r.end / size)];
    const last = all.at(-1);
    if (last && from - last.to < 0.001) last.to = to;
    else all.push({ from, to });
  }
  return all;
}

export type Message = "preparing" | "here" | "paused" | "failed" | "gone" | "cantOpen";

/** What is said over the film; `stands` is for how long it hasn't moved although it plays. */
export function message(adm: Adm, vlc: Vlc, stands: number, seekable: boolean): Message | null {
  if (adm.status === "gone") return "gone";
  if (vlc.state === "error") return "cantOpen";
  const missing = adm.waiting && (!vlc.shows || stands > STANDS);
  if (missing && (adm.status === "paused" || adm.status === "failed")) return adm.status;
  if (!vlc.shows) return vlc.state === "ended" || vlc.state === "stopped" ? null : "preparing";
  return missing && seekable ? "here" : missing ? "preparing" : null;
}

export interface Stands {
  time: number;
  since: number;
}

export function stuckSince(before: Stands, now: number, vlc: Vlc): Stands {
  const rests = vlc.state === "paused" || vlc.state === "ended" || vlc.state === "stopped";
  return rests || vlc.time !== before.time ? { time: vlc.time, since: now } : before;
}

export interface Slow {
  from: number | null;
  said: boolean;
  /** Minutes to wait, while it is being said. */
  minutes: number;
}

const LISTEN = 10_000;
const SAY_FOR = 12_000;

/** Says once that the download is slower than the film. */
export function slowNotice(before: Slow, now: number, adm: Adm, vlc: Vlc): Slow {
  if (before.said) {
    const over = before.minutes > 0 && now - (before.from ?? 0) > SAY_FOR;
    return over ? { ...before, minutes: 0 } : before;
  }
  const rests = { ...before, from: null };
  if (adm.status !== "downloading" || !adm.size || !vlc.length || !adm.speed || !vlc.shows) return rests;
  const have = adm.ranges.reduce((sum, r) => sum + r.end - r.start, 0);
  const wait = (adm.size - have) / adm.speed - (vlc.length - vlc.time) / 1000 / vlc.rate;
  if (wait < 60) return rests;
  if (before.from === null) return { ...before, from: now };
  if (now - before.from < LISTEN) return before;
  return { from: now, said: true, minutes: Math.ceil(wait / 60) };
}

/** How far one may jump, in milliseconds. Without ranges a site sends the file from its beginning
 *  only: a little less than what is there, since a film isn't equally big everywhere. */
export function reach(adm: Adm, vlc: Vlc, seekable: boolean): number {
  if (seekable || adm.status === "done") return Infinity;
  const first = adm.ranges[0];
  if (!first || first.start > 0 || !adm.size || !vlc.length) return vlc.time;
  return Math.max(vlc.time, (first.end / adm.size) * vlc.length * 0.9);
}

type Key = Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey">;

export function keyDoes(e: Key, vlc: Vlc): Does | null {
  const key = e.key.toLowerCase();
  if (e.metaKey) return key === "w" || key === "q" ? { do: "close" } : null;
  if (e.ctrlKey || e.altKey) return null;
  switch (key) {
    case " ":
      return { do: "pause", on: vlc.state !== "paused" && vlc.state !== "ended" };
    case "arrowleft":
      return { do: "seek", ms: Math.max(0, vlc.time - STEP) };
    case "arrowright":
      return { do: "seek", ms: Math.min(vlc.length || Infinity, vlc.time + STEP) };
    case "arrowup":
      return { do: "volume", to: Math.min(100, vlc.volume + 5) };
    case "arrowdown":
      return { do: "volume", to: Math.max(0, vlc.volume - 5) };
    case "f":
      return { do: "full", on: !vlc.full };
    case "m":
      return { do: "mute", on: !vlc.muted };
    case "escape":
      return vlc.full ? { do: "full", on: false } : null;
    default:
      return null;
  }
}

/** `12:40`; with the film's length as `like`, as long as that one is written. */
export function clock(ms: number, like = ms): string {
  const all = Math.floor(ms / 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  const [h, m, s] = [Math.floor(all / 3600), Math.floor(all / 60) % 60, all % 60];
  return like >= 3_600_000 ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`;
}
