import { beforeEach, describe, expect, it, vi } from "vitest";
import { itemMenu } from "../views/itemMenu";
import { api } from "./api";
import { canWatch, filmsOf, install, offerPlayer, playerWhy, usePlayer, watchable } from "./player";
import { useApp } from "./store";
import type { DownloadItem, Progress } from "./types";

vi.stubGlobal("document", { documentElement: { dir: "ltr", classList: { contains: () => false } } });

const item = (i: Partial<DownloadItem> = {}) =>
  ({ id: "a", kind: "http", category: "other", status: "downloading", trashed: false, fileName: "Film.mkv", downloaded: 5, size: 100, resumable: true, ...i }) as DownloadItem;

describe("what can be watched", () => {
  it("is a film that is there, or on its way as one file", () => {
    expect(watchable(item())).toBe(true);
    expect(watchable(item({ kind: "ftp", status: "paused" }))).toBe(true);
    expect(watchable(item({ status: "failed" }))).toBe(true);
    expect(watchable(item({ kind: "video", status: "completed", fileName: "a.mp4" }))).toBe(true);
    expect(watchable(item({ fileName: "watch", category: "video" }))).toBe(true);
  });
  it("is one of many parts when the core says that it can be followed", () => {
    expect(watchable(item({ kind: "video", fileName: "a.mp4", request: { watch: { apart: ["v.mp4", "a.m4a"] } } }))).toBe(true);
    expect(watchable(item({ kind: "hls", fileName: "master.mp4", request: { watch: "stream" } }))).toBe(true);
    expect(watchable(item({ kind: "hls", fileName: "master.m3u8", request: { watch: "stream" } }))).toBe(true);
    expect(watchable(item({ kind: "hls", fileName: "master.m3u8" }))).toBe(false);
    // Only the sound of a video.
    expect(watchable(item({ kind: "video", fileName: "a.mp3", request: { watch: { apart: ["a.m4a"] } } }))).toBe(false);
  });
  it("is a torrent with films that are downloaded", () => {
    const watch = { files: [{ index: 1, name: "Show/One.mkv", size: 5 }, { index: 4, name: "Show/Two.mkv", size: 6 }] };
    const torrent = (request: DownloadItem["request"], more: Partial<DownloadItem> = {}) => item({ kind: "torrent", fileName: "Show", request, ...more });
    expect(filmsOf(torrent({ watch })).length).toBe(2);
    expect(filmsOf(torrent({ watch, onlyFiles: [0, 4] }))).toEqual([watch.files[1]]);
    expect(watchable(torrent({ watch }))).toBe(true);
    expect(watchable(torrent({ watch, onlyFiles: null }, { status: "completed" }))).toBe(true);
    expect(watchable(torrent({ watch, onlyFiles: [0] }))).toBe(false);
    expect(watchable(torrent({ watch }, { trashed: true }))).toBe(false);
  });
  it("isn't a film of many parts that still comes, another file, or something deleted", () => {
    for (const kind of ["video", "torrent", "hls", "dash"] as const) expect(watchable(item({ kind }))).toBe(false);
    expect(watchable(item({ fileName: "a.zip" }))).toBe(false);
    expect(watchable(item({ fileName: "a.mp3", category: "video" }))).toBe(false);
    expect(watchable(item({ trashed: true }))).toBe(false);
  });
  it("waits until something is there", () => {
    expect(canWatch(item({ downloaded: 0 }))).toBe(false);
    expect(canWatch(item())).toBe(true);
    expect(canWatch(item({ status: "completed" }), true)).toBe(false);
  });
  // While it comes, only the live progress grows; the item keeps what it began with.
  it("goes by the live progress", () => {
    expect(canWatch(item({ downloaded: 0 }), false, { downloaded: 5 })).toBe(true);
    expect(canWatch(item({ downloaded: 0 }), false, { downloaded: 0 })).toBe(false);
  });
});

describe("the menu of a download", () => {
  const watch = (i: DownloadItem, live?: Partial<Progress>) => {
    useApp.setState({ items: { a: i }, missing: {}, progress: live ? { a: live as Progress } : {} });
    return itemMenu(["a"]).find((e) => "label" in e && e.label === "Watch") as { disabled?: boolean; onSelect: () => void } | undefined;
  };
  it("asks which of a torrent's films", () => {
    usePlayer.setState({ info: { supported: true, installed: null, newest: null, bytes: 0, onDisk: 0, installing: false } });
    const tell = vi.spyOn(api, "watch").mockResolvedValue(undefined);
    const files = [{ index: 1, name: "Show/One.mkv", size: 5 }, { index: 4, name: "Show/Two.mkv", size: 6 }];
    const show = item({ kind: "torrent", fileName: "Show", request: { watch: { files } } });
    const several = watch(show) as { submenu?: { label: string; onSelect: () => void }[] };
    expect(several.submenu?.map((e) => e.label)).toEqual(["One.mkv", "Two.mkv"]);
    several.submenu![1]!.onSelect();
    expect(tell.mock.calls[0]!.slice(0, 2)).toEqual(["a", 4]);
    watch({ ...show, request: { watch: { files }, onlyFiles: [1] } })!.onSelect();
    expect(tell.mock.calls[1]!.slice(0, 2)).toEqual(["a", 1]);
    tell.mockRestore();
  });
  it("has Watch for films where there is a player", () => {
    usePlayer.setState({ info: { supported: true, installed: null, newest: null, bytes: 0, onDisk: 0, installing: false } });
    const tell = vi.spyOn(api, "watch").mockResolvedValue(undefined);
    expect(watch(item({ fileName: "a.zip" }))).toBeUndefined();
    expect(watch(item({ downloaded: 0 }))?.disabled).toBe(true);
    expect(watch(item({ downloaded: 0 }), { downloaded: 5 })?.disabled).toBe(false);
    watch(item())!.onSelect();
    expect(tell.mock.calls[0]![0]).toBe("a");
    usePlayer.setState({ info: null });
    expect(watch(item())).toBeUndefined();
    tell.mockRestore();
  });
});

describe("the player's installation", () => {
  const film = { id: "film", file: 2 };
  beforeEach(() => usePlayer.setState({ wrong: null, step: null, film: null }));
  it("goes on to the film it was asked for", async () => {
    const put = vi.spyOn(api, "playerInstall").mockResolvedValue("3.0.24");
    vi.spyOn(api, "playerInfo").mockResolvedValue({ supported: true, installed: "3.0.24", newest: "3.0.24", bytes: 1, onDisk: 2, installing: false });
    const tell = vi.spyOn(api, "watch").mockResolvedValue(undefined);
    offerPlayer(film);
    expect(usePlayer.getState().film).toBe(film);
    expect(await install()).toBe(true);
    expect(put).toHaveBeenCalledOnce();
    expect(tell.mock.calls[0]!.slice(0, 2)).toEqual(["film", 2]);
    expect(usePlayer.getState().film).toBeNull();
    // Closed meanwhile: it is installed, and no film opens by surprise.
    offerPlayer(film);
    const going = install();
    offerPlayer(null);
    await going;
    expect(tell).toHaveBeenCalledOnce();
  });
  it("says what went wrong", async () => {
    vi.spyOn(api, "playerInstall").mockRejectedValue("player-not-genuine");
    offerPlayer(film);
    expect(await install()).toBe(false);
    expect(usePlayer.getState()).toMatchObject({ film, step: null, wrong: playerWhy("player-not-genuine") });
    const all = ["player-silent", "player-not-genuine", "player-wont-start", "player-open", "play-early", "play-kind", "play-which", "play-gone", "No space left on device (os error 28)"].map(playerWhy);
    expect(new Set(all).size).toBe(all.length);
  });
});
