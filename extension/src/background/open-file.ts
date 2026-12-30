/**
 * The PDF a page shows with a viewer of its own (PDF.js, a frame): the tab isn't the file, so it
 * can't tell. Heard from what the page loads; or, when the viewer kept the file from an earlier
 * visit and loads nothing, the link that opened the tab.
 */
import { type ShownFile, shownFile } from '../shared/shown-file';

const CLICK_MS = 15_000;

const files = new Map<number, ShownFile>();
let click: { url: string; tabId: number; at: number } | undefined;

/** A response in the tab. True when it's the first PDF there. */
export function heard(tabId: number, r: { url: string; contentType?: string; type: string; size?: number }): boolean {
  if (r.type === 'main_frame' || files.has(tabId)) return false;
  const file = shownFile((r.contentType ?? '').split(';')[0]!.trim(), r.url);
  if (!file) return false;
  files.set(tabId, { ...file, ...(r.size ? { size: r.size } : {}) });
  return true;
}

/** A link to a PDF was clicked in the tab. */
export function clicked(url: string, tabId: number, now = Date.now()): void {
  click = { url, tabId, at: now };
}

export function openFile(tabId: number, opener: number | undefined, now = Date.now()): ShownFile | undefined {
  const known = files.get(tabId);
  if (known || !click || opener !== click.tabId || now - click.at > CLICK_MS) return known;
  const file = shownFile('application/pdf', click.url);
  click = undefined;
  if (file) files.set(tabId, file);
  return file;
}

/** Another page in the tab. */
export function forget(tabId: number): void {
  files.delete(tabId);
}
