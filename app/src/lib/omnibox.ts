// The box at the top of the main window: words search the list, a pasted address downloads.

import { extractUrls } from "./present";

/** The addresses in `text` when it holds nothing but addresses; otherwise none (it's a search). */
export function omniboxLinks(text: string): string[] {
  const words = text.split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const links = extractUrls(text);
  return links.length === new Set(words).size ? links : [];
}
