import { DROP_CSS } from '../shared/drop';

/**
 * Styles for the drop over videos (inside a shadow root). Plain on purpose (#369): solid
 * colours, no backdrop-filter, filter or shadow, and nothing that keeps animating (the spinner
 * turns only while the open menu waits for the qualities). Chromium shows a video through the
 * GPU's overlay (which RTX Video Super Resolution and HDR need) only while nothing above it has
 * to read its pixels; a blurred, see-through button made it composite the video like any page
 * content instead.
 */
export const VIDEO_BUTTON_CSS = `
:host { all: initial; }
* { box-sizing: border-box; }
${DROP_CSS}
.wrap {
  --drop: 50px; --grip: 0px;
  position: fixed; top: 0; left: 0;
  font: 500 13px/1.25 "Plus Jakarta Sans", ui-sans-serif, system-ui, -apple-system, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif;
  color: #12304a;
  opacity: 0; transform: translate(var(--x, 0px), var(--y, 0px));
  transition: opacity .12s ease;
  pointer-events: none;
  -webkit-font-smoothing: antialiased;
}
.wrap.compact { --drop: 36px; }
.wrap.show { opacity: 1; }
.wrap.show .pill, .wrap.show .dismiss, .wrap.show .menu, .wrap.show .grip, .wrap.show .petal { pointer-events: auto; }
.controls { position: relative; display: flex; align-items: center; gap: 4px; }
/* "Let me move the video button" (#366): a grip before the drop; the whole of it can be dragged. */
.grip { display: none; }
.wrap.movable { --grip: 18px; }
.wrap.movable .grip {
  display: block; flex: none; width: 14px; height: 32px; border-radius: 7px; cursor: grab;
  background-image: radial-gradient(circle, #7d93aa 1px, transparent 1.5px);
  background-size: 4px 4px; background-position: center; background-repeat: space;
}
.wrap.movable .controls { touch-action: none; user-select: none; -webkit-user-select: none; }
.wrap.dragging, .wrap.dragging * { cursor: grabbing !important; transition: none !important; }
.glass { background: #f8fbfe; border: 1px solid #c6d8ec; }
.pill {
  position: relative; display: block; width: var(--drop); height: var(--drop); padding: 0; border: 0; border-radius: 50%;
  background: #e6f0fb; color: inherit; font: inherit; cursor: pointer; outline: none; user-select: none;
  transition: transform .16s ease;
}
.pill:hover, .pill[aria-expanded="true"] { transform: scale(1.06); }
.pill:active { transform: scale(.97); }
.pill:focus-visible, .dismiss:focus-visible, .petal:focus-visible { outline: 3px solid #1f70dc; outline-offset: 2px; }
.pill.err .badge { color: #c62f43; }
.pill.done .badge { color: #12805c; }
/* A word beside the drop: "Sending…", "Sent to ADM", or why it didn't work. */
.label {
  position: absolute; top: 50%; right: calc(100% + 8px); transform: translateY(-50%);
  padding: 7px 12px; border-radius: 999px; background: #f8fbfe; border: 1px solid #c6d8ec; font-weight: 600; white-space: nowrap;
}
.wrap.flip .label { right: auto; left: calc(100% + 8px); }
.label:empty { display: none; }
.dismiss {
  position: absolute; top: -7px; inset-inline-end: -7px; display: grid; place-items: center; width: 20px; height: 20px; padding: 0; border-radius: 50%;
  color: #465a6d; cursor: pointer; opacity: 0; transform: scale(.7); transition: opacity .12s ease, transform .12s ease;
}
.dismiss svg { width: 11px; height: 11px; }
.controls:hover .dismiss, .dismiss:focus-visible { opacity: 1; transform: none; }
.dismiss:hover { background: #e3effd; color: #12304a; }
/* What the drop offers, fanned around it. */
.petals { position: absolute; top: calc(var(--drop) / 2 - 21px); right: 0; display: none; flex-direction: column; align-items: flex-end; gap: 7px; }
.wrap.open .petals { display: flex; }
.wrap.up .petals { top: auto; bottom: calc(var(--drop) / 2 - 21px); flex-direction: column-reverse; }
.wrap.flip .petals { right: auto; left: 0; align-items: flex-start; }
.petal {
  --in: 0px; margin: 0 var(--in); display: flex; align-items: center; gap: 9px; height: 42px; padding: 0 17px 0 12px; border-radius: 21px;
  background: #f8fbfe; border: 1px solid #c6d8ec; color: inherit; font: inherit; font-weight: 600; white-space: nowrap; cursor: pointer; outline: none;
  max-width: min(300px, calc(100vw - 90px)); animation: petal .18s ease-out backwards; transition: background .12s ease, border-color .12s ease;
}
.petal span { overflow: hidden; text-overflow: ellipsis; }
.petal svg { flex: none; color: #1b6fd6; }
.petal:hover { background: #e3effd; border-color: #8db8ea; }
.petal:nth-child(1) { --in: calc(var(--drop) + var(--grip) + 9px); }
.petal:nth-child(2) { --in: calc(var(--drop) - 5px); animation-delay: .03s; }
.petal:nth-child(3) { --in: calc(var(--drop) - 26px); animation-delay: .06s; }
.petal:nth-child(n+4) { animation-delay: .09s; }
@keyframes petal { from { opacity: 0; transform: translateX(14px) scale(.94); } to { opacity: 1; transform: none; } }
.menu {
  position: absolute; left: var(--menu-x); top: calc(100% + 8px);
  width: var(--menu-width); max-height: var(--menu-height); overflow: auto;
  border-radius: 18px; padding: 8px;
  display: none;
  scrollbar-width: thin; scrollbar-color: #b9cbdf transparent;
}
.menu.open { display: block; animation: pop .14s ease-out; }
.menu.up { top: auto; bottom: calc(100% + 8px); }
.menu.up.open { animation-name: pop-up; }
@keyframes pop-up { from { opacity: 0; transform: translateY(4px); } to { opacity: 1; transform: none; } }
@keyframes pop { from { opacity: 0; transform: translateY(-4px); } to { opacity: 1; transform: none; } }
.adm-mark { display: block; flex: none; }
.head { display: flex; align-items: center; gap: 9px; padding: 6px 8px 10px; border-bottom: 1px solid #dfe9f4; margin-bottom: 4px; }
.head .t { flex: 1; min-width: 0; font-weight: 700; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.head .src { font-size: 11px; color: #5b6f83; }
.group { padding: 9px 8px 4px; font-size: 11.5px; font-weight: 600; color: #5b6f83; }
.item {
  display: flex; align-items: center; gap: 10px; width: 100%;
  padding: 8px; border: 0; border-radius: 12px; background: transparent;
  color: inherit; font: inherit; text-align: start; cursor: pointer;
}
.item:hover, .item:focus-visible { background: #e3effd; outline: none; }
.item .ic { flex: none; display: inline-flex; color: #1b6fd6; }
.item .tx { flex: 1; min-width: 0; }
.item .l { display: block; font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.item .d { display: block; margin-top: 2px; font-size: 11.5px; color: #5b6f83; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.item .go { opacity: 0; color: #1b6fd6; display: inline-flex; transition: opacity .12s; }
.item:hover .go { opacity: 1; }
.note { margin: 4px; padding: 9px 11px; border-radius: 12px; font-size: 12px; line-height: 1.4; color: #6d4410; background: #fff0dc; }
.empty, .loading { padding: 14px 10px; color: #465a6d; display: flex; align-items: center; gap: 10px; }
.spin { width: 16px; height: 16px; flex: none; border-radius: 50%; border: 2px solid #cfe0f2; border-top-color: #1f70dc; animation: r .7s linear infinite; }
@keyframes r { to { transform: rotate(360deg); } }
/* "Take a part": where it starts and ends. */
.part { padding: 6px 8px 8px; }
.end { display: grid; grid-template-columns: 1fr auto auto; align-items: center; gap: 2px 10px; margin-top: 10px; }
.end b { font-weight: 600; }
.end output { font-variant-numeric: tabular-nums; font-weight: 700; }
.end input { grid-column: 1 / -1; width: 100%; height: 26px; margin: 0; accent-color: #1f70dc; cursor: pointer; }
.now { height: 28px; padding: 0 11px; border: 1px solid #c6d8ec; border-radius: 14px; background: #ffffff; color: #1b6fd6; font: inherit; font-size: 12px; font-weight: 600; cursor: pointer; }
.now:hover { background: #e3effd; }
.get { width: 100%; height: 44px; margin-top: 12px; border: 0; border-radius: 22px; background: #1f70dc; color: #ffffff; font: inherit; font-weight: 700; cursor: pointer; }
.get:hover { background: #1a62c4; }
.now:focus-visible, .get:focus-visible, .end input:focus-visible { outline: 3px solid #8db8ea; outline-offset: 2px; }
@media (prefers-reduced-motion: reduce) { .wrap, .pill, .menu.open, .petal { transition: none; animation: none !important; } }
`;
