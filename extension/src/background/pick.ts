/** What was picked in the popup's grid, with the lasso or by the file helper. */
import { api } from '../shared/api';
import { t } from '../shared/i18n';
import type { PageContent, PickedItem } from '../shared/messages';
import type { BatchItem, BatchKind, StartWhen } from '../shared/protocol';
import { readLinks } from '../shared/read-links';
import { readPage } from '../shared/read-page';
import { filenameFromUrl, isHandoffUrl } from '../shared/rules';
import { bestTitle } from '../shared/titles';
import { actionTimeout, cookieCache, tabInfo, userAgent } from './context';
import { sendSingleLink } from './menus';
import { native } from './native';
import { watch } from './refused';
import { getState } from './state';
import { downloadMedia, sendVideo } from './video';

/** Sends the picks: streams one by one with their headers, the rest as one batch. Returns how many. */
export async function getPicked(tabId: number, items: PickedItem[], start: StartWhen, zip: boolean): Promise<number> {
  const tab = await tabInfo(tabId);
  // An app that can't start them by itself opens its own list, as before.
  const direct = !!(await getState()).features?.includes('picked');
  const streams = items.filter((i) => i.mediaKey);
  const pages = items.filter((i) => i.page);
  const files = items.filter((i) => !i.mediaKey && !i.page && isHandoffUrl(i.url));
  // One video now: the app's own window (folder, name), as from the drop.
  const quiet = direct && (items.length > 1 || start === 'night') ? start : undefined;
  let sent = 0;
  if (files.length) {
    const cookiesFor = cookieCache(!!tab?.incognito);
    const batch: BatchItem[] = await Promise.all(
      files.map(async (i) => {
        const filename = i.filename ?? filenameFromUrl(i.url);
        const referrer = i.from ?? tab?.url;
        return {
          url: i.url,
          kind: i.kind,
          ...(referrer ? { referrer } : {}),
          ...(filename ? { filename } : {}),
          ...(i.text ? { text: i.text.slice(0, 200) } : {}),
          cookies: await cookiesFor(i.url),
        };
      }),
    );
    const kind: BatchKind = files.every((i) => i.kind === 'image') ? 'images' : files.every((i) => i.kind === 'link') ? 'links' : 'media';
    const at = Date.now();
    await native.request(
      {
        type: 'batch',
        pageUrl: tab?.url ?? '',
        title: tab?.title ?? '',
        kind,
        items: batch,
        userAgent: userAgent(),
        incognito: !!tab?.incognito,
        ...(direct ? { start } : {}),
        ...(direct && zip ? { zip: true } : {}),
      },
      { timeoutMs: actionTimeout() },
    );
    // Tonight's come when the browser may be closed; a ZIP and a private window stay ADM's alone.
    if (direct && start === 'now' && !zip && !tab?.incognito) watch(batch.map((i) => ({ url: i.url, tabId, ...(i.filename ? { filename: i.filename } : {}) })), at);
    sent += files.length;
  }
  for (const s of streams) {
    await downloadMedia(tabId, s.mediaKey!, quiet);
    sent++;
  }
  for (const p of pages) {
    const title = bestTitle(tab?.title, '') || tab?.title || p.url;
    await sendVideo(p.url, title, { id: 'fmt:best', label: t('bestQuality'), group: 'video', formatId: 'best' }, tab, quiet ? { start: quiet } : {});
    sent++;
  }
  if (!sent) throw new Error(t('nothingFound'));
  return sent;
}

/** The file helper's pick: like "Download with ADM" on its link. */
export async function getFile(url: string, tab: chrome.tabs.Tab | undefined, from = tab?.url, filename?: string): Promise<void> {
  if (!isHandoffUrl(url)) throw new Error(t('somethingWentWrong'));
  await sendSingleLink(url, from || undefined, tab, 'popup', filename);
}

const SIZES_MAX = 60;
const SIZES_AT_ONCE = 6;

/** Sizes by address, as the servers tell them; without the user's session. Unknown ones are left out. */
export async function sizes(urls: string[]): Promise<Record<string, number>> {
  const out: Record<string, number> = {};
  const todo = urls.filter((u) => /^https?:/i.test(u)).slice(0, SIZES_MAX);
  const worker = async () => {
    for (let u = todo.shift(); u; u = todo.shift()) {
      try {
        const r = await fetch(u, { method: 'HEAD', credentials: 'omit', signal: AbortSignal.timeout(4000) });
        const n = Number(r.headers.get('content-length'));
        if (r.ok && n > 0) out[u] = n;
      } catch {
        /* the total goes without it */
      }
    }
  };
  await Promise.all(Array.from({ length: SIZES_AT_ONCE }, worker));
  return out;
}

export async function pageContent(tabId: number): Promise<PageContent> {
  const out: PageContent = { images: [], videos: [] };
  try {
    const [frames, links] = await Promise.all([
      api.scripting.executeScript({ target: { tabId, allFrames: true }, func: readPage }),
      api.scripting.executeScript({ target: { tabId }, func: readLinks }).catch(() => undefined),
    ]);
    if (links?.[0]?.result) out.links = links[0].result;
    const seen = new Set<string>();
    for (const f of frames ?? []) {
      for (const i of f.result?.images ?? []) {
        if (seen.has(i.url)) continue;
        seen.add(i.url);
        out.images.push(i);
      }
      out.videos.push(...(f.result?.videos ?? []));
    }
  } catch {
    /* a page extensions can't read (the browser's own, the store) */
  }
  return out;
}

/** The lasso is its own script, put into the page only when it's used. */
export async function startLasso(tabId: number): Promise<void> {
  try {
    await api.scripting.executeScript({ target: { tabId }, files: ['lasso.js'] });
  } catch {
    throw new Error(t('cannotHere'));
  }
}
