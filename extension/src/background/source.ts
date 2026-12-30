/**
 * "Add this site to my sources": the card on the page asks, ADM looks at the site itself. Only a tab
 * where the button was pressed may ask, only about its own address, and only what ADM offered there
 * is added.
 */
import { api } from '../shared/api';
import { NativeError } from '../shared/correlator';
import { t } from '../shared/i18n';
import type { SourceCardMode, SourceHas } from '../shared/messages';
import type { SourceAddReply, SourceLookReply } from '../shared/protocol';
import { tabInfo } from './context';
import { native } from './native';

/** A little longer than the native host waits for the app. */
const LOOK_MS = 95_000;
const LOAD_MS = 20_000;
const MOST_SEARCHES = 5;

interface Look {
  /** The document the card was put into, and its site: what is loaded there later is another page. */
  doc?: string;
  origin: string;
  drafts: Set<string>;
  /** The page where a result can be clicked. */
  at?: string;
  pageOnly?: boolean;
}

/** Who asks: a message's sender. */
export type Asker = Pick<chrome.runtime.MessageSender, 'tab' | 'frameId' | 'documentId'>;

/** By tab. While the port to the app is open the worker stays, and this with it. */
const looks = new Map<number, Look>();
api.tabs?.onRemoved?.addListener((id) => looks.delete(id));

/** Whether a tab's site can become a source: a web page, and not in a private window. */
export const canBeSource = (tab: Pick<chrome.tabs.Tab, 'url' | 'incognito'> | undefined): boolean => !!tab && !tab.incognito && /^https?:/.test(tab.url ?? '');

const origin = (url: string | undefined): string => {
  try {
    return new URL(url ?? '').origin;
  } catch {
    return '';
  }
};

/** The look a card belongs to: the page itself asks, none of its frames, and it is the page the button was pressed on. */
async function page(from: Asker): Promise<{ look: Look; url: string; tabId: number }> {
  const tabId = from.tab?.id;
  const look = tabId === undefined ? undefined : looks.get(tabId);
  const tab = await tabInfo(tabId);
  const own = !!look && !from.frameId && (!look.doc || !from.documentId || look.doc === from.documentId) && look.origin === origin(tab?.url);
  if (!own || !canBeSource(tab)) throw new NativeError('unknown_tab', t('srcAgainPlease'));
  return { look, url: tab!.url!, tabId: tabId! };
}

async function putCard(tabId: number, mode: SourceCardMode, look: Look): Promise<void> {
  const put = await api.scripting.executeScript({
    target: { tabId },
    func: (m: SourceCardMode) => {
      (globalThis as { __admSource?: SourceCardMode }).__admSource = m;
    },
    args: [mode],
  });
  look.doc = put?.[0]?.documentId;
  await api.scripting.executeScript({ target: { tabId }, files: ['source-card.js'] });
}

export async function hasSource(tabId: number): Promise<SourceHas> {
  const tab = await tabInfo(tabId);
  if (!canBeSource(tab)) return { source: null };
  const r = await native.request({ type: 'sourceHas', pageUrl: tab!.url! }, { noLaunch: true });
  return { source: r.source };
}

export async function startSource(tabId: number): Promise<void> {
  const tab = await tabInfo(tabId);
  if (!canBeSource(tab)) throw new Error(t('cannotHere'));
  const look: Look = { origin: origin(tab!.url), drafts: new Set() };
  looks.set(tabId, look);
  await putCard(tabId, 'look', look).catch(() => {
    looks.delete(tabId);
    throw new Error(t('cannotHere'));
  });
}

/** What the app offered, kept for this tab. */
function keep(look: Look, r: SourceLookReply): SourceLookReply {
  look.drafts = new Set(r.offers?.map((o) => o.draft));
  look.at = r.at || r.offers?.[0]?.at || undefined;
  return r;
}

export async function lookAtSite(from: Asker, searches: string[], pageOnly: boolean): Promise<SourceLookReply> {
  const { look, url } = await page(from);
  look.pageOnly = pageOnly;
  return keep(look, await native.request({ type: 'sourceLook', pageUrl: url, searches: searches.slice(0, MOST_SEARCHES), ...(pageOnly ? { pageOnly } : {}) }, { timeoutMs: LOOK_MS }));
}

export async function teachSite(from: Asker, link: string, searches: string[]): Promise<SourceLookReply> {
  const { look, url } = await page(from);
  const at = look.at;
  const r = keep(
    look,
    await native.request(
      { type: 'sourceTeach', pageUrl: url, link, searches: searches.slice(0, MOST_SEARCHES), ...(look.pageOnly ? { pageOnly: true } : {}) },
      { timeoutMs: LOOK_MS },
    ),
  );
  look.at ??= at;
  return r;
}

const same = (a: string, b: string): boolean => {
  const plain = (u: string) => {
    try {
      return new URL(u).href.replace(/#.*$/, '');
    } catch {
      return u;
    }
  };
  return plain(a) === plain(b);
};

async function loaded(tabId: number): Promise<void> {
  const until = Date.now() + LOAD_MS;
  // A page that never ends loading can be clicked all the same.
  while (Date.now() < until) {
    const tab = await tabInfo(tabId);
    if (!tab) throw new Error(t('cannotHere'));
    if (tab.status === 'complete' && tab.url && tab.url !== 'about:blank') return;
    await new Promise((r) => setTimeout(r, 200));
  }
}

/** The page of results to click on. `here`: it is this one already. */
export async function showResults(from: Asker): Promise<{ ok: true; here: boolean }> {
  const { look, url, tabId } = await page(from);
  if (!look.at || same(look.at, url)) return { ok: true, here: true };
  const own = await tabInfo(tabId);
  const tab = await api.tabs.create({ url: look.at, openerTabId: tabId, windowId: own!.windowId, index: own!.index + 1 });
  if (tab.id === undefined) throw new Error(t('cannotHere'));
  await loaded(tab.id);
  // The site may have led on to another of its names.
  const results: Look = { origin: origin((await tabInfo(tab.id))?.url), drafts: new Set(), at: look.at, ...(look.pageOnly ? { pageOnly: true } : {}) };
  looks.set(tab.id, results);
  await putCard(tab.id, 'teach', results);
  return { ok: true, here: false };
}

export async function addSource(from: Asker, draft: string): Promise<SourceAddReply> {
  const { look, tabId } = await page(from);
  if (!look.drafts.has(draft)) throw new NativeError('unknown_draft', t('srcAgainPlease'));
  const r = await native.request({ type: 'sourceAdd', draft });
  looks.delete(tabId);
  return r;
}
