import { describe, expect, it } from "vitest";
import { clock, filled, keyDoes, message, reach, shown, slowNotice, stuckSince, type Adm, type Vlc } from "./model";

const MB = 1024 * 1024;
const adm = (a: Partial<Adm> = {}): Adm => ({ ranges: [], size: 1000 * MB, speed: 0, status: "downloading", error: null, waiting: false, ...a });
const vlc = (v: Partial<Vlc> = {}): Vlc => ({
  time: 60_000, length: 5_640_000, state: "playing", shows: true, volume: 100, muted: false, rate: 1, full: false,
  audio: [], audioId: -1, subs: [], subId: -1, ...v,
});

describe("the controls", () => {
  const at = { now: 10_000, moved: 0, paused: false, held: false, says: false };
  it("hide three seconds after the last movement", () => {
    expect(shown({ ...at, now: 2_900 })).toBe(true);
    expect(shown({ ...at, now: 3_100 })).toBe(false);
  });
  it("stay while it is paused, something is held or open, or there is something to do", () => {
    expect(shown({ ...at, paused: true })).toBe(true);
    expect(shown({ ...at, held: true })).toBe(true);
    expect(shown({ ...at, says: true })).toBe(true);
  });
});

describe("the line", () => {
  it("is filled where the file is there", () => {
    const r = [{ start: 0, end: 300 }, { start: 500, end: 750 }];
    expect(filled(r, 1000)).toEqual([{ from: 0, to: 0.3 }, { from: 0.5, to: 0.75 }]);
    expect(filled(r, null)).toEqual([]);
  });
  it("draws a hundred small pieces as what can be seen", () => {
    const r = Array.from({ length: 100 }, (_, i) => ({ start: i * 10, end: i * 10 + 9 }));
    expect(filled(r, 100_000)).toEqual([{ from: 0, to: 0.00999 }]);
  });
});

describe("what is said over the film", () => {
  it("says that it gets ready until there is a picture", () => {
    expect(message(adm(), vlc({ shows: false, state: "opening" }), 0, true)).toBe("preparing");
    expect(message(adm(), vlc(), 0, true)).toBeNull();
  });
  it("says that a place is being fetched only when the film stands still for it", () => {
    expect(message(adm({ waiting: true }), vlc(), 200, true)).toBeNull();
    expect(message(adm({ waiting: true }), vlc(), 800, true)).toBe("here");
    expect(message(adm({ waiting: false }), vlc(), 800, true)).toBeNull();
  });
  it("offers to go on when the download is paused or failed and bytes are missing", () => {
    expect(message(adm({ status: "paused", waiting: true }), vlc(), 800, true)).toBe("paused");
    expect(message(adm({ status: "failed", waiting: true }), vlc(), 800, true)).toBe("failed");
    expect(message(adm({ status: "paused" }), vlc(), 0, true)).toBeNull();
    expect(message(adm({ status: "paused", waiting: true }), vlc({ shows: false }), 800, true)).toBe("paused");
  });
  it("says when the file is gone or can't be opened", () => {
    expect(message(adm({ status: "gone" }), vlc(), 0, true)).toBe("gone");
    expect(message(adm({ status: "done" }), vlc({ state: "error", shows: false }), 0, true)).toBe("cantOpen");
    expect(message(adm({ status: "gone" }), vlc({ state: "error" }), 0, true)).toBe("gone");
  });
  it("knows when a playing film stands still", () => {
    let s = stuckSince({ time: 0, since: 0 }, 1_000, vlc({ time: 500 }));
    expect(s).toEqual({ time: 500, since: 1_000 });
    s = stuckSince(s, 1_900, vlc({ time: 500 }));
    expect(s.since).toBe(1_000);
    // Paused by hand isn't standing still.
    expect(stuckSince(s, 2_500, vlc({ time: 500, state: "paused" })).since).toBe(2_500);
  });
});

describe("a download slower than the film", () => {
  // 1000 MB in 94 minutes: the film needs 0.177 MB a second.
  const slow = adm({ ranges: [{ start: 0, end: 300 * MB }], speed: 0.1 * MB });
  const run = (a: Adm, v: Vlc, seconds: number) => {
    let n = { from: null, said: false, minutes: 0 } as Parameters<typeof slowNotice>[0];
    const all: number[] = [];
    for (let s = 0; s <= seconds; s++) {
      n = slowNotice(n, s * 1000, a, v);
      all.push(n.minutes);
    }
    return all;
  };
  it("is said once, with the minutes to wait", () => {
    const all = run(slow, vlc(), 60);
    // 700 MB at 0.1 MB/s are 7000 s, the film still takes 5580 s: 1420 s.
    expect(all[5]).toBe(0);
    expect(all[12]).toBe(24);
    expect(all[60]).toBe(0);
    expect(new Set(all)).toEqual(new Set([0, 24]));
  });
  it("isn't said of one that is fast enough, whole, or stands", () => {
    expect(new Set(run({ ...slow, speed: MB }, vlc(), 30))).toEqual(new Set([0]));
    expect(new Set(run({ ...slow, status: "done" }, vlc(), 30))).toEqual(new Set([0]));
    expect(new Set(run({ ...slow, speed: 0 }, vlc(), 30))).toEqual(new Set([0]));
    expect(new Set(run(slow, vlc({ length: 0 }), 30))).toEqual(new Set([0]));
  });
});

describe("how far one may jump", () => {
  const half = adm({ ranges: [{ start: 0, end: 500 * MB }, { start: 900 * MB, end: 1000 * MB }] });
  it("is anywhere when the site allows it or the file is there", () => {
    expect(reach(half, vlc(), true)).toBe(Infinity);
    expect(reach({ ...half, status: "done" }, vlc(), false)).toBe(Infinity);
  });
  it("is a little less than what is there from the start on when it doesn't", () => {
    const ms = reach(half, vlc(), false);
    expect(ms).toBeLessThan(5_640_000 / 2);
    expect(ms).toBeGreaterThan(5_640_000 * 0.42);
    // Never behind the place it is at already.
    expect(reach(adm({ ranges: [{ start: 0, end: MB }] }), vlc({ time: 60_000 }), false)).toBe(60_000);
    expect(reach(adm(), vlc({ time: 0 }), false)).toBe(0);
  });
});

describe("keys", () => {
  const does = (key: string, v: Partial<Vlc> = {}, more = {}) => keyDoes({ key, metaKey: false, ctrlKey: false, altKey: false, ...more }, vlc(v));
  it("do what the design says", () => {
    expect(does(" ")).toEqual({ do: "pause", on: true });
    expect(does(" ", { state: "paused" })).toEqual({ do: "pause", on: false });
    expect(does("ArrowLeft")).toEqual({ do: "seek", ms: 50_000 });
    expect(does("ArrowRight")).toEqual({ do: "seek", ms: 70_000 });
    expect(does("ArrowLeft", { time: 4_000 })).toEqual({ do: "seek", ms: 0 });
    expect(does("ArrowUp", { volume: 60 })).toEqual({ do: "volume", to: 65 });
    expect(does("ArrowUp", { volume: 98 })).toEqual({ do: "volume", to: 100 });
    expect(does("ArrowDown", { volume: 3 })).toEqual({ do: "volume", to: 0 });
    expect(does("F")).toEqual({ do: "full", on: true });
    expect(does("m", { muted: true })).toEqual({ do: "mute", on: false });
    expect(does("Escape")).toBeNull();
    expect(does("Escape", { full: true })).toEqual({ do: "full", on: false });
    expect(does("x")).toBeNull();
  });
  it("close the window as everywhere on the Mac, and leave other shortcuts alone", () => {
    expect(does("w", {}, { metaKey: true })).toEqual({ do: "close" });
    expect(does("f", {}, { metaKey: true })).toBeNull();
  });
});

it("tells the time like a clock", () => {
  expect(clock(0)).toBe("0:00");
  expect(clock(760_000)).toBe("12:40");
  expect(clock(5_640_000)).toBe("1:34:00");
  expect(clock(760_000, 5_640_000)).toBe("0:12:40");
});
