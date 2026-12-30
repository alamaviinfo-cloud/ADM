import type { DownloadItem } from "./types";

/** The latest finished downloads, newest first (the activity column). */
export function recentlyFinished(items: Record<string, DownloadItem>, max = 6): DownloadItem[] {
  return Object.values(items)
    .filter((i) => i.status === "completed" && !i.trashed && i.finishedAt)
    .sort((a, b) => (b.finishedAt ?? 0) - (a.finishedAt ?? 0))
    .slice(0, max);
}
