/**
 * "Freeze the page": the page as it stands in the tab, sent to the app, which makes one file of
 * it. Chromium hands over the page with its pictures and styles (MHTML); Firefox has no such
 * thing, so there the app gets the HTML and collects the rest itself.
 */
import { api } from '../shared/api';
import type { FreezeRequest } from '../shared/protocol';
import { cookieHeaderFor, tabInfo, userAgent } from './context';
import { native } from './native';

/** What fits into one message to the app (64 MB), as base64 and with room for the rest. */
const MAX_BYTES = 45 * 1024 * 1024;

export function toBase64(bytes: Uint8Array): string {
  let out = '';
  // In pieces that end on a base64 boundary: one call can't take a whole page.
  const step = 0x8000 - (0x8000 % 3);
  for (let i = 0; i < bytes.length; i += step) out += btoa(String.fromCharCode(...bytes.subarray(i, i + step)));
  return out;
}

async function asMhtml(tabId: number): Promise<string | undefined> {
  if (!api.pageCapture?.saveAsMHTML) return undefined;
  try {
    const blob = await api.pageCapture.saveAsMHTML({ tabId });
    if (!blob || blob.size > MAX_BYTES) return undefined;
    return toBase64(new Uint8Array(await blob.arrayBuffer()));
  } catch (e) {
    console.debug('[prism] no page copy from the browser:', (e as Error).message);
    return undefined;
  }
}

async function asHtml(tabId: number): Promise<string | undefined> {
  const [r] = await api.scripting.executeScript({ target: { tabId }, func: () => document.documentElement.outerHTML });
  const html = r?.result;
  return typeof html === 'string' && html.length < MAX_BYTES / 2 ? html : undefined;
}

export async function freezePage(tabId: number): Promise<void> {
  const tab = await tabInfo(tabId);
  const pageUrl = tab?.url ?? '';
  if (!/^https?:/.test(pageUrl)) throw new Error('This page can’t be saved.');
  const mhtml = await asMhtml(tabId);
  const html = mhtml ? undefined : await asHtml(tabId).catch(() => undefined);
  const msg: FreezeRequest = {
    type: 'freeze',
    pageUrl,
    title: tab?.title ?? '',
    ...(mhtml ? { mhtml } : {}),
    ...(html ? { html } : {}),
    // Only when the app has to fetch the pictures itself.
    cookies: mhtml ? '' : await cookieHeaderFor(pageUrl, !!tab?.incognito),
    userAgent: userAgent(),
  };
  await native.request(msg, { timeoutMs: 30_000 });
}
