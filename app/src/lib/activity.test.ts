import { describe, expect, it } from "vitest";
import { recentlyFinished } from "./activity";
import { browserState } from "./browserState";
import type { DownloadItem } from "./types";

const item = (id: string, patch: Partial<DownloadItem>) => ({ id, status: "completed", trashed: false, finishedAt: 1, ...patch }) as DownloadItem;

describe("activity column", () => {
  it("shows finished downloads, newest first, without the trash", () => {
    const items = {
      a: item("a", { finishedAt: 10 }),
      b: item("b", { finishedAt: 30 }),
      c: item("c", { finishedAt: 40, trashed: true }),
      d: item("d", { status: "failed", finishedAt: 50 }),
      e: item("e", { finishedAt: 20 }),
    };
    expect(recentlyFinished(items).map((i) => i.id)).toEqual(["b", "e", "a"]);
    expect(recentlyFinished(items, 2)).toHaveLength(2);
  });
});

describe("browser card", () => {
  it("tells a closed browser from one never set up", () => {
    expect(browserState(null)).toBe("unknown");
    expect(browserState({ extensionConnected: true, lastSeen: 5 })).toBe("connected");
    expect(browserState({ extensionConnected: false, lastSeen: 5 })).toBe("closed");
    expect(browserState({ extensionConnected: false, lastSeen: null })).toBe("missing");
  });
});
