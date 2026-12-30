// What moves in the main window, in one place: whether anything may move at all, the springs the
// panels follow, and how wide the sidebar can be. The calculations are pure, so they are tested.

/** Nothing moves: Settings › Appearance, the system's own setting, or lightweight mode. */
export const still = (): boolean => typeof document === "undefined" || document.documentElement.classList.contains("reduce-motion");

/** -1 when the interface runs right to left, for the few things that move by `translateX`. */
export const side = (): 1 | -1 => (document.documentElement.dir === "rtl" ? -1 : 1);

/** Panels: quick to leave, soft to arrive, no bounce. Turned round half way it keeps its speed. */
export const PANEL = { type: "spring", stiffness: 420, damping: 40, mass: 1 } as const;
export const EASE_OUT = "cubic-bezier(0.16, 1, 0.3, 1)";

export const SIDE_DEFAULT = 236;
export const SIDE_MIN = 200;
export const SIDE_MAX = 360;
/** Narrower than this while dragging, the sidebar folds into its icon rail. */
const SIDE_FOLD = 160;
/** What the list always keeps beside the sidebar. */
const LIST_ROOM = 524;

/** The sidebar's width for a window: the one chosen (or stored), as far as there is room for it. */
export function clampSide(wanted: unknown, windowWidth: number): number {
  const w = typeof wanted === "number" && Number.isFinite(wanted) ? wanted : SIDE_DEFAULT;
  return Math.round(Math.max(SIDE_MIN, Math.min(w, SIDE_MAX, windowWidth - LIST_ROOM)));
}

/** Where dragging the sidebar's edge to `x` (from its own side of the window) leaves it. */
export const dragSide = (x: number, windowWidth: number): { rail: boolean; width: number } => ({
  rail: x < SIDE_FOLD,
  width: clampSide(x, windowWidth),
});
