import { AnimatePresence } from "motion/react";
import { useEffect, useMemo, useRef } from "react";
import { Checkbox, Segmented } from "../components/Controls";
import { Icon } from "../design/icons";
import { api, type HubFound, type HubKind, type HubSource, type HubSystem, onCoreEvent } from "../lib/api";
import { arrivals } from "../lib/gridMotion";
import { askAgain, browserSearch, has, inBrowser, inOrder, isTaken, loadSources, search, searchFor, showMore, type SourceState, SYSTEMS, topicOf, useHub, workKey } from "../lib/hub";
import { t } from "../lib/i18n";
import { openUrl } from "../lib/links";
import { attempt } from "../lib/ui";
import { kindName, KINDS, Sources } from "./HubSources";
import { FollowTopic, Topics } from "./HubTopics";
import { KIND_ICON, Side, useTaken, WorkCard, WorkGrid, WorkPanel } from "./Works";

// Names that are the same in every language.
const IDEAS: Record<HubKind, string[]> = {
  video: ["Apollo 11", "Buster Keaton", "Istanbul", "Nosferatu"],
  picture: ["Istanbul", "Hubble", "Van Gogh", "Cappadocia"],
  audio: ["Dracula", "Beethoven", "Sherlock Holmes", "Jazz"],
  document: ["Tolstoy", "Ottoman", "Darwin", "Python"],
  program: ["VLC", "LibreOffice", "Blender", "OBS Studio"],
};

/** Free works in open archives and programs from their makers, found by words. */
export function HubView() {
  const { sources, asked, kind, system, results, state, more, commercial, panel, topics } = useHub();
  // A source may have been added in the browser meanwhile.
  useEffect(() => {
    const look = () => void loadSources();
    look();
    window.addEventListener("focus", look);
    return () => window.removeEventListener("focus", look);
  }, []);
  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    void onCoreEvent((e) => e.type === "topicsChanged" && useHub.setState({ topics: e.payload })).then((u) => (gone ? u() : (off = u)));
    void api.hubTopics().then((topics) => useHub.setState({ topics }));
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  const taken = useTaken();
  const works = useMemo(
    () => inOrder(sources, kind, results).filter((f) => !commercial || f.license?.commercial === true),
    [sources, kind, results, commercial],
  );
  const askedSources = sources.filter((s) => state[s.id]);
  const elsewhere = asked ? inBrowser(sources, kind, system) : [];
  const looking = askedSources.some((s) => state[s.id] === "looking");
  const open = panel && typeof panel === "object" ? panel.work : null;
  const waiting = topics.reduce((n, x) => n + x.waiting.length, 0);
  const followed = !!topicOf(topics, asked, kind);
  const toggle = (p: "sources" | "topics" | "follow") => useHub.setState({ panel: panel === p ? null : p });
  const isOpen = (f: HubFound) => !!open && workKey(open) === workKey(f);
  // Cards that just came in do so one after another; the others stay as they are.
  const order = useRef(new Map<string, number>());
  order.current = arrivals(order.current, works.map(workKey));

  return (
    <>
      <div className="titlerow" data-tauri-drag-region="deep">
        <div className="titlerow__text">
          <h1>{t("Discover")}</h1>
          <div className="sub">{kind === "program" ? t("Free to download, mostly from the maker’s own site. Some may ask for money later.") : t("Films, pictures, sounds and books that are free to keep")}</div>
        </div>
        <span className="spacer" />
        <button type="button" className="btn btn--sm" aria-pressed={panel === "topics"} onClick={() => toggle("topics")}>
          <Icon name="bell" size={15} /> {t("Followed topics")}
          {waiting > 0 && <span className="badge badge--accent tnum">{waiting}</span>}
        </button>
        <button type="button" className="btn btn--sm" aria-pressed={panel === "sources"} onClick={() => toggle("sources")}>
          <Icon name="options" size={15} /> {t("Sources")}
        </button>
      </div>
      <div className="filterrow" data-wrap data-tauri-drag-region="deep">
        <Segmented<HubKind> label={t("Discover")} value={kind} onChange={(k) => void search(useHub.getState().asked, k)} options={KINDS.map((k) => ({ value: k, label: kindName(k) }))} />
        {kind === "program" && <Segmented<HubSystem> label={t("System")} value={system} onChange={(s) => void searchFor(s)} options={(Object.keys(SYSTEMS) as HubSystem[]).map((s) => ({ value: s, label: SYSTEMS[s] }))} />}
        <span className="spacer" />
        {asked && kind !== "program" && (
          <button type="button" className="btn btn--ghost btn--sm" aria-pressed={panel === (followed ? "topics" : "follow")} onClick={() => toggle(followed ? "topics" : "follow")}>
            <Icon name={followed ? "check" : "bell"} size={14} /> {followed ? t("Following") : t("Follow")}
          </button>
        )}
        <Checkbox checked={commercial} onChange={(v) => useHub.setState({ commercial: v })}>
          {t("Commercial use allowed")}
        </Checkbox>
      </div>
      <div className="banner-stack" />
      <section className="listpanel hub">
        <div className="hub__main">
          {askedSources.length + elsewhere.length > 0 && (
            <div className="hub__asked" role="status">
              {askedSources.map((s) => (
                <SourceChip key={s.id} name={s.name} state={state[s.id]!} count={results[s.id]?.length ?? 0} onRetry={() => void askAgain(s.id)} />
              ))}
              {elsewhere.map((s) => (
                <BrowserChip key={s.id} source={s} words={asked} />
              ))}
            </div>
          )}
          {works.length > 0 ? (
            <div className="hub__scroll">
              <WorkGrid kind={kind}>
                {works.map((f) => (
                  <WorkCard key={workKey(f)} place={order.current.get(workKey(f)) ?? 0} work={f} source={sources.find((s) => s.id === f.source)?.name ?? ""} taken={isTaken(f, taken)} open={isOpen(f)} onOpen={() => useHub.setState({ panel: isOpen(f) ? null : { work: f } })} />
                ))}
              </WorkGrid>
              {Object.values(more).some(Boolean) && (
                <button type="button" className="btn hub__more" disabled={looking} onClick={() => void showMore()}>
                  {looking ? t("Looking…") : t("Show more")}
                </button>
              )}
            </div>
          ) : (
            <Blank kind={kind} asked={asked} looking={looking} none={sources.length > 0 && !sources.some((s) => s.on && has(s, kind, system))} elsewhere={askedSources.length ? [] : elsewhere} />
          )}
        </div>
        <AnimatePresence initial={false}>
          {open && (
            <Side key="work" label={open.title}>
              <WorkPanel key={workKey(open)} work={open} from={sources.find((s) => s.id === open.source)} taken={isTaken(open, taken)} onClose={() => useHub.setState({ panel: null })} />
            </Side>
          )}
          {panel === "topics" && (
            <Side key="topics" label={t("Followed topics")}>
              <Topics />
            </Side>
          )}
          {panel === "follow" && (
            <Side key="follow" label={t("Follow this topic")}>
              <FollowTopic key={`${kind} ${asked}`} />
            </Side>
          )}
          {panel === "sources" && (
            <Side key="sources" label={t("Sources")}>
              <Sources />
            </Side>
          )}
        </AnimatePresence>
      </section>
    </>
  );
}

function SourceChip({ name, state, count, onRetry }: { name: string; state: SourceState; count: number; onRetry: () => void }) {
  if (state === "broken")
    return (
      <button type="button" className="hub__chip" data-state={state} data-tip={t("Retry")} onClick={onRetry}>
        {t("{name} didn’t work", { name })} <Icon name="retry" size={12} />
      </button>
    );
  if (state === "busy" || state === "silent")
    return (
      <button type="button" className="hub__chip" data-state={state} data-tip={t("Retry")} onClick={onRetry}>
        {name} <small>{state === "busy" ? t("Busy") : t("No answer")}</small> <Icon name="retry" size={12} />
      </button>
    );
  return (
    <span className="hub__chip" data-state={state}>
      {name} <small className="tnum">{state === "looking" ? "…" : count}</small>
    </span>
  );
}

/** A site that lets no programs in: the words go there only with this click. */
function BrowserChip({ source, words }: { source: HubSource; words: string }) {
  return (
    <button type="button" className="hub__chip" data-tip={t("Open in browser")} onClick={() => void attempt(openUrl(browserSearch(source, words)))}>
      {t("Search on {site}", { site: source.name })} <Icon name="external" size={12} />
    </button>
  );
}

function Blank({ kind, asked, looking, none, elsewhere }: { kind: HubKind; asked: string; looking: boolean; none: boolean; elsewhere: HubSource[] }) {
  return (
    <div className="hub__blank">
      <span className="empty__icon">
        <Icon name={asked ? "search" : KIND_ICON[kind]} size={24} />
      </span>
      {looking ? (
        <b>{t("Looking…")}</b>
      ) : none ? (
        <>
          <b>{t("No source is on for this")}</b>
          <button type="button" className="btn btn--sm" onClick={() => useHub.setState({ panel: "sources" })}>
            {t("Sources")}
          </button>
        </>
      ) : elsewhere.length ? (
        <>
          <b>{t("These sites are searched in your browser")}</b>
          <div className="hub__ideas">
            {elsewhere.map((s) => (
              <BrowserChip key={s.id} source={s} words={asked} />
            ))}
          </div>
        </>
      ) : asked ? (
        <>
          <b>{t("Nothing found")}</b>
          <p>{t("Try fewer words, or English ones: most archives are written in English.")}</p>
        </>
      ) : (
        <>
          <b>{t("What are you looking for?")}</b>
          <p>{t("Type it in the box above. No link needed.")}</p>
          <div className="hub__ideas">
            {IDEAS[kind].map((w) => (
              <button key={w} type="button" className="hub__chip" onClick={() => void search(w)}>
                {w}
              </button>
            ))}
          </div>
        </>
      )}
    </div>
  );
}
