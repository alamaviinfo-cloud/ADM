/**
 * "Find the books behind this page's links": reads the linked pages of the same site, a few at a
 * time and without the user's session, and collects the books each one offers. Runs while the
 * popup is open; what was found is kept for the tab, so opening it again goes on from there.
 */
import { api } from '../shared/api';
import { type Deeper, type Work, deeper, sameSite, worksBehind } from '../shared/page-files';
import { type PageLinks, readLinks } from '../shared/read-links';

const AT_ONCE = 4;
const PAGE_MS = 15_000;
const PAGE_MAX = 4_000_000;
/** The site says no this many times in a row: it is left alone. */
const REFUSED_MAX = 3;

export interface Found {
  /** The page whose links were read. */
  page: string;
  works: Work[];
  /** Addresses read so far. */
  read: string[];
  total: number;
  refused?: true;
}

export type ReadPage = (url: string) => Promise<PageLinks | 'refused' | undefined>;

/** Fetches and reads one page. */
export const fetchPage: ReadPage = async (url) => {
  const r = await fetch(url, { credentials: 'omit', signal: AbortSignal.timeout(PAGE_MS) });
  if ([401, 403, 429].includes(r.status)) return 'refused';
  if (!r.ok || !/html/i.test(r.headers.get('content-type') ?? '') || Number(r.headers.get('content-length')) > PAGE_MAX) return undefined;
  // A link may lead on to another site.
  if (!sameSite(r.url, url)) return undefined;
  const text = await r.text();
  return text.length > PAGE_MAX ? undefined : readLinks(new DOMParser().parseFromString(text, 'text/html'), r.url);
};

export const linksToRead = (page: PageLinks, found?: Found): Deeper[] => deeper(page).filter((d) => !found?.read.includes(d.url));

/** Reads on until every page is read, the site refuses or `signal` ends it; `tell` after each page. */
export async function readOn(page: PageLinks, before: Found | undefined, read: ReadPage, tell: (f: Found) => void, signal: AbortSignal): Promise<Found> {
  const found: Found = before && before.page === page.url ? { ...before, works: [...before.works], read: [...before.read] } : { page: page.url, works: [], read: [], total: 0 };
  delete found.refused;
  const todo = linksToRead(page, found);
  found.total = found.read.length + todo.length;
  const have = new Set(found.works.flatMap((w) => w.files.map((f) => f.url)));
  let refused = 0;
  const worker = async () => {
    while (!signal.aborted && !found.refused) {
      const d = todo.shift();
      if (!d) return;
      const got = await read(d.url).catch(() => undefined);
      if (signal.aborted) return;
      if (got === 'refused') {
        if (++refused >= REFUSED_MAX) found.refused = true;
        continue;
      }
      refused = 0;
      found.read.push(d.url);
      for (const w of got ? worksBehind(d, got) : []) {
        if (w.files.some((f) => have.has(f.url))) continue;
        w.files.forEach((f) => have.add(f.url));
        found.works.push(w);
      }
      tell(found);
    }
  };
  await Promise.all(Array.from({ length: AT_ONCE }, worker));
  tell(found);
  return found;
}

const session = () => (api.storage as typeof api.storage & { session?: chrome.storage.StorageArea }).session;
const key = (tabId: number) => `found:${tabId}`;

export const keepFound = (tabId: number, f: Found): void => void session()?.set({ [key(tabId)]: f }).catch(() => {});

export async function keptFound(tabId: number, page: string): Promise<Found | undefined> {
  const f = (await session()?.get(key(tabId)).catch(() => undefined))?.[key(tabId)] as Found | undefined;
  return f?.page === page ? f : undefined;
}
