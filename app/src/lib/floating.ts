// What the floating drop shows, as plain numbers.

import { progressOf } from "./present";
import { isActive } from "./store";
import type { DownloadItem, Progress } from "./types";

export interface DropView {
  /** `idle`: nothing ran since it came up. The last three: how it ended. */
  kind: "idle" | "running" | "paused" | "failed" | "done";
  /** 0..1; null when a size is unknown. */
  level: number | null;
  speed: number;
  /** How many are running. */
  count: number;
}

type Items = Record<string, DownloadItem>;

/**
 * The downloads the drop counts together: those running now, and those that ran beside them and
 * have ended since (a finished one stays in the sum, or the level would fall). When none of
 * them runs any more and another starts, that one begins a new run.
 */
export function followRun(before: Set<string>, items: Items): Set<string> {
  const running = Object.values(items).filter((i) => !i.trashed && isActive(i.status)).map((i) => i.id);
  if (!running.length) return before;
  const goesOn = running.some((id) => before.has(id));
  return new Set(goesOn ? [...before, ...running] : running);
}

/** The share done of all of `list`; null rather than a guess when it can't be known. */
function levelOf(list: DownloadItem[], progress: Record<string, Progress>): number | null {
  const parts = list.map((i) => {
    const p = progressOf(i, progress[i.id]);
    return { done: p.done, total: p.total || (i.status === "completed" ? p.done : 0), share: p.fraction };
  });
  const total = parts.reduce((sum, p) => sum + p.total, 0);
  let level: number;
  if (total > 0 && parts.every((p) => p.total)) level = parts.reduce((sum, p) => sum + Math.min(p.done, p.total), 0) / total;
  else if (parts.length && parts.every((p) => p.share != null)) level = parts.reduce((sum, p) => sum + p.share!, 0) / parts.length;
  else return null;
  return Math.min(1, Math.max(0, level));
}

export function dropView(run: Set<string>, items: Items, progress: Record<string, Progress>): DropView {
  const list = [...run].map((id) => items[id]).filter((i): i is DownloadItem => !!i && !i.trashed);
  const running = list.filter((i) => isActive(i.status));
  const done = list.filter((i) => i.status === "completed");
  if (running.length) {
    const speed = running.reduce((sum, i) => sum + (progress[i.id]?.speed || 0), 0);
    return { kind: "running", level: levelOf([...running, ...done], progress), speed, count: running.length };
  }
  const ended = (kind: DropView["kind"], level: number | null): DropView => ({ kind, level, speed: 0, count: 0 });
  const failed = list.filter((i) => i.status === "failed");
  if (failed.length) return ended("failed", levelOf(failed, progress));
  const waiting = list.filter((i) => i.status !== "completed");
  if (waiting.length) return ended("paused", levelOf(waiting, progress));
  return done.length ? ended("done", 1) : ended("idle", 0);
}
