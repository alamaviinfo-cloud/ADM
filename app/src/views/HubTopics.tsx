import { type FormEvent, useState } from "react";
import { Select } from "../components/Controls";
import { Icon } from "../design/icons";
import { api, type HubTopic, type HubTopicWaiting } from "../lib/api";
import { formatAgo, formatBytes } from "../lib/format";
import { topicSources, useHub } from "../lib/hub";
import { t } from "../lib/i18n";
import { attempt, toast } from "../lib/ui";
import { kindName } from "./HubSources";

const GB = 1024 ** 3;
const PER_DAY = [1, 3, 5, 10];
const SIZES = [GB / 2, 2 * GB, 10 * GB, 0];

/** What went wrong, in plain words. */
const why = (e: unknown) => {
  const s = String(e);
  if (s.includes("topic-there")) return t("This topic is followed already.");
  if (s.includes("topic-many")) return t("No more topics can be followed. Stop following one first.");
  if (s.includes("topic-license")) return t("Not for commercial use");
  if (s.includes("source-nofiles")) return t("No file was found on its page.");
  return t("No answer");
};

const reason = (w: HubTopicWaiting) =>
  ({ count: t("More than a day’s share"), size: t("Larger than allowed"), unknown: t("Its size is unknown"), name: t("There is one with the same name"), files: t("No file was found on its page."), silent: t("No answer") })[w.why];

function Head({ title }: { title: string }) {
  return (
    <div className="hub__head">
      <h2>{title}</h2>
      <button type="button" className="tb-btn" aria-label={t("Close")} onClick={() => useHub.setState({ panel: null })}>
        <Icon name="close" size={14} />
      </button>
    </div>
  );
}

function Limits({ perDay, maxBytes, onChange }: { perDay: number; maxBytes: number; onChange: (c: { perDay?: number; maxBytes?: number }) => void }) {
  return (
    <div className="topic__limits">
      <span>
        <small>{t("Most works a day")}</small>
        <Select label={t("Most works a day")} value={perDay} onChange={(n) => onChange({ perDay: n })} options={PER_DAY.map((n) => ({ value: n, label: String(n) }))} />
      </span>
      <span>
        <small>{t("Largest work")}</small>
        <Select label={t("Largest work")} value={maxBytes} onChange={(n) => onChange({ maxBytes: n })} options={SIZES.map((n) => ({ value: n, label: n ? formatBytes(n) : t("No limit") }))} />
      </span>
    </div>
  );
}

/** Follows what was just searched for. */
export function FollowTopic() {
  const { asked, kind, commercial, sources } = useHub();
  const [limits, setLimits] = useState({ perDay: 3, maxBytes: 2 * GB });
  const [busy, setBusy] = useState(false);
  const names = topicSources(sources, kind).map((s) => s.name);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    try {
      await api.hubFollowTopic({ words: asked, kind, commercial, ...limits });
      useHub.setState({ panel: "topics" });
    } catch (e) {
      toast(why(e), { kind: "error" });
    }
    setBusy(false);
  };
  return (
    <form className="topicform" onSubmit={(e) => void submit(e)}>
      <Head title={t("Follow this topic")} />
      <div className="hub__body">
        <div>
          <b className="topic__words">
            <bdi>{asked}</bdi>
          </b>
          <p className="hubwork__by">{[kindName(kind), commercial ? t("Commercial use allowed") : ""].filter(Boolean).join(" · ")}</p>
        </div>
        <p className="topic__note">{t("What is there now stays there. What appears later downloads by itself; Prism looks every six hours while it is open.")}</p>
        <Limits {...limits} onChange={(c) => setLimits((l) => ({ ...l, ...c }))} />
        <p className="topic__note">{names.length ? t("Looks on: {sites}", { sites: names.join(", ") }) : t("No source is on for this")}</p>
      </div>
      <div className="hub__foot">
        <button type="submit" className="btn btn--primary btn--lg" disabled={busy || !names.length}>
          <Icon name="bell" size={16} /> {t("Follow")}
        </button>
      </div>
    </form>
  );
}

/** The topics that are followed, and the works that didn't come by themselves. */
export function Topics() {
  const topics = useHub((s) => s.topics);
  return (
    <>
      <Head title={t("Followed topics")} />
      <div className="hub__body">
        {topics.length ? (
          topics.map((x) => <Topic key={x.id} topic={x} />)
        ) : (
          <p className="topic__note">{t("New works can come by themselves: search for something here, then press Follow.")}</p>
        )}
      </div>
    </>
  );
}

function Topic({ topic: x }: { topic: HubTopic }) {
  const [open, setOpen] = useState(false);
  const named = (state: string) => x.sources.filter((s) => s.state === state).map((s) => s.name).join(", ");
  const [blind, silent] = [named("blind"), named("silent")];
  const status = x.looking ? t("Looking…") : x.paused ? t("Paused") : x.checkedAt ? t("Last look: {when}", { when: formatAgo(x.checkedAt) }) : t("No answer");
  const check = async () => {
    try {
      const came = await api.hubCheckTopic(x.id);
      toast(came.taken || came.waiting ? t("New works: {number}", { number: came.taken + came.waiting }) : t("Nothing new"), { kind: came.taken ? "success" : "info", body: x.words });
    } catch (e) {
      toast(why(e), { kind: "error", body: x.words });
    }
  };
  return (
    <section className={`topic${x.paused ? " is-paused" : ""}`} aria-label={x.words}>
      <div className="topic__row">
        <b className="topic__txt topic__words ellipsis" title={x.words}>
          <bdi>{x.words}</bdi>
        </b>
        <button type="button" className="tb-btn" disabled={x.looking || x.paused} aria-label={t("Look now")} data-tip={t("Look now")} onClick={() => void check()}>
          <Icon name="refresh-url" size={14} className={x.looking ? "anim-spin" : undefined} />
        </button>
        <button type="button" className="tb-btn" aria-label={x.paused ? t("Resume") : t("Pause")} data-tip={x.paused ? t("Resume") : t("Pause")} onClick={() => void attempt(api.hubChangeTopic(x.id, { paused: !x.paused }))}>
          <Icon name={x.paused ? "resume" : "pause"} size={14} />
        </button>
        <button type="button" className="tb-btn" aria-expanded={open} aria-label={t("Options")} data-tip={t("Options")} onClick={() => setOpen(!open)}>
          <Icon name="options" size={14} />
        </button>
        <button type="button" className="tb-btn" aria-label={t("Stop following")} data-tip={t("Stop following")} onClick={() => void attempt(api.hubUnfollowTopic(x.id))}>
          <Icon name="close" size={14} />
        </button>
      </div>
      <small className="ellipsis">{[kindName(x.kind), status].join(" · ")}</small>
      {open && <Limits perDay={x.perDay} maxBytes={x.maxBytes} onChange={(c) => void attempt(api.hubChangeTopic(x.id, c))} />}
      <small className="ellipsis" title={x.lastTitle ?? undefined}>
        {[t("Downloaded: {number}", { number: x.taken }), x.lastTitle].filter(Boolean).join(" · ")}
      </small>
      {silent && <small className="text-warning">{t("No answer from: {sites}", { sites: silent })}</small>}
      {blind && <small>{t("Too many results to tell what is new: {sites}. More words may help.", { sites: blind })}</small>}
      {x.waiting.length > 0 && (
        <div className="topic__waiting">
          <b>{t("Waiting for you: {number}", { number: x.waiting.length })}</b>
          {x.waiting.map((w) => (
            <Waits key={w.key} topic={x.id} work={w} />
          ))}
        </div>
      )}
    </section>
  );
}

function Waits({ topic, work: w }: { topic: string; work: HubTopicWaiting }) {
  const [busy, setBusy] = useState(false);
  const take = async () => {
    setBusy(true);
    try {
      await api.hubTakeWaiting(topic, w.key);
    } catch (e) {
      toast(why(e), { kind: "error", body: w.found.title });
    }
    setBusy(false);
  };
  return (
    <div className="topic__row">
      <button type="button" className="topic__txt" title={w.found.title} onClick={() => useHub.setState({ panel: { work: w.found } })}>
        <span className="ellipsis">
          <bdi>{w.found.title}</bdi>
        </span>
        <small className="ellipsis">{[reason(w), w.found.size ? formatBytes(w.found.size) : ""].filter(Boolean).join(" · ")}</small>
      </button>
      <button type="button" className="tb-btn" disabled={busy} aria-label={`${t("Download")}: ${w.found.title}`} data-tip={t("Download")} onClick={() => void take()}>
        <Icon name="download" size={14} />
      </button>
      <button type="button" className="tb-btn" aria-label={`${t("Take off the list")}: ${w.found.title}`} data-tip={t("Take off the list")} onClick={() => void attempt(api.hubDropWaiting(topic, w.key))}>
        <Icon name="close" size={14} />
      </button>
    </div>
  );
}
