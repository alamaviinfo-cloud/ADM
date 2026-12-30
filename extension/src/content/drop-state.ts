/** What the drop shows for the downloads its video is known by (pure, tested). */
import type { DownloadBrief } from '../shared/protocol';

export interface DropState {
  /**
   * `ready`: nothing in the list (any more). `running`: fills. `waiting`: paused or queued.
   * `finished`: sent from this page and done. `have`: it was on the disk before.
   */
  kind: 'ready' | 'running' | 'waiting' | 'finished' | 'have';
  /** 0..1 */
  level: number;
  id?: string;
  /** The finished file's name: the same address may have given only its sound. */
  name?: string;
}

const RUNNING = new Set(['connecting', 'downloading', 'retrying', 'processing']);
const WAITING = new Set(['paused', 'queued']);

/** One that is moving wins over one at rest, and one sent from this page over an older one. */
export function dropStateOf(list: Array<{ mine: boolean; download: DownloadBrief | undefined }>): DropState {
  const items = list.filter((x): x is { mine: boolean; download: DownloadBrief } => !!x.download).sort((a, b) => Number(b.mine) - Number(a.mine));
  const level = (d: DownloadBrief) => Math.min(1, Math.max(0, (d.percent ?? 0) / 100));
  const running = items.find((x) => RUNNING.has(x.download.status));
  if (running) return { kind: 'running', level: level(running.download), id: running.download.id };
  const waiting = items.find((x) => WAITING.has(x.download.status));
  if (waiting) return { kind: 'waiting', level: Math.max(0.12, level(waiting.download)), id: waiting.download.id };
  // A piece of the video taken some other day isn't the video.
  const done = items.find((x) => x.download.status === 'completed' && x.download.exists && (x.mine || !x.download.part));
  if (done) return { kind: done.mine ? 'finished' : 'have', level: done.mine ? 1 : 0.22, id: done.download.id, name: done.download.fileName };
  return { kind: 'ready', level: 0 };
}
