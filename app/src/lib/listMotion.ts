// What the download list does when the downloads it shows change: glide to the new places, see off
// the rows that went, or simply be another page. DownloadTable.tsx draws it.

export interface Listing {
  ids: string[];
  /** The sidebar's view, as one word. */
  view: string;
  search: string;
}

export interface ListMove {
  /** Rows go to their new places instead of standing there at once. */
  glide: boolean;
  /** Rows that were on the screen and are gone from the list. */
  leaving: string[];
  /** Rows the list didn't have a moment ago. */
  arriving: Set<string>;
  /** Another view: the whole list comes in once. */
  swap: boolean;
}

export const MOST_LEAVING = 30;

/** `drawn`: the rows that were on the screen, of a list that may be thousands long. */
export function listMove(prev: Listing, next: Listing, drawn: string[]): ListMove {
  const swap = prev.view !== next.view;
  if (swap || prev.search !== next.search) return { glide: false, leaving: [], arriving: new Set(), swap };
  const now = new Set(next.ids);
  const before = new Set(prev.ids);
  return {
    glide: true,
    leaving: drawn.filter((id) => before.has(id) && !now.has(id)).slice(0, MOST_LEAVING),
    arriving: new Set(next.ids.filter((id) => !before.has(id))),
    swap: false,
  };
}
