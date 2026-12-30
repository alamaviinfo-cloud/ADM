// The main window's two moving edges: the sidebar's and the activity column's. Each is one number
// that follows its target like a spring and is written straight into the styles of what it parts,
// so React draws nothing while a panel moves, and a second click turns it round where it is.

import { animate, useMotionValue } from "motion/react";
import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";
import { clampSide, dragSide, PANEL, side, SIDE_DEFAULT, SIDE_MAX, SIDE_MIN, still } from "../lib/motion";
import { useUi } from "../lib/ui";

/** A step this small is someone dragging, or the window changing size: it is followed at once. */
const FOLLOW = 40;

function useEdge(target: number, draw: (at: number) => void, jump: boolean, arrived?: () => void) {
  const at = useMotionValue(target);
  const latest = useRef({ draw, arrived });
  latest.current = { draw, arrived };
  const first = useRef(true);
  useLayoutEffect(() => at.on("change", (v) => latest.current.draw(v)), [at]);
  useLayoutEffect(() => {
    const now = first.current || jump || still() || Math.abs(at.get() - target) < FOLLOW;
    first.current = false;
    if (now) {
      at.jump(target);
      latest.current.draw(target);
      latest.current.arrived?.();
      return;
    }
    const run = animate(at, target, { ...PANEL, restDelta: 0.4, onComplete: () => latest.current.arrived?.() });
    return () => run.stop();
  }, [at, target, jump]);
  // Whatever else is drawn again (a column that just appeared) stands where the edge is.
  useLayoutEffect(() => latest.current.draw(at.get()));
}

const px = (name: string) => parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name)) || 0;

/** The most the sidebar can take in this window; it only changes in small ones. */
function useMost(): number {
  const [most, setMost] = useState(() => clampSide(SIDE_MAX, window.innerWidth));
  useEffect(() => {
    const sync = () => setMost(clampSide(SIDE_MAX, window.innerWidth));
    window.addEventListener("resize", sync);
    return () => window.removeEventListener("resize", sync);
  }, []);
  return most;
}

/**
 * The sidebar between its icon rail and its full width. `--side-open` on it goes from 0 (rail) to
 * 1 (open): adm.css moves the icons, the texts and the buttons by it.
 */
export function useSideEdge(sheet: RefObject<HTMLElement | null>, compact: boolean) {
  const aside = useRef<HTMLElement>(null);
  const grip = useRef<HTMLDivElement>(null);
  const rail = useUi((s) => s.sidebarCollapsed);
  const chosen = useUi((s) => s.sidebarWidth);
  const width = Math.min(clampSide(chosen, Number.MAX_SAFE_INTEGER), useMost());
  const [narrow] = useState(() => px("--sidebar-w-collapsed"));
  useEdge(
    compact ? 0 : rail ? narrow : width,
    (at) => {
      if (sheet.current) sheet.current.style.insetInlineStart = `${at}px`;
      if (grip.current) grip.current.style.insetInlineStart = `${at - 4}px`;
      if (!aside.current) return;
      aside.current.style.width = `${at}px`;
      aside.current.style.setProperty("--side-open", String(Math.max(0, Math.min(1, (at - narrow) / (width - narrow)))));
    },
    compact,
  );

  const set = (next: { rail: boolean; width: number }) => {
    const ui = useUi.getState();
    if (ui.sidebarCollapsed !== next.rail) ui.setSidebarCollapsed(next.rail);
    if (ui.sidebarWidth !== next.width) ui.setSidebarWidth(next.width);
  };
  const gripProps = {
    ref: grip,
    role: "separator",
    "aria-orientation": "vertical" as const,
    "aria-valuenow": rail ? narrow : width,
    "aria-valuemin": narrow,
    "aria-valuemax": SIDE_MAX,
    tabIndex: 0,
    onPointerDown: (e: React.PointerEvent) => {
      if (e.button !== 0) return;
      e.preventDefault();
      // Folded away by the drag, it opens again as wide as it was before.
      const before = useUi.getState().sidebarWidth;
      const move = (ev: PointerEvent) => {
        const to = dragSide(side() === 1 ? ev.clientX : window.innerWidth - ev.clientX, window.innerWidth);
        set(to.rail ? { rail: true, width: before } : to);
      };
      const up = () => {
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
        window.removeEventListener("pointercancel", up);
        document.body.classList.remove("is-resizing");
      };
      document.body.classList.add("is-resizing");
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
      window.addEventListener("pointercancel", up);
    },
    onDoubleClick: () => set({ rail: false, width: SIDE_DEFAULT }),
    onKeyDown: (e: React.KeyboardEvent) => {
      const by = e.key === "ArrowRight" ? 16 : e.key === "ArrowLeft" ? -16 : 0;
      if (!by) return;
      e.preventDefault();
      const step = by * side();
      if (rail) set({ rail: step < 0, width: chosen });
      else set({ rail: width === SIDE_MIN && step < 0, width: clampSide(width + step, window.innerWidth) });
    },
  };
  return { aside, rail, gripProps };
}

/** The activity column: `shown` stays on until it has slid out. */
export function useActivityEdge(sheet: RefObject<HTMLElement | null>, open: boolean, compact: boolean) {
  const aside = useRef<HTMLElement>(null);
  const [full] = useState(() => px("--adm-activity"));
  const [left, setLeft] = useState(!open);
  if (open && left) setLeft(false);
  useEdge(
    open ? full : 0,
    (at) => {
      if (sheet.current) sheet.current.style.insetInlineEnd = `${at}px`;
      if (aside.current) aside.current.style.transform = at >= full ? "" : `translateX(${(full - at) * side()}px)`;
    },
    compact,
    () => setLeft(!open),
  );
  return { aside, shown: open || !left };
}
