/**
 * Clicks on links to PDFs. The tab one opens may ask for it (a site's own viewer, see
 * `background/open-file.ts`); or, with "Send PDF links straight to ADM", the app gets the file and
 * nothing opens.
 */
import { sendInternal } from '../shared/api';
import type { ActionResult } from '../shared/messages';
import { fileOf } from '../shared/page-files';
import { linkFrom } from './bypass';

let direct = false;

export function setPdfDirect(on: boolean): void {
  direct = on;
}

function onClick(e: MouseEvent): void {
  if (!e.isTrusted || e.button !== 0) return;
  const url = linkFrom(e);
  if (!url || !/^https?:/i.test(url)) return;
  const file = fileOf({ url, text: '' });
  if (file?.ext !== 'PDF') return;
  // A key held on the click: the browser's own way (a new tab, its download, the bypass key).
  if (!direct || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return void sendInternal({ kind: 'pdfClicked', url });
  e.preventDefault();
  e.stopImmediatePropagation();
  void sendInternal<ActionResult>({ kind: 'getFile', url: file.url }).then((r) => {
    // ADM isn't there: the link does what it always did.
    if (!r?.ok) location.assign(url);
  });
}

export function initPdfLinks(): void {
  window.addEventListener('click', onClick, { capture: true });
}
