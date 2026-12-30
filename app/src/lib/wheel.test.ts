import { describe, expect, it } from "vitest";
import { petalAt, petalMiddle, petalsFor } from "./wheel";

const ids = (...paths: string[]) => petalsFor(paths).map((p) => p.id);

describe("the wheel", () => {
  it("offers what fits the files", () => {
    expect(ids("/a/film.mkv")).toEqual(["mp3", "mp4", "webm", "gif", "shrink", "send", "search", "zip"]);
    expect(ids("/a/film.mp4")).not.toContain("mp4");
    expect(ids("C:\\x\\photo.PNG")).toEqual(["jpg", "webp", "shrink", "send", "zip"]);
    expect(ids("/a/one.pdf")).toEqual(["send", "zip"]);
    // Only what all of them can become.
    expect(ids("/a/film.mkv", "/a/song.wav")).toEqual(["mp3", "shrink", "send", "search", "zip"]);
    expect(ids("/a/film.mkv", "/a/one.pdf")).toEqual(["send", "zip"]);
    expect(ids("/a/linux.torrent")).toEqual(["torrent"]);
    expect(ids()).toEqual([]);
  });

  it("finds the petal under the pointer", () => {
    for (const count of [1, 2, 5, 8]) {
      for (let i = 0; i < count; i++) {
        const [x, y] = petalMiddle(i, count);
        expect(petalAt(x, y, count)).toBe(i);
      }
    }
    expect(petalAt(0, 0, 5)).toBeNull();
    expect(petalAt(0, -120, 5)).toBeNull();
  });
});
