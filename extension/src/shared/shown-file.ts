/**
 * A file the browser shows in the tab instead of saving it (a PDF): no download starts, so there
 * is nothing to capture, and the page offers it with a card instead (pure, tested).
 */
import { filenameFromUrl, isHandoffUrl } from './rules';

/** Setting: a click on a link to a PDF downloads it instead of opening it. Off unless asked for. */
export const PDF_DIRECT_KEY = 'adm.pdfDirect';

export interface ShownFile {
  url: string;
  name: string;
  size?: number;
}

/** `contentType`: what the tab's document is (`document.contentType`), whatever its address says. */
export function shownFile(contentType: string, address: string): ShownFile | undefined {
  if (!/^application\/(?:x-)?pdf$/i.test(contentType) || !isHandoffUrl(address)) return undefined;
  // `#page=3` is a place in the file, not another file.
  const url = address.replace(/#.*$/, '');
  return { url, name: filenameFromUrl(url) || new URL(url).hostname };
}
