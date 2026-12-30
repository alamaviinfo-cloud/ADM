// Discover's cards: they glide when the grid has to lay them out anew, and the picture of the card
// one clicks flies to its place in the details and back. Web Animations on a few elements, so
// React has nothing to draw.

import { type RefObject, useLayoutEffect, useRef } from "react";
import { EASE_OUT, still } from "./motion";

/** Cards this far outside the visible part don't need to be seen moving. */
const NEAR = 300;

type Place = { x: number; y: number };

/** How far something still has to go of a move that is under way. */
function offset(el: Element): Place {
  const m = new DOMMatrixReadOnly(getComputedStyle(el).transform);
  return { x: m.m41, y: m.m42 };
}

/**
 * The children of `grid` glide to their new places when they are drawn in another order or the
 * grid gets another number of columns. A window that only gets a little wider moves them along
 * with it, as before.
 */
export function useGlidingGrid(grid: RefObject<HTMLElement | null>) {
  const places = useRef(new Map<Element, Place>());
  const columns = useRef(0);

  const settle = (glide: boolean) => {
    const el = grid.current;
    if (!el) return;
    const before = places.current;
    const cards = Array.from(el.children) as HTMLElement[];
    const next = new Map<Element, Place>(cards.map((c) => [c, { x: c.offsetLeft, y: c.offsetTop }]));
    places.current = next;
    const count = new Set(cards.map((c) => c.offsetLeft)).size;
    const play = (glide || (columns.current !== 0 && count !== columns.current)) && !still();
    columns.current = count;
    if (!play) return;
    const scroller = el.parentElement!;
    const top = scroller.scrollTop - NEAR;
    const bottom = scroller.scrollTop + scroller.clientHeight + NEAR;
    const seen = (p: Place) => p.y > top && p.y < bottom;
    const moves = cards.flatMap((c) => {
      const from = before.get(c);
      const to = next.get(c)!;
      if (!from || (from.x === to.x && from.y === to.y) || !(seen(from) || seen(to))) return [];
      const now = offset(c);
      return [{ c, x: from.x - to.x + now.x, y: from.y - to.y + now.y }];
    });
    for (const { c, x, y } of moves) {
      for (const a of c.getAnimations()) if (a.id === "glide") a.cancel();
      c.animate([{ transform: `translate(${x}px, ${y}px)` }, { transform: "none" }], { id: "glide", duration: 340, easing: EASE_OUT });
    }
  };

  useLayoutEffect(() => settle(true));
  useLayoutEffect(() => {
    const el = grid.current;
    if (!el) return;
    const ro = new ResizeObserver(() => settle(false));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
}

/** The order in which cards that weren't there before come in: `--i`, kept for as long as a card is. */
export function arrivals(known: Map<string, number>, keys: string[]): Map<string, number> {
  const next = new Map<string, number>();
  let fresh = 0;
  for (const k of keys) next.set(k, known.get(k) ?? Math.min(fresh++, 12));
  return next;
}

const FLIGHT_MS = 360;

/** Where something will be once the card or the panel it is in has stopped moving. */
function atRest(el: Element): DOMRect {
  const r = el.getBoundingClientRect();
  const mover = el.closest(".hub__side, .hubcard");
  const o = mover ? offset(mover) : { x: 0, y: 0 };
  return new DOMRect(r.x - o.x, r.y - o.y, r.width, r.height);
}

/** What flies for a work: its picture's whole frame, or a program's icon alone. */
const flyer = (frame: Element | null | undefined) => (frame?.closest('[data-kind="program"]') ? frame.querySelector("img") : (frame ?? null));

/**
 * Flies a copy of the picture in the frame `source` to the frame `goal`, over everything else, and
 * shows the one there when it lands. Without a picture, or when one of the two is out of sight,
 * nothing flies. `take`: the picture leaves its old place at once.
 */
export function flyPicture(source: Element | null | undefined, goal: Element | null | undefined, take = false) {
  const from = flyer(source);
  const to = flyer(goal);
  const img = source?.querySelector("img");
  if (!from || !to || !img?.complete || !img.naturalWidth || still()) return;
  const a = from.getBoundingClientRect();
  const b = atRest(to);
  const inSight = (r: DOMRect) => r.width > 0 && r.bottom > 0 && r.top < window.innerHeight;
  if (!inSight(a) || !inSight(b)) return;
  const copy = document.createElement("div");
  copy.className = "flying";
  copy.setAttribute("aria-hidden", "true");
  const picture = img.cloneNode() as HTMLImageElement;
  picture.loading = "eager";
  // It flies the way the card shows it, both ways: the details show the whole picture instead.
  picture.style.objectFit = getComputedStyle((take ? goal?.querySelector("img") : img) ?? img).objectFit;
  if (take) from.animate([{ opacity: 0 }, { opacity: 0 }], { duration: FLIGHT_MS, fill: "forwards" });
  copy.append(picture);
  document.body.append(copy);
  const at = (r: DOMRect, el: Element) => ({ left: `${r.left}px`, top: `${r.top}px`, width: `${r.width}px`, height: `${r.height}px`, borderRadius: getComputedStyle(el).borderRadius });
  const timing = { duration: FLIGHT_MS, easing: EASE_OUT };
  const flight = copy.animate([at(a, from), at(b, to)], { ...timing, fill: "forwards" });
  // The place it goes to is empty until it is there; a different fit fades over at the end.
  to.animate([{ opacity: 0 }, { opacity: 0, offset: 0.7 }, { opacity: 1 }], { duration: FLIGHT_MS });
  copy.animate([{ opacity: 1 }, { opacity: 1, offset: 0.75 }, { opacity: 0 }], { duration: FLIGHT_MS + 60, fill: "forwards" });
  const land = () => copy.remove();
  flight.finished.then(() => window.setTimeout(land, 60), land);
}
