import { useEffect, useState } from "react";
import { Checkbox, Select, TextField } from "../components/Controls";
import { WindowFrame } from "../components/WindowFrame";
import { Icon } from "../design/icons";
import { api, type Follow, onCoreEvent } from "../lib/api";
import { formatAgo } from "../lib/format";
import { t } from "../lib/i18n";
import { PLAYLIST_CHOICES } from "../lib/playlistChoices";
import { useApp } from "../lib/store";
import { attempt, toast } from "../lib/ui";

const OLDER = 5;

/** Followed channels: their new videos download by themselves. */
export default function FollowWindow() {
  const height = useApp((s) => s.settings?.video.preferredHeight ?? 1080);
  const [list, setList] = useState<Follow[] | null>(null);
  const [url, setUrl] = useState("");
  const [picked, setPicked] = useState<string | null>(null);
  const [older, setOlder] = useState(false);
  const [adding, setAdding] = useState(false);
  const [checking, setChecking] = useState<string[]>([]);
  const choice = picked ?? PLAYLIST_CHOICES.find((c) => c.kind === "video" && (c.height ?? 0) > 0 && (c.height ?? 0) <= height)?.id ?? "v1080";

  useEffect(() => {
    void attempt(api.follows()).then((l) => setList(l ?? []));
    let off: (() => void) | undefined;
    let gone = false;
    void onCoreEvent((e) => e.type === "followsChanged" && setList(e.payload)).then((u) => (gone ? u() : (off = u)));
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  const add = async () => {
    if (!url.trim() || adding) return;
    setAdding(true);
    const f = await attempt(api.follow({ url: url.trim(), choice: PLAYLIST_CHOICES.find((c) => c.id === choice), latest: older ? OLDER : 0 }), t("Could not follow this link"));
    setAdding(false);
    if (f) {
      setUrl("");
      toast(t("Following {name}", { name: f.title }), { kind: "success" });
    }
  };
  const check = async (f: Follow) => {
    setChecking((c) => [...c, f.id]);
    const n = await attempt(api.checkFollow(f.id));
    setChecking((c) => c.filter((x) => x !== f.id));
    if (n !== undefined) toast(n ? t("New videos: {number}", { number: n }) : t("Nothing new"), { kind: n ? "success" : "info", body: f.title });
  };

  return (
    <WindowFrame kind="follow" title={t("Followed channels")} icon={<Icon name="bell" size={17} className="text-accent" />} className="followwin" minimizable>
      <div className="wbody">
        <form
          className="follow__add"
          onSubmit={(e) => {
            e.preventDefault();
            void add();
          }}
        >
          <TextField value={url} onChange={setUrl} label={t("Channel or playlist link")} placeholder={t("Channel or playlist link")} icon="link" autoFocus />
          <Select label={t("Quality")} value={choice} onChange={setPicked} width={150} options={PLAYLIST_CHOICES.map((c) => ({ value: c.id, label: t(c.label) }))} />
          <button type="submit" className="btn btn--primary" disabled={!url.trim() || adding}>
            <Icon name={adding ? "retry" : "plus"} size={15} className={adding ? "anim-spin" : undefined} /> {t("Follow")}
          </button>
        </form>
        <Checkbox checked={older} onChange={setOlder}>
          {t("Also download its last {number} videos", { number: OLDER })}
        </Checkbox>
        {list && !list.length ? (
          <div className="find__blank">
            <span className="empty__icon">
              <Icon name="bell" size={24} />
            </span>
            <b>{t("New videos come by themselves")}</b>
            <p>{t("Follow a channel, and Prism looks once an hour while it is open. What is new downloads by itself; what was there before stays there.")}</p>
          </div>
        ) : (
          <div className="follow__list">
            {list?.map((f) => (
              <div key={f.id} className={`follow${f.paused ? " is-paused" : ""}`}>
                <span className="thumb" style={f.thumbnail ? { backgroundImage: `url("${f.thumbnail}")` } : undefined} />
                <div className="follow__txt">
                  <b className="ellipsis" title={f.url}>
                    {f.title}
                  </b>
                  <small className={f.error ? "text-danger ellipsis" : "text-tertiary ellipsis"} title={f.error ?? undefined}>
                    {f.error
                      ? f.error
                      : [f.paused ? t("Paused") : f.checkedAt ? t("Last look: {when}", { when: formatAgo(f.checkedAt) }) : null, t("Downloaded: {number}", { number: f.taken })].filter(Boolean).join(" · ")}
                  </small>
                  {f.lastTitle && <small className="ellipsis text-secondary">{f.lastTitle}</small>}
                </div>
                <span className="badge">{t((f.choice as { label?: string })?.label ?? "")}</span>
                <button type="button" className="btn btn--icon btn--ghost btn--sm" disabled={checking.includes(f.id)} aria-label={t("Look now")} data-tip={t("Look now")} onClick={() => void check(f)}>
                  <Icon name="refresh-url" size={14} className={checking.includes(f.id) ? "anim-spin" : undefined} />
                </button>
                <button type="button" className="btn btn--icon btn--ghost btn--sm" aria-label={f.paused ? t("Resume") : t("Pause")} data-tip={f.paused ? t("Resume") : t("Pause")} onClick={() => void attempt(api.pauseFollow(f.id, !f.paused))}>
                  <Icon name={f.paused ? "resume" : "pause"} size={14} />
                </button>
                <button type="button" className="btn btn--icon btn--ghost btn--sm" aria-label={t("Stop following")} data-tip={t("Stop following")} onClick={() => void attempt(api.unfollow(f.id))}>
                  <Icon name="close" size={14} />
                </button>
              </div>
            ))}
          </div>
        )}
      </div>
    </WindowFrame>
  );
}
