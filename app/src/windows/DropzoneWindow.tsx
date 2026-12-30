import { useEffect, useRef, useState } from "react";
import { FloatingDrop } from "../components/FloatingDrop";
import { WindowFrame } from "../components/WindowFrame";
import { Icon } from "../design/icons";
import { api, inTauri } from "../lib/api";
import { useThrottledStore } from "../lib/asleep";
import { handleDrop } from "../lib/drop";
import { type DropView, dropView, followRun } from "../lib/floating";
import { formatSpeed } from "../lib/format";
import { t } from "../lib/i18n";
import { useApp } from "../lib/store";
import { attempt } from "../lib/ui";
import { win } from "../lib/win";

/** A click waits this long for a second one before it opens the list. */
const DOUBLE_MS = 260;
/** Moved this far with the button held, a press is a drag. */
const DRAG_PX = 4;

/**
 * The floating drop: fills with the running downloads. The shell shows and hides its window and
 * remembers its place (floating.rs). Links and .torrent files can be dropped on it.
 */
export default function DropzoneWindow() {
  const run = useRef(new Set<string>());
  // Once a second is enough for a window that stays on top while downloads run (#396). `beat`
  // makes the liquid sway with the numbers, so it is still when they are.
  const view = useThrottledStore(
    useApp,
    (s) => {
      run.current = followRun(run.current, s.items);
      return { ...dropView(run.current, s.items, s.progress), beat: Math.floor(Date.now() / 1000) % 2 };
    },
    1000,
  );
  const [over, setOver] = useState(false);
  const [flash, setFlash] = useState(false);
  const hover = useHover();
  const press = useRef<{ x: number; y: number } | null>(null);
  const dragged = useRef(false);
  const click = useRef<number | undefined>(undefined);
  const listed = useRef(false);
  useEffect(() => {
    if (!flash) return;
    const timer = window.setTimeout(() => setFlash(false), 900);
    return () => window.clearTimeout(timer);
  }, [flash]);
  useEffect(() => () => window.clearTimeout(click.current), []);
  const off = () => void attempt(api.updateSettings({ general: { floatingDrop: false } }));
  const running = view.kind === "running";
  return (
    <WindowFrame kind="dropzone" bare className="dropzone-frame" onClose={off}>
      <div
        className={`fdrop is-${view.kind}${over ? " is-over" : ""}${hover ? " is-hover" : ""}`}
        role="button"
        tabIndex={0}
        aria-label={t("Downloads. Click for the list, double-click to open Prism.")}
        onPointerDown={(e) => {
          dragged.current = false;
          press.current = e.button === 0 ? { x: e.screenX, y: e.screenY } : null;
        }}
        onPointerMove={(e) => {
          const from = press.current;
          if (!from || Math.hypot(e.screenX - from.x, e.screenY - from.y) < DRAG_PX) return;
          press.current = null;
          dragged.current = true;
          void win.drag();
        }}
        onPointerUp={() => {
          press.current = null;
        }}
        onPointerCancel={() => {
          press.current = null;
        }}
        onClick={(e) => {
          if (dragged.current) return;
          if (e.detail > 1) return;
          listed.current = false;
          window.clearTimeout(click.current);
          click.current = window.setTimeout(() => {
            listed.current = true;
            void attempt(api.toggleMini());
          }, DOUBLE_MS);
        }}
        onDoubleClick={() => {
          window.clearTimeout(click.current);
          // A slow double click (the system decides how slow): its first click already got to
          // the list, which goes back to how it was.
          if (listed.current) void attempt(api.toggleMini());
          listed.current = false;
          void attempt(api.showMain());
        }}
        onDragOver={(e) => {
          e.preventDefault();
          e.dataTransfer.dropEffect = "copy";
          // Files, not a link: the wheel opens over the drop and takes them.
          if (inTauri && !over && [...e.dataTransfer.types].includes("Files") && !e.dataTransfer.types.includes("text/uri-list")) void api.openWheel();
          setOver(true);
        }}
        onDragLeave={() => setOver(false)}
        onDrop={async (e) => {
          e.preventDefault();
          setOver(false);
          await handleDrop(e.dataTransfer);
          setFlash(true);
        }}
      >
        <div className="fdrop__ball">
          <FloatingDrop level={view.level ?? 0.4} lean={running ? view.beat * 2 - 1 : 0} failed={view.kind === "failed"} />
          <span className="fdrop__in">{flash ? <Badge icon="check" /> : <Middle view={view} />}</span>
          {view.count > 1 && <span className="fdrop__count">{view.count}</span>}
        </div>
        {running && view.speed > 0 && <span className="fdrop__speed">{formatSpeed(view.speed)}</span>}
        <button
          type="button"
          className="fdrop__close"
          aria-label={t("Turn off the floating drop")}
          onPointerDown={(e) => e.stopPropagation()}
          onDoubleClick={(e) => e.stopPropagation()}
          onClick={(e) => {
            e.stopPropagation();
            off();
          }}
        >
          <Icon name="close" size={12} strokeWidth={2.2} />
        </button>
      </div>
    </WindowFrame>
  );
}

const Badge = ({ icon }: { icon: "check" | "pause" | "close" | "arrow-down" }) => (
  <span className="fdrop__badge">
    <Icon name={icon} size={22} strokeWidth={2.4} />
  </span>
);

function Middle({ view }: { view: DropView }) {
  if (view.kind === "done") return <Badge icon="check" />;
  if (view.kind === "failed") return <Badge icon="close" />;
  if (view.kind === "paused") return <Badge icon="pause" />;
  if (view.kind === "idle" || view.level == null) return <Badge icon="arrow-down" />;
  // Rounded down: 100% only when it is all there.
  return <span className="fdrop__pct">{Math.floor(view.level * 100)}%</span>;
}

/** Whether the pointer is over the window, as the shell sees it: a Mac tells a page only while
 *  its window has the keyboard, which this one never does. */
function useHover(): boolean {
  const [hover, setHover] = useState(false);
  useEffect(() => {
    if (!inTauri) return;
    let gone = false;
    let stop: (() => void) | undefined;
    void import("@tauri-apps/api/event")
      .then(({ listen }) => listen<boolean>("drop-hover", (e) => setHover(e.payload)))
      .then((off) => {
        if (gone) off();
        else stop = off;
      })
      .catch(() => undefined);
    return () => {
      gone = true;
      stop?.();
    };
  }, []);
  return hover;
}
