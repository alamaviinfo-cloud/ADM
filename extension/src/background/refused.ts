/**
 * A site that turns ADM away (HTTP 403, a bot check) but serves the user's browser: the browser then downloads
 * the file itself, as if it had never been handed over. ADM's answer is taken as it is: nothing is
 * tried a second time under another name, and a site that refuses the browser too is left alone.
 */
import { api } from '../shared/api';
import type { DownloadBrief } from '../shared/protocol';
import { filenameFromUrl, isHandoffUrl } from '../shared/rules';
import { known } from './list';

export interface Sent {
  url: string;
  filename?: string;
  tabId?: number;
}

/** How long a file is watched after it was sent; one that waits in ADM's list, longer. */
const WATCH_MS = 10 * 60_000;
const WAITING_MS = 2 * 3_600_000;
const FIRST_MS = 1500;
const SLOWEST_MS = 15_000;
/** What one question to the app may name. */
const AT_ONCE = 32;

type Watched = Sent & { at: number };
type Verdict = 'refused' | 'done' | 'wait';

/** What ADM's answer about a file sent at `at` means for it. */
export function verdict(b: DownloadBrief | undefined, at: number, now: number): Verdict {
  // Refused before it was sent again: an old answer.
  if (b?.refusedAt !== undefined && b.refusedAt >= at) return 'refused';
  if (b && (b.downloaded > 0 || b.status === 'completed')) return 'done';
  const waiting = b?.status === 'queued' || b?.status === 'paused' || b?.status === 'idle';
  return now - at > (waiting ? WAITING_MS : WATCH_MS) ? 'done' : 'wait';
}

const watched = new Map<string, Watched>();
let timer: ReturnType<typeof setTimeout> | undefined;
let pause = FIRST_MS;

/** Watches files just handed to ADM. `at`: when, by this computer's clock, before they were sent. */
export function watch(files: Sent[], at: number): void {
  for (const f of files) if (isHandoffUrl(f.url)) watched.set(f.url, { ...f, at });
  pause = FIRST_MS;
  if (!watched.size) return;
  clearTimeout(timer);
  timer = setTimeout(() => void look(), pause);
}

async function look(): Promise<void> {
  const files = [...watched.values()];
  const refused: Watched[] = [];
  for (let i = 0; i < files.length; i += AT_ONCE) {
    const some = files.slice(i, i + AT_ONCE);
    const answers = await known(some.map((f) => f.url));
    for (const f of some) {
      const v = verdict(answers[f.url], f.at, Date.now());
      // Sent once more meanwhile: that one is watched on its own.
      if (v === 'wait' || watched.get(f.url) !== f) continue;
      watched.delete(f.url);
      if (v === 'refused') refused.push(f);
    }
  }
  if (refused.length) void inBrowser(refused);
  if (!watched.size) return;
  pause = Math.min(pause * 1.3, SLOWEST_MS);
  clearTimeout(timer);
  timer = setTimeout(() => void look(), pause);
}

/** The browser's own downloads of these, by id: to tell when it is refused as well. */
const own = new Map<number, Sent>();

const nameOf = (f: Sent): string => f.filename ?? filenameFromUrl(f.url) ?? f.url;

async function start(f: Sent): Promise<number> {
  try {
    return await api.downloads.download({ url: f.url, ...(f.filename ? { filename: f.filename } : {}) });
  } catch (e) {
    // A name the browser doesn't take: the server's then.
    if (!f.filename) throw e;
    return api.downloads.download({ url: f.url });
  }
}

/** The browser downloads these itself. */
export async function inBrowser(files: Sent[]): Promise<void> {
  const took = new Map<number | undefined, number>();
  for (const f of files) {
    try {
      own.set(await start(f), f);
      took.set(f.tabId, (took.get(f.tabId) ?? 0) + 1);
    } catch (e) {
      console.warn('[prism] the browser could not start a refused download', e);
      tell(f.tabId, { kind: 'browserRefused', name: nameOf(f) });
    }
  }
  for (const [tabId, count] of took) tell(tabId, { kind: 'browserTook', count });
}

function tell(tabId: number | undefined, msg: { kind: 'browserTook'; count: number } | { kind: 'browserRefused'; name: string }): void {
  if (tabId !== undefined && tabId >= 0) api.tabs.sendMessage(tabId, msg, { frameId: 0 }).catch(() => {});
}

export function initRefused(): void {
  api.downloads.onChanged.addListener((d) => {
    if (!own.has(d.id) || !d.state || d.state.current === 'in_progress') return;
    const f = own.get(d.id)!;
    own.delete(d.id);
    if (d.state.current === 'interrupted' && /^SERVER_/.test(d.error?.current ?? '')) tell(f.tabId, { kind: 'browserRefused', name: nameOf(f) });
  });
}
