import { type ReactNode, type RefObject, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { AdmMark } from "../components/AdmMark";
import { openMenuAt } from "../components/MenuHost";
import { SlideMark } from "../components/SlideMark";
import { Icon, type IconName } from "../design/icons";
import { patchSettings } from "../lib/actions";
import { useAddons } from "../lib/addons";
import { api } from "../lib/api";
import { APP_NAME } from "../lib/brand";
import { t } from "../lib/i18n";
import { categoryIcon, displayName } from "../lib/present";
import { type AppState, counts, useApp, type View } from "../lib/store";
import { openFind } from "../lib/spoken";
import { openSend, openTools, selectedFilePaths, selectedMediaPaths } from "../lib/tools";
import { attempt, useUi } from "../lib/ui";
import { openFolderLabel } from "../lib/platform";
import { AddonIcon } from "./AddonCard";
import { BrowserCard, SpeedCard } from "./StatusCards";

const same = (a: View, b: View) => a.kind === b.kind && ("id" in a ? a.id : "") === ("id" in b ? b.id : "");

function NavItem({ view, icon, own, label, extra, onContext }: { view: View; icon?: IconName; own?: ReactNode; label: string; extra?: ReactNode; onContext?: (e: React.MouseEvent) => void }) {
  const current = useApp((s) => same(s.view, view));
  const rail = useUi((s) => s.sidebarCollapsed);
  return (
    <button
      type="button"
      className="side-item"
      aria-current={current ? "true" : undefined}
      aria-label={rail ? label : undefined}
      data-tip={rail ? label : undefined}
      onClick={() => useApp.getState().setView(view)}
      onContextMenu={
        onContext &&
        ((e) => {
          e.preventDefault();
          onContext(e);
        })
      }
    >
      {own ?? (icon && <Icon name={icon} size={18} />)}
      <span className="side-item__label">{label}</span>
      {extra}
    </button>
  );
}

const Count = ({ n }: { n: number }) => <span className="count">{n}</span>;

/** A Tools entry: opens the Tools window (with the selected finished media files, if any). */
function ToolItem({ icon, label, tab }: { icon: IconName; label: string; tab: "convert" | "shrink" }) {
  const rail = useUi((s) => s.sidebarCollapsed);
  return (
    <button type="button" className="side-item" aria-label={rail ? label : undefined} data-tip={rail ? label : undefined} onClick={() => openTools({ tab, paths: selectedMediaPaths() })}>
      <Icon name={icon} size={18} />
      <span className="side-item__label">{label}</span>
    </button>
  );
}

/** The sidebar sections that can be hidden in Settings › Appearance (#224), with their icons.
 *  Categories have their own setting; queues and the grabber stay in the toolbar. */
export const SIDEBAR_SECTIONS = [
  ["queues", "Queues", "queue"],
  ["tools", "Tools", "convert"],
  ["grabber", "Grabber", "grabber"],
] as const;

/** Folds the sidebar into its icon rail, or opens it again (`useSideEdge` moves it there). */
export function toggleSidebar() {
  const ui = useUi.getState();
  ui.setSidebarCollapsed(!ui.sidebarCollapsed);
}

/** Behind the view that is open; drawn again whenever that changes. */
function NavMark() {
  useApp((s) => s.view);
  return <SlideMark chosen='.side-item[aria-current="true"]' />;
}

/** Its height follows what is in it, softly: the cards change shape when the sidebar folds. */
function Grow({ children }: { children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const inner = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const fit = () => {
      if (box.current && inner.current) box.current.style.height = `${inner.current.offsetHeight}px`;
    };
    fit();
    const ro = new ResizeObserver(fit);
    ro.observe(inner.current!);
    return () => ro.disconnect();
  }, []);
  return (
    <div className="side-grow" ref={box}>
      <div ref={inner}>{children}</div>
    </div>
  );
}

/** `cards`: the speed and browser cards live here when the activity column isn't shown. */
export function Sidebar({ cards, edge }: { cards: boolean; edge: RefObject<HTMLElement | null> }) {
  const items = useApp((s) => s.items);
  const c = useMemo(() => counts({ items } as AppState), [items]);
  const categories = useApp((s) => s.categories);
  const showCategories = useApp((s) => s.settings?.appearance.showCategories ?? true);
  // A category hidden from the sidebar can't stay the view nobody can leave by its own entry.
  useEffect(() => {
    if (!showCategories && useApp.getState().view.kind === "category") useApp.getState().setView({ kind: "all" });
  }, [showCategories]);
  const hiddenSidebar = useApp((s) => s.settings?.appearance.hiddenSidebar);
  const hidden = new Set(hiddenSidebar ?? []);
  const showQueues = !hidden.has("queues");
  const showGrabber = !hidden.has("grabber");
  // Likewise for a queue or grabber project whose section was just hidden.
  useEffect(() => {
    const kind = useApp.getState().view.kind;
    if ((!showQueues && kind === "queue") || (!showGrabber && kind === "grabber")) useApp.getState().setView({ kind: "all" });
  }, [showQueues, showGrabber]);
  const queues = useApp((s) => s.queues);
  const projects = useApp((s) => s.grabberProjects);
  // Add-ons with pages of their own.
  const paged = useAddons((s) => s.list).filter((a) => a.on && a.screens.length > 0);
  const ui = useUi.getState;
  // #239: the sidebar as a narrow icon rail, kept per viewer between launches.
  const rail = useUi((s) => s.sidebarCollapsed);
  // The list scrolls without a scrollbar: a soft fade at an edge says there's more there (with
  // the Tools section, Grabber and Trash can be below the edge in a small window).
  const navRef = useRef<HTMLElement>(null);
  const [moreBelow, setMoreBelow] = useState(false);
  const [moreAbove, setMoreAbove] = useState(false);
  useEffect(() => {
    const nav = navRef.current;
    if (!nav) return;
    const check = () => {
      setMoreAbove(nav.scrollTop > 2);
      setMoreBelow(nav.scrollTop + nav.clientHeight < nav.scrollHeight - 2);
    };
    check();
    nav.addEventListener("scroll", check, { passive: true });
    const ro = new ResizeObserver(check);
    ro.observe(nav);
    for (const child of Array.from(nav.children)) ro.observe(child);
    return () => {
      nav.removeEventListener("scroll", check);
      ro.disconnect();
    };
  }, [categories.length, queues.length, projects.length, paged.length]);

  const categoryMenu = (id: string) => (e: React.MouseEvent) => {
    const cat = useApp.getState().categories.find((x) => x.id === id);
    if (!cat) return;
    openMenuAt({ x: e.clientX, y: e.clientY }, [
      { label: t("Edit category…"), icon: "rename", onSelect: () => ui().openDialog({ kind: "category", category: cat }) },
      { label: openFolderLabel(), icon: "folder-open", disabled: !cat.saveDir, onSelect: () => cat.saveDir && void attempt(api.openPath(cat.saveDir)) },
      { separator: true },
      { label: t("Delete category"), icon: "delete", danger: true, disabled: cat.builtin, onSelect: () => void attempt(api.deleteCategory(cat.id), t("Could not delete the category")) },
    ]);
  };
  const queueMenu = (id: string) => (e: React.MouseEvent) => {
    const q = useApp.getState().queues.find((x) => x.id === id);
    if (!q) return;
    openMenuAt({ x: e.clientX, y: e.clientY }, [
      q.running
        ? { label: t("Stop queue"), icon: "stop-queue", onSelect: () => void attempt(api.stopQueue(q.id)) }
        : { label: t("Start queue"), icon: "start-queue", onSelect: () => void attempt(api.startQueue(q.id)) },
      { label: t("Edit schedule…"), icon: "scheduler", onSelect: () => ui().openSheet({ kind: "scheduler", queueId: q.id }) },
      { separator: true },
      { label: t("Delete queue"), icon: "delete", danger: true, disabled: q.builtin, onSelect: () => void attempt(api.deleteQueue(q.id), t("Could not delete the queue")) },
    ]);
  };

  return (
    <aside ref={edge} className="sidebar glass" aria-label={t("Library")} data-rail={rail || undefined} data-tauri-drag-region="deep">
      <div className="brand">
        <AdmMark size={30} />
        <span className="brand__name">
          {APP_NAME}
        </span>
        <button
          type="button"
          className="tb-btn"
          aria-label={rail ? t("Expand sidebar") : t("Collapse sidebar")}
          aria-expanded={!rail}
          data-tip={rail ? t("Expand sidebar") : t("Collapse sidebar")}
          data-kbd="Ctrl Alt S"
          onClick={toggleSidebar}
        >
          <Icon name="sidebar" size={16} />
        </button>
      </div>
      <nav className="nav" ref={navRef} data-more-below={moreBelow || undefined} data-more-above={moreAbove || undefined}>
        <NavMark />
        <NavItem view={{ kind: "hub" }} icon="compass" label={t("Discover")} />
        <NavItem view={{ kind: "addons" }} icon="puzzle" label={t("Add-ons")} />
        {paged.map((a) => (
          <NavItem key={a.id} view={{ kind: "addon", id: a.id }} own={<AddonIcon addon={a} size={18} bare />} label={a.name} />
        ))}
        <NavItem view={{ kind: "all" }} icon="all" label={t("All downloads")} extra={<Count n={c.all} />} />
        <NavItem view={{ kind: "status", id: "unfinished" }} icon="unfinished" label={t("Unfinished")} extra={<Count n={c.unfinished} />} />
        <NavItem view={{ kind: "status", id: "finished" }} icon="finished" label={t("Finished")} extra={<Count n={c.finished} />} />

        {showCategories && <Section title={t("Categories")} onAdd={() => ui().openDialog({ kind: "category" })} addLabel={t("New category")} />}
        {showCategories && categories.map((cat) => (
          <NavItem
            key={cat.id}
            view={{ kind: "category", id: cat.id }}
            icon={categoryIcon(cat)}
            label={displayName(cat.name)}
            extra={<Count n={c.byCategory[cat.id] ?? 0} />}
            onContext={categoryMenu(cat.id)}
          />
        ))}

        {showQueues && <Section title={t("Queues")} onAdd={() => ui().openSheet({ kind: "scheduler", queueId: "new" })} addLabel={t("New queue")} />}
        {showQueues && queues.map((q) => (
          <NavItem
            key={q.id}
            view={{ kind: "queue", id: q.id }}
            icon={q.schedule.enabled && !q.running ? "status-scheduled" : "queue"}
            label={displayName(q.name)}
            onContext={queueMenu(q.id)}
            extra={
              q.running ? (
                <span className="q-live" data-tip={t("Running")}>
                  <span className="status-dot status-dot--live" />
                  {c.byQueue[q.id] ?? 0}
                </span>
              ) : q.schedule.enabled && q.schedule.startTime ? (
                <span className="q-time" data-tip={t("Next scheduled start")}>
                  {q.schedule.startTime}
                </span>
              ) : (
                <Count n={c.byQueue[q.id] ?? 0} />
              )
            }
          />
        ))}

        {!hidden.has("tools") && (
          <>
            <Section title={t("Tools")} />
            <button type="button" className="side-item" title={t("Send files and text to devices nearby")} aria-label={rail ? t("Prism Send") : undefined} data-tip={rail ? t("Prism Send") : undefined} onClick={() => openSend(selectedFilePaths())}>
              <Icon name="send" size={18} />
              <span className="side-item__label">{t("Prism Send")}</span>
              <span className="badge badge--accent side-beta">{t("Beta")}</span>
            </button>
            <button type="button" className="side-item" title={t("Send links from your phone, wherever you are")} aria-label={rail ? t("From your phone") : undefined} data-tip={rail ? t("From your phone") : undefined} onClick={() => void attempt(api.openWindow("phone"))}>
              <Icon name="phone" size={18} />
              <span className="side-item__label">{t("From your phone")}</span>
            </button>
            <ToolItem icon="convert" label={t("Convert")} tab="convert" />
            <ToolItem icon="shrink" label={t("Make smaller")} tab="shrink" />
            <button type="button" className="side-item" title={t("Find the second somebody said it")} aria-label={rail ? t("Search inside videos") : undefined} data-tip={rail ? t("Search inside videos") : undefined} onClick={() => void openFind()}>
              <Icon name="search" size={18} />
              <span className="side-item__label">{t("Search inside videos")}</span>
            </button>
            <button type="button" className="side-item" title={t("New videos come by themselves")} aria-label={rail ? t("Followed channels") : undefined} data-tip={rail ? t("Followed channels") : undefined} onClick={() => void attempt(api.openWindow("follow"))}>
              <Icon name="bell" size={18} />
              <span className="side-item__label">{t("Followed channels")}</span>
            </button>
            <button type="button" className="side-item" title={t("Download a model from Hugging Face")} aria-label={rail ? t("AI models") : undefined} data-tip={rail ? t("AI models") : undefined} onClick={() => void attempt(api.openWindow("model"))}>
              <Icon name="model" size={18} />
              <span className="side-item__label">{t("AI models")}</span>
            </button>
          </>
        )}

        {showGrabber && <Section title={t("Grabber")} onAdd={() => ui().openSheet({ kind: "grabber", projectId: null })} addLabel={t("New grabber project")} />}
        {showGrabber && projects.map((p) => (
          <NavItem
            key={p.id}
            view={{ kind: "grabber", id: p.id }}
            icon="grabber-project"
            label={p.name}
            extra={<Count n={p.results.files?.length ?? 0} />}
            onContext={(e) =>
              openMenuAt({ x: e.clientX, y: e.clientY }, [
                { label: t("Open project…"), icon: "grabber", onSelect: () => ui().openSheet({ kind: "grabber", projectId: p.id }) },
                { separator: true },
                { label: t("Delete project"), icon: "delete", danger: true, onSelect: () => void attempt(api.deleteGrabberProject(p.id).then(() => api.grabberProjects()).then((g) => useApp.setState({ grabberProjects: g }))) },
              ])
            }
          />
        ))}
        {/* Trash sits under the Grabber heading; without it, a line keeps it out of the section above. */}
        {!showGrabber && <div className="side-divider" role="separator" />}
        <NavItem
          view={{ kind: "trash" }}
          icon="trash"
          label={t("Trash")}
          extra={<Count n={c.trash} />}
          onContext={(e) => openMenuAt({ x: e.clientX, y: e.clientY }, [{ label: t("Empty trash"), icon: "delete", danger: true, disabled: !c.trash, onSelect: () => void attempt(api.emptyTrash(), t("Could not empty the trash")) }])}
        />
      </nav>
      <Grow>
        {cards && <SpeedCard rail={rail} />}
        {cards && !rail && <BrowserCard />}
      </Grow>
      <SideFooter rail={rail} browser={cards} />
    </aside>
  );
}

function Section({ title, onAdd, addLabel }: { title: string; onAdd?: () => void; addLabel?: string }) {
  return (
    <div className="side-section">
      <span className="t-overline">{title}</span>
      {onAdd ? (
        <button type="button" className="side-section__add" aria-label={addLabel} data-tip={addLabel} onClick={onAdd}>
          <Icon name="plus" size={14} />
        </button>
      ) : (
        <span className="side-section__add" style={{ visibility: "hidden" }} aria-hidden="true" />
      )}
    </div>
  );
}

function SideFooter({ rail, browser }: { rail: boolean; browser: boolean }) {
  const theme = useApp((s) => s.settings?.appearance.theme ?? "system");
  const resolved = document.documentElement.dataset.theme;
  return (
    <div className="side-foot" data-browser={(rail && browser) || undefined}>
      {rail && browser && <BrowserCard rail />}
      <button type="button" className="side-foot__settings" aria-label={t("Settings")} data-tip={rail ? t("Settings") : undefined} data-kbd="Ctrl ," onClick={() => useUi.getState().openSheet({ kind: "settings" })}>
        <Icon name="settings" size={18} />
        <span className="ellipsis">{t("Settings")}</span>
      </button>
      <button
        type="button"
        className="tb-btn side-foot__theme"
        aria-label={t("Toggle theme")}
        data-tip={theme === "dark" ? t("Theme: dark") : theme === "light" ? t("Theme: light") : t("Theme: system")}
        onClick={() => void patchSettings({ appearance: { theme: resolved === "dark" ? "light" : "dark" } })}
      >
        <Icon name={resolved === "dark" ? "moon" : "sun"} size={16} />
      </button>
    </div>
  );
}
