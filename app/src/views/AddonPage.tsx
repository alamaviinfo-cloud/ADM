import { AnimatePresence } from "motion/react";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { Segmented, Select, TextField } from "../components/Controls";
import { Icon } from "../design/icons";
import { again, back, lay, openPage, turnTo, usePage } from "../lib/addonPage";
import { aboutOf, pictureOf, useAddons } from "../lib/addons";
import type { AddonInfo, AddonItem, AddonPart, HubFound, PageState } from "../lib/api";
import { isTaken, workKey } from "../lib/hub";
import { t } from "../lib/i18n";
import { openUrl } from "../lib/links";
import { useApp } from "../lib/store";
import { attempt } from "../lib/ui";
import { Side, Thumb, useTaken, WorkCard, WorkPanel } from "./Works";

/** The pages of an add-on, drawn by ADM: it only says what is on them. */
export function AddonPage({ id }: { id: string }) {
  const addon = useAddons((s) => s.list).find((a) => a.id === id && a.on && a.screens.length > 0);
  // Switched off, removed, or without pages in a new version.
  useEffect(() => {
    if (!addon) useApp.getState().setView({ kind: "addons" });
  }, [addon]);
  return addon ? <Pages key={id} addon={addon} /> : null;
}

function Pages({ addon: a }: { addon: AddonInfo }) {
  const page = usePage();
  const [work, setWork] = useState<HubFound | null>(null);
  const taken = useTaken();
  const top = useRef<HTMLDivElement>(null);
  const known = a.screens.some((s) => s.id === page.screen);
  // It starts anew when it was changed: a new version, other settings.
  useEffect(() => {
    if (page.addon !== a.id) void openPage(a.id, a.screens[0]!.id);
    else if (!known) void turnTo(a.screens[0]!.id);
  }, [page.addon, known, a]);
  useEffect(() => {
    top.current?.scrollTo({ top: 0 });
    setWork(null);
  }, [page.parts]);

  const show = (w: HubFound) => setWork((now) => (now && workKey(now) === workKey(w) ? null : w));
  const { parts, wrong, busy } = page;
  return (
    <>
      <div className="titlerow" data-tauri-drag-region="deep">
        {page.past.length > 0 && (
          <button type="button" className="tb-btn addonpage__back" aria-label={t("Back")} data-tip={t("Back")} onClick={() => void back()}>
            <Icon name="chevron-left" size={18} />
          </button>
        )}
        <div className="titlerow__text">
          <h1>
            <bdi>{a.name}</bdi>
          </h1>
          <div className="sub">
            <bdi>{aboutOf(a.about)}</bdi>
          </div>
        </div>
        <span className="spacer" />
        <button type="button" className="tb-btn" aria-label={t("Refresh")} data-tip={t("Refresh")} disabled={busy} onClick={() => void again()}>
          <Icon name="retry" size={16} />
        </button>
      </div>
      <div className="filterrow" data-wrap data-tauri-drag-region="deep">
        {a.screens.length > 1 && <Segmented label={a.name} value={page.screen} onChange={(s) => void turnTo(s)} options={a.screens.map((s) => ({ value: s.id, label: aboutOf(s.title) }))} />}
      </div>
      <div className="banner-stack" />
      <section className="listpanel hub">
        <div className="hub__main" aria-busy={busy}>
          {wrong ? (
            <div className="hub__blank" role="alert">
              <span className="empty__icon">
                <Icon name="puzzle" size={24} />
              </span>
              <b>{wrong.text}</b>
              {wrong.body && <p>{wrong.body}</p>}
              <button type="button" className="btn btn--sm" onClick={() => void again()}>
                <Icon name="retry" size={13} /> {t("Retry")}
              </button>
            </div>
          ) : !parts?.length ? (
            <div className="hub__blank" role="status">
              <b>{parts && !busy ? t("There is nothing here") : t("Looking…")}</b>
            </div>
          ) : (
            <div ref={top} className="hub__scroll addonpage" data-busy={busy || undefined}>
              {parts.map((p, i) => (
                <PartView key={`${i} ${p.type}`} part={p} addon={a} state={page.state} open={work} taken={taken} onWork={show} />
              ))}
            </div>
          )}
        </div>
        <AnimatePresence initial={false}>
          {work && (
            <Side key="work" label={work.title}>
              <WorkPanel key={workKey(work)} work={work} from={{ name: a.name, addon: a.id, hosts: a.hosts }} taken={isTaken(work, taken)} onClose={() => setWork(null)} />
            </Side>
          )}
        </AnimatePresence>
      </section>
    </>
  );
}

interface Shown {
  addon: AddonInfo;
  state: PageState;
  open: HubFound | null;
  taken: Set<string>;
  onWork: (w: HubFound) => void;
}

function PartView({ part: p, ...shown }: { part: AddonPart } & Shown) {
  switch (p.type) {
    case "heading":
      return (
        <h2 className="addonpage__h">
          <bdi>{p.text}</bdi>
        </h2>
      );
    case "text":
      return (
        <p className="addonpage__text" dir="auto">
          {p.text}
        </p>
      );
    case "search":
      return <Words part={p} state={shown.state} />;
    case "choice": {
      const chosen = String(shown.state[p.id] ?? "");
      const value = p.options.some((o) => o.id === chosen) ? chosen : p.options[0]!.id;
      const choose = (v: string) => void lay({ ...p.state, [p.id]: v });
      const options = p.options.map((o) => ({ value: o.id, label: o.label }));
      return (
        <div className="addonpage__choice">
          {p.label && <bdi>{p.label}</bdi>}
          {p.options.length <= 5 ? <Segmented label={p.label || shown.addon.name} value={value} options={options} onChange={choose} /> : <Select label={p.label || shown.addon.name} value={value} options={options} onChange={choose} />}
        </div>
      );
    }
    case "button":
      return (
        <button type="button" className="btn addonpage__btn" onClick={() => void lay(p.state)}>
          <bdi>{p.label}</bdi>
        </button>
      );
    case "link":
      return (
        <button type="button" className="link-btn addonpage__btn" title={p.url} onClick={() => void attempt(openUrl(p.url))}>
          <bdi>{p.text}</bdi> <Icon name="external" size={12} />
        </button>
      );
    case "grid": {
      const kinds = new Set(p.items.map((it) => (it.is === "work" ? it.work.kind : "")));
      if (!p.items.length) return <None />;
      return (
        <div className="hub__grid" data-kind={kinds.size === 1 ? [...kinds][0] || undefined : undefined}>
          {p.items.map((it, i) =>
            it.is === "work" ? (
              <WorkCard key={workKey(it.work)} place={Math.min(i, 24)} work={it.work} source={shown.addon.name} taken={isTaken(it.work, shown.taken)} open={isOpen(it, shown.open)} onOpen={() => shown.onWork(it.work)} />
            ) : (
              <button key={`${i} ${it.title}`} type="button" className="hubcard" style={{ ["--i" as string]: Math.min(i, 24) }} onClick={() => void lay(it.state)}>
                <span className="hubcard__pic">
                  <WayPicture item={it} addon={shown.addon} size={30} />
                </span>
                <span className="hubcard__title">
                  <bdi>{it.title}</bdi>
                </span>
                <span className="hubcard__by ellipsis">{it.note}</span>
              </button>
            ),
          )}
        </div>
      );
    }
    case "list":
      if (!p.items.length) return <None />;
      return (
        <div className="addonpage__list">
          {p.items.map((it, i) => (
            <button key={it.is === "work" ? workKey(it.work) : `${i} ${it.title}`} type="button" className="addonrow" aria-pressed={it.is === "work" ? isOpen(it, shown.open) : undefined} onClick={() => (it.is === "work" ? shown.onWork(it.work) : void lay(it.state))}>
              <span className="addonrow__pic">{it.is === "work" ? <Thumb work={it.work} size={18} /> : <WayPicture item={it} addon={shown.addon} size={18} />}</span>
              <span className="addonrow__txt">
                <bdi className="ellipsis">{it.is === "work" ? it.work.title : it.title}</bdi>
                <small className="ellipsis">{it.is === "work" ? [it.work.by, it.work.year, it.work.note].filter(Boolean).join(" · ") : it.note}</small>
              </span>
              {it.is === "work" ? isTaken(it.work, shown.taken) && <Icon name="check" title={t("Downloaded")} size={14} strokeWidth={2.4} /> : <Icon name="chevron-right" className="addonrow__go" size={14} />}
            </button>
          ))}
        </div>
      );
  }
}

const None = () => <p className="addonpage__text">{t("There is nothing here")}</p>;

const isOpen = (it: AddonItem, open: HubFound | null) => it.is === "work" && !!open && workKey(open) === workKey(it.work);

function WayPicture({ item, addon, size }: { item: Extract<AddonItem, { is: "way" }>; addon: AddonInfo; size: number }) {
  const [broken, setBroken] = useState(false);
  const src = pictureOf({ source: `addon:${addon.id}`, thumb: item.thumb });
  return src && !broken ? <img src={src} alt="" loading="lazy" decoding="async" referrerPolicy="no-referrer" draggable={false} onError={() => setBroken(true)} /> : <Icon name="folder" size={size} strokeWidth={1.4} />;
}

function Words({ part: p, state }: { part: Extract<AddonPart, { type: "search" }>; state: PageState }) {
  const kept = String(state[p.id] ?? "");
  const [words, setWords] = useState(kept);
  useEffect(() => setWords(kept), [kept]);
  const label = p.label || t("Search");
  const look = (e: FormEvent) => {
    e.preventDefault();
    // The same words again: what there is now.
    if (words.trim() === kept) void again();
    else void lay({ ...p.state, [p.id]: words.trim() });
  };
  return (
    <form className="addonpage__search" role="search" onSubmit={look}>
      <TextField value={words} onChange={setWords} label={label} placeholder={label} icon="search" />
      <button type="submit" className="btn">
        {t("Search")}
      </button>
    </form>
  );
}
