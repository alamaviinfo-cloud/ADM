import { useEffect, useLayoutEffect, useRef } from "react";

/**
 * The ground behind the chosen one of a few items: one element that slides to the next choice,
 * instead of each item having its own that comes and goes. Put it in the items' container (which
 * must be positioned); `chosen` is a selector for the item it stands behind.
 *
 * Only a new choice slides. When the same item moves (the panel gets wider, a section above it
 * opens) the mark is simply where the item is.
 */
export function SlideMark({ chosen, className = "" }: { chosen: string; className?: string }) {
  const ref = useRef<HTMLSpanElement>(null);
  const was = useRef<{ item: HTMLElement | null; at: string }>({ item: null, at: "" });
  const watch = useRef<ResizeObserver | null>(null);

  const place = () => {
    const mark = ref.current;
    if (!mark) return;
    const item = mark.parentElement?.querySelector<HTMLElement>(chosen) ?? null;
    const before = was.current;
    if (item !== before.item) {
      watch.current?.disconnect();
      if (item) watch.current?.observe(item);
    }
    if (!item) {
      mark.style.opacity = "0";
      was.current = { item: null, at: "" };
      return;
    }
    const at = `${item.offsetLeft} ${item.offsetTop} ${item.offsetWidth} ${item.offsetHeight}`;
    if (item === before.item && at === before.at) return;
    mark.toggleAttribute("data-glide", !!before.item && item !== before.item);
    mark.style.opacity = "";
    mark.style.transform = `translate(${item.offsetLeft}px, ${item.offsetTop}px)`;
    mark.style.width = `${item.offsetWidth}px`;
    mark.style.height = `${item.offsetHeight}px`;
    was.current = { item, at };
  };

  useLayoutEffect(place);
  useEffect(() => {
    watch.current = new ResizeObserver(place);
    if (was.current.item) watch.current.observe(was.current.item);
    return () => watch.current?.disconnect();
    // `place` only reads refs and its selector, which never changes for a mark.
  }, []);
  return <span ref={ref} className={`slidemark ${className}`} aria-hidden="true" />;
}
