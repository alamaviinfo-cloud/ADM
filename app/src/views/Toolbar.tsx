import { useEffect, useRef, useState } from "react";
import { useShallow } from "zustand/react/shallow";
import { IconButton } from "../components/IconButton";
import { Icon, type IconName } from "../design/icons";
import { actions } from "../lib/actions";
import { api } from "../lib/api";
import { formatBytes } from "../lib/format";
import { search as searchHub, useHub } from "../lib/hub";
import { t, tk } from "../lib/i18n";
import { omniboxLinks } from "../lib/omnibox";
import { canPause, canResume, displayName } from "../lib/present";
import { useApp } from "../lib/store";
import { attempt, useUi } from "../lib/ui";
import { win } from "../lib/win";
import { keyLabel } from "../lib/platform";

/** Toolbar buttons Settings › Appearance can hide (#224, #222); Add URL, Resume, Pause and Delete
 *  always stay. */
export const TOOLBAR_TOOLS = [
  ["start-all", tk("Start all"), "start-all"],
  ["stop-all", tk("Stop all"), "stop-all"],
  ["remove-completed", tk("Remove completed from the list"), "delete-completed"],
  ["queue", tk("Start and stop queue"), "start-queue"],
  ["scheduler", tk("Scheduler"), "scheduler"],
  ["grabber", tk("Site grabber"), "grabber"],
  ["batch", tk("Batch download"), "batch"],
  ["model", tk("Download a model from Hugging Face"), "model"],
  ["limiter", tk("Speed limit"), "speed-limiter"],
  ["mini", tk("Mini window"), "mini-mode"],
] as const satisfies readonly (readonly [string, string, IconName])[];
export type ToolbarTool = (typeof TOOLBAR_TOOLS)[number][0];

/** The top row: the search and link box, Add URL, and the window's own buttons. */
export function Toolbar() {
  const noTray = useApp((s) => s.settings?.general.hideTrayIcon ?? false);
  const compact = useApp((s) => s.settings?.appearance.compactView ?? false);
  return (
    <header className="toolbar" data-tauri-drag-region="deep">
      <Omnibox />
      <button type="button" className="btn btn--primary btn--lg" onClick={actions.openAddUrl} data-tip={t("Add a download address")} data-kbd="Ctrl N">
        <Icon name="plus" size={16} strokeWidth={2} />
        {t("Add URL")}
      </button>
      {/* Without a tray icon its Quit is gone, so the window has one (#60). */}
      {noTray && <IconButton icon="power" label={t("Quit Prism")} onClick={() => void api.quit()} />}
      {/* Settings is at the bottom of the sidebar; without the sidebar it's here. */}
      {compact && <IconButton icon="options" label={t("Settings")} kbd="Ctrl ," onClick={() => useUi.getState().openSheet({ kind: "settings" })} />}
      <Caption />
    </header>
  );
}

/** Every action on downloads as one row of buttons. What doesn't fit a narrow window (or long
 *  labels beside it) drops out of sight (#182). */
export function ToolStrip() {
  const selection = useApp((s) => s.selection);
  const sel = useApp(useShallow((s) => s.selection.map((id) => s.items[id]).filter(Boolean)));
  const view = useApp((s) => s.view);
  const queues = useApp((s) => s.queues);
  const limiter = useApp((s) => s.settings?.downloads.speedLimiterEnabled ?? false);
  const limit = useApp((s) => s.settings?.downloads.speedLimit ?? 0);
  const hiddenTools = useApp((s) => s.settings?.appearance.hiddenTools);
  const hasFinished = useApp((s) => Object.values(s.items).some((i) => i.status === "completed" && !i.trashed));
  // What "Start all" starts (as the core's resume_all picks them).
  const hasStartable = useApp((s) => Object.values(s.items).some((i) => !i.trashed && (i.status === "paused" || i.status === "failed" || i.status === "idle")));
  // What "Stop all" stops (running or waiting in a queue, as the core's pause_all picks them).
  const hasStoppable = useApp((s) => Object.values(s.items).some((i) => canPause(i.status)));
  const ui = useUi.getState;

  const queue = queues.find((q) => q.id === (view.kind === "queue" ? view.id : "main")) ?? queues[0];
  const anyResumable = sel.some((i) => canResume(i.status) || i.status === "queued");
  const anyPausable = sel.some((i) => canPause(i.status));
  // Buttons hidden in Settings › Appearance › Toolbar buttons (#224).
  const hidden = new Set(hiddenTools ?? []);
  const show = (id: ToolbarTool) => !hidden.has(id);

  return (
      <div className="toolbar__tools" role="toolbar" aria-label={t("Download actions")}>
      <IconButton icon="resume" label={t("Resume")} kbd="Space" disabled={!anyResumable} onClick={() => actions.resume(selection)} />
      <IconButton icon="pause" label={t("Pause")} kbd="Space" disabled={!anyPausable} onClick={() => actions.pause(selection)} />
      {show("start-all") && <IconButton icon="start-all" label={t("Start all")} disabled={!hasStartable} onClick={actions.resumeAll} />}
      {show("stop-all") && <IconButton icon="stop-all" label={t("Stop all")} disabled={!hasStoppable} onClick={actions.pauseAll} />}
      <span className="tb-sep" />
      <IconButton icon="delete" label={t("Delete")} kbd="Del" disabled={!selection.length} onClick={() => actions.requestDelete(selection)} />
      {show("remove-completed") && (
        <IconButton icon="delete-completed" label={t("Remove completed from the list")} disabled={!hasFinished} onClick={() => void attempt(api.removeCompleted(), t("Could not remove completed downloads"))} />
      )}
      {(show("queue") || show("scheduler")) && <span className="tb-sep" />}
      {show("queue") && (
        <>
          <IconButton icon="start-queue" label={queue ? t("Start {name}", { name: displayName(queue.name) }) : t("Start queue")} disabled={!queue || queue.running} onClick={() => queue && void attempt(api.startQueue(queue.id))} />
          <IconButton icon="stop-queue" label={queue ? t("Stop {name}", { name: displayName(queue.name) }) : t("Stop queue")} disabled={!queue || !queue.running} onClick={() => queue && void attempt(api.stopQueue(queue.id))} />
        </>
      )}
      {show("scheduler") && <IconButton icon="scheduler" label={t("Scheduler")} onClick={() => ui().openSheet({ kind: "scheduler", queueId: queue?.id })} />}
      {["grabber", "batch", "model", "limiter", "mini"].some((id) => show(id as ToolbarTool)) && <span className="tb-sep toolbar-wide-only" />}
      {show("grabber") && <IconButton icon="grabber" label={t("Site grabber")} onClick={() => ui().openSheet({ kind: "grabber" })} />}
      {show("batch") && <IconButton icon="batch" className="toolbar-wide-only" label={t("Batch download")} onClick={() => ui().openDialog({ kind: "batch" })} />}
      {show("model") && <IconButton icon="model" label={t("Download a model from Hugging Face")} onClick={() => void attempt(api.openWindow("model"))} />}
      {show("limiter") && (
        <IconButton
          icon="speed-limiter"
          className="toolbar-wide-only"
          label={limiter ? t("Speed limiter on · {limit}", { limit: `${formatBytes(limit)}/s` }) : t("Speed limiter off")}
          kbd="Ctrl L"
          pressed={limiter}
          onClick={() => void actions.toggleLimiter()}
        />
      )}
      {show("mini") && <IconButton icon="mini-mode" className="toolbar-wide-only" label={t("Mini window")} kbd="Ctrl Shift M" onClick={actions.toggleMini} />}
      </div>
  );
}

/** Words search the list as you type; a pasted address turns the box into a download box. In
 *  Discover the words go to the archives, on Enter. */
function Omnibox() {
  const hub = useApp((s) => s.view.kind === "hub");
  const listSearch = useApp((s) => s.search);
  const hubQuery = useHub((s) => s.query);
  const search = hub ? hubQuery : listSearch;
  // Kept apart from the search: an address would only empty the list.
  const [link, setLink] = useState("");
  const [busy, setBusy] = useState(false);
  const focusTick = useUi((s) => s.searchFocus);
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (focusTick) {
      ref.current?.focus();
      ref.current?.select();
    }
  }, [focusTick]);
  const links = omniboxLinks(link);

  const change = (value: string) => {
    const isLink = omniboxLinks(value).length > 0;
    setLink(isLink ? value : "");
    if (hub) useHub.setState({ query: isLink ? "" : value });
    else {
      // Words look in the list of downloads, which the add-ons are in front of.
      if (value && !isLink && ["addons", "addon"].includes(useApp.getState().view.kind)) useApp.getState().setView({ kind: "all" });
      useApp.getState().setSearch(isLink ? "" : value);
    }
  };
  const download = async () => {
    if (!links.length || busy) return;
    setBusy(true);
    const ok = links.length === 1 ? await actions.addUrl(links[0]!) : (await attempt(api.batchFromText(links.join("\n")), t("Could not add the links"))) !== undefined;
    setBusy(false);
    // A failed address stays in the box, to be corrected.
    if (ok) setLink("");
  };

  return (
    <form
      className="omnibox"
      role="search"
      data-link={links.length ? "" : undefined}
      onSubmit={(e) => {
        e.preventDefault();
        if (hub && !links.length) void searchHub();
        else void download();
      }}
    >
      <Icon name={links.length ? "link" : "search"} size={18} />
      <input
        ref={ref}
        value={link || search}
        placeholder={hub ? t("What are you looking for?") : t("Search or paste a link")}
        aria-label={hub ? t("What are you looking for?") : t("Search or paste a link")}
        spellCheck={false}
        autoComplete="off"
        onChange={(e) => change(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            change("");
            ref.current?.blur();
          }
          if (e.key === "ArrowDown") document.querySelector<HTMLElement>(".table__body")?.focus();
        }}
      />
      {link || search ? (
        <button type="button" className="search__clear" aria-label={t("Clear search")} onClick={() => change("")}>
          <Icon name="close" size={13} />
        </button>
      ) : (
        <span className="kbd">{keyLabel("Ctrl K")}</span>
      )}
      {links.length > 0 && (
        <button type="submit" className="btn btn--primary omnibox__go" disabled={busy}>
          <Icon name="download" size={15} strokeWidth={2} /> {t("Download")}
        </button>
      )}
      {hub && !links.length && !!search.trim() && (
        <button type="submit" className="btn btn--primary omnibox__go">
          {t("Search")}
        </button>
      )}
    </form>
  );
}

function Caption() {
  const [max, setMax] = useState(false);
  useEffect(() => {
    let off: (() => void) | undefined;
    void win.isMaximized().then(setMax);
    void win.onResized(() => void win.isMaximized().then(setMax)).then((u) => (off = u));
    return () => off?.();
  }, []);
  return (
    <div className="caption">
      <button type="button" className="caption__btn" aria-label={t("Minimize")} onClick={() => void win.minimize()}>
        <Icon name="minimize" size={16} strokeWidth={1.25} />
      </button>
      <button type="button" className="caption__btn" aria-label={max ? t("Restore") : t("Maximize")} onClick={() => void win.toggleMaximize()}>
        <Icon name={max ? "restore" : "maximize"} size={14} strokeWidth={1.5} />
      </button>
      <button type="button" className="caption__btn caption__btn--close" aria-label={t("Close to tray")} onClick={() => void win.close()}>
        <Icon name="close" size={16} strokeWidth={1.4} />
      </button>
    </div>
  );
}
