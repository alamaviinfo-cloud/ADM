import { describe, expect, it } from "vitest";
import { dropView, followRun } from "./floating";
import type { DownloadItem, Progress, Status } from "./types";

const item = (id: string, status: Status, downloaded = 0, size: number | null = 100, more: Partial<DownloadItem> = {}) => ({ id, status, downloaded, size, trashed: false, ...more }) as DownloadItem;
const all = (...list: DownloadItem[]) => Object.fromEntries(list.map((i) => [i.id, i]));
const live = (id: string, p: Partial<Progress>) => ({ id, status: "downloading", downloaded: 0, size: 100, speed: 0, ...p }) as Progress;
const view = (items: Record<string, DownloadItem>, progress: Record<string, Progress> = {}, before: string[] = []) => dropView(followRun(new Set(before), items), items, progress);

describe("the floating drop", () => {
  it("adds up what runs", () => {
    const items = all(item("a", "downloading"), item("b", "connecting", 0, 300), item("old", "completed", 900, 900));
    const v = view(items, { a: live("a", { downloaded: 60, speed: 5 }), b: live("b", { downloaded: 40, size: 300, speed: 7 }) });
    expect(v).toEqual({ kind: "running", level: 0.25, speed: 12, count: 2 });
  });

  it("doesn't fall back when one of several finishes", () => {
    const items = all(item("a", "completed", 100, 100), item("b", "downloading", 10));
    expect(view(items, {}, ["a", "b"])).toMatchObject({ kind: "running", level: 0.55, count: 1 });
  });

  it("starts again for the next one of a queue", () => {
    const items = all(item("a", "completed", 100, 100), item("b", "downloading", 10));
    expect(view(items, {}, ["a"])).toMatchObject({ kind: "running", level: 0.1 });
  });

  it("makes up no percentage when a size is unknown", () => {
    const items = all(item("a", "downloading", 50), item("b", "downloading", 50, null));
    expect(view(items, { b: live("b", { downloaded: 50, size: null, speed: 9 }) })).toMatchObject({ kind: "running", level: null, speed: 9 });
  });

  it("takes the share done of a video that has no size yet", () => {
    const items = all(item("a", "downloading", 5, null));
    expect(view(items, { a: live("a", { size: null, fraction: 0.4 }) })).toMatchObject({ level: 0.4 });
  });

  it("leaves a paused download out while others run", () => {
    const items = all(item("a", "paused", 0, 1000), item("b", "downloading", 50));
    expect(view(items, {}, ["a", "b"])).toMatchObject({ kind: "running", level: 0.5, count: 1 });
  });

  it("shows how it ended", () => {
    expect(view(all(item("a", "completed", 100)), {}, ["a"])).toMatchObject({ kind: "done", level: 1, count: 0 });
    expect(view(all(item("a", "paused", 30), item("b", "completed", 100)), {}, ["a", "b"])).toMatchObject({ kind: "paused", level: 0.3 });
    expect(view(all(item("a", "failed", 30), item("b", "completed", 100)), {}, ["a", "b"])).toMatchObject({ kind: "failed", level: 0.3 });
    expect(view(all(item("a", "completed", 100)))).toMatchObject({ kind: "idle", level: 0 });
  });

  it("forgets what was deleted", () => {
    expect(view(all(item("a", "failed", 30, 100, { trashed: true })), {}, ["a", "gone"])).toMatchObject({ kind: "idle" });
  });
});
