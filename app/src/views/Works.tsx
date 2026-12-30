// A work of Discover's, as a card and with its files. The pages of add-ons show theirs the same way.

import { motion, useIsPresent } from "motion/react";
import { type ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Checkbox } from "../components/Controls";
import { Icon, type IconName } from "../design/icons";
import { elsewhere as notOwn, pictureOf, why } from "../lib/addons";
import { api, type HubFound, type HubKind, type HubOpened, type HubSource, type HubSystem } from "../lib/api";
import { formatBytes, formatClock } from "../lib/format";
import { flyPicture, useGlidingGrid } from "../lib/gridMotion";
import { creditLine, previewFile, runsOn, SYSTEMS, terms, workKey } from "../lib/hub";
import { t } from "../lib/i18n";
import { openUrl } from "../lib/links";
import { side } from "../lib/motion";
import { useApp } from "../lib/store";
import { attempt, toast } from "../lib/ui";

export const KIND_ICON: Record<HubKind, IconName> = { video: "video", picture: "file-image", audio: "music", document: "documents", program: "programs" };

/** "CC BY 4.0" is the same everywhere; only the public domain has a name in each language. */
const licenseName = (f: HubFound) => (f.license?.name === "Public domain" ? t("Public domain") : (f.license?.name ?? t("License unknown")));

const hostOf = (url: string) => {
  try {
    return new URL(url).host;
  } catch {
    return "";
  }
};

/** What is in the list already: the addresses of its files, and the pages they came from. */
export function useTaken(): Set<string> {
  const items = useApp((s) => s.items);
  return useMemo(() => new Set(Object.values(items).filter((i) => !i.trashed).flatMap((i) => [i.url, i.referer ?? ""]).filter(Boolean)), [items]);
}

export function WorkGrid({ kind, children }: { kind: HubKind; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useGlidingGrid(ref);
  return (
    <div ref={ref} className="hub__grid" data-kind={kind}>
      {children}
    </div>
  );
}

/** The panel beside the cards. It gives its room back at once and slides out over them. */
export function Side({ label, children }: { label: string; children: ReactNode }) {
  const here = useIsPresent();
  const away = { x: 48 * side(), opacity: 0 };
  return (
    <motion.aside className={`hub__side${here ? "" : " is-leaving"}`} aria-label={label} initial={away} animate={{ x: 0, opacity: 1 }} exit={away} transition={{ duration: 0.28, ease: [0.16, 1, 0.3, 1] }}>
      {children}
    </motion.aside>
  );
}

/** The picture of a work, or its kind's sign when there is none (or it doesn't load). */
export function Thumb({ work, size = 30 }: { work: HubFound; size?: number }) {
  const [broken, setBroken] = useState(false);
  return work.thumb && !broken ? (
    <img src={pictureOf(work)} alt="" loading="lazy" decoding="async" referrerPolicy="no-referrer" draggable={false} onError={() => setBroken(true)} />
  ) : (
    <Icon name={KIND_ICON[work.kind]} size={size} strokeWidth={1.4} />
  );
}

export function WorkCard({ work, place, source, taken, open, onOpen }: { work: HubFound; place: number; source: string; taken: boolean; open: boolean; onOpen: () => void }) {
  return (
    <button type="button" className={`hubcard${open ? " on" : ""}`} style={{ ["--i" as string]: place }} data-work={workKey(work)} aria-pressed={open} title={work.title} onClick={onOpen}>
      <span className="hubcard__pic">
        <Thumb work={work} />
        {work.seconds ? <span className="hubcard__time tnum">{formatClock(work.seconds)}</span> : null}
        {taken && (
          <span className="hubcard__taken" title={t("Downloaded")}>
            <Icon name="check" size={12} strokeWidth={2.6} />
          </span>
        )}
      </span>
      <span className="hubcard__title">
        <bdi>{work.title}</bdi>
      </span>
      <span className="hubcard__by ellipsis">{(work.kind === "program" ? work.note || [work.by, work.version].filter(Boolean).join(" · ") : [work.by, work.year].filter(Boolean).join(" · ")) || source}</span>
      <span className="hubcard__foot">
        {/* Most catalogs only say a program's license when it is opened. */}
        {(work.license || work.kind !== "program") && (
          <span className="hubcard__license" data-ok={work.license?.commercial ?? undefined}>
            {licenseName(work)}
          </span>
        )}
        <span className="ellipsis">{source}</span>
      </span>
    </button>
  );
}

const TERM = {
  commercial: () => [t("Commercial use allowed"), t("Not for commercial use")],
  changes: () => [t("You may change it"), t("You may not change it")],
  credit: () => [t("Name its maker when you use it"), ""],
} as const;

/** One work: what may be done with it, its files, and Download. */
export function WorkPanel({ work: listed, from: origin, taken, onClose }: { work: HubFound; from?: Pick<HubSource, "name" | "addon" | "hosts">; taken: boolean; onClose: () => void }) {
  const source = origin?.name ?? "";
  const [opened, setOpened] = useState<HubOpened | null>(null);
  const files = opened?.files ?? null;
  // Some sources only say who made a program, and under which license, when it is opened.
  const work = useMemo(() => ({ ...listed, by: opened?.by || listed.by, note: opened?.note || listed.note, license: listed.license ?? opened?.license ?? null }), [listed, opened]);
  const program = work.kind === "program";
  const page = opened?.page || work.page;
  const [failed, setFailed] = useState("");
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [round, setRound] = useState(0);

  // The card's picture grows into the one here, and goes back when this closes.
  const pic = useRef<HTMLDivElement>(null);
  const here = useIsPresent();
  useLayoutEffect(() => {
    const card = document.querySelector(`[data-work="${CSS.escape(workKey(listed))}"] .hubcard__pic`);
    if (here) flyPicture(card, pic.current);
    else flyPicture(pic.current, card, true);
  }, [here]);

  useEffect(() => {
    let live = true;
    setFailed("");
    api.hubFiles(listed).then(
      (o) => {
        if (!live) return;
        setOpened(o);
        setPicked(new Set(o.files.filter((f) => f.best).map((f) => f.url)));
      },
      (e) => live && setFailed(origin?.addon ? why(e).text : t("No answer")),
    );
    return () => {
      live = false;
    };
  }, [listed, round]);

  const chosen = (files ?? []).filter((f) => picked.has(f.url));
  const bytes = chosen.every((f) => f.size) ? chosen.reduce((n, f) => n + (f.size ?? 0), 0) : 0;
  const playable = previewFile(files ?? [], work.kind);
  const list = terms(work.license);
  // Of an add-on, only the sites its card didn't name.
  const from = (program ? [...new Set(chosen.map((f) => hostOf(f.url)))] : origin?.addon ? notOwn(chosen, origin.hosts) : []).join(", ");

  const download = async () => {
    setBusy(true);
    const n = await attempt(api.hubDownload(work, chosen), t("Could not add the links"));
    setBusy(false);
    if (n) toast(t("{count} downloads added", { count: n }), { kind: "success", action: { label: t("Show"), run: () => useApp.getState().setView({ kind: "all" }) } });
  };
  const stopped = () => {
    setPlaying(false);
    toast(t("This can’t be played here. Download it first."), { kind: "error" });
  };

  return (
    <>
      <div className="hub__head">
        <span className="ellipsis">{source}</span>
        <button type="button" className="tb-btn" aria-label={t("Close")} onClick={onClose}>
          <Icon name="close" size={14} />
        </button>
      </div>
      <div className="hub__body">
        <div ref={pic} className="hubwork__pic" data-kind={work.kind}>
          {playing && playable && work.kind === "video" ? <video src={playable.url} poster={pictureOf(work) || undefined} controls autoPlay playsInline onError={stopped} /> : <Thumb work={work} />}
          {playable && !playing && (
            <button type="button" className="hubwork__play" aria-label={work.kind === "video" ? t("Watch") : t("Listen")} data-tip={work.kind === "video" ? t("Watch") : t("Listen")} onClick={() => setPlaying(true)}>
              <Icon name="resume" size={20} />
            </button>
          )}
        </div>
        {playing && playable && work.kind === "audio" && <audio src={playable.url} controls autoPlay onError={stopped} />}
        <h2>
          <bdi>{work.title}</bdi>
        </h2>
        <p className="hubwork__by">{[work.by, program ? work.version : work.year].filter(Boolean).join(" · ")}</p>
        {work.note && (
          <p className="hubwork__note">
            <bdi>{work.note}</bdi>
          </p>
        )}

        <div className="hubwork__license">
          <b>
            {work.license?.url ? (
              <button type="button" className="link-btn" onClick={() => void openUrl(work.license!.url)}>
                {licenseName(work)} <Icon name="external" size={12} />
              </button>
            ) : (
              licenseName(work)
            )}
          </b>
          {list.map((x) => (
            <span key={x.text} data-ok={x.ok}>
              <Icon name={x.ok ? "check" : "close"} size={13} strokeWidth={2.2} /> {TERM[x.text]()[x.ok ? 0 : 1]}
            </span>
          ))}
          {!list.length && <small>{t("The source doesn’t say what is allowed. Look at the work’s page.")}</small>}
          <small>{t("The license is what the source says. Prism can’t check it.")}</small>
          <div className="inline">
            {!program && (
              <button
                type="button"
                className="btn btn--ghost btn--sm"
                onClick={() => void attempt(navigator.clipboard.writeText(creditLine(work)).then(() => toast(t("Copied"), { kind: "success" })))}
              >
                <Icon name="copy" size={13} /> {t("Copy credit")}
              </button>
            )}
            {page && (
              <button type="button" className="btn btn--ghost btn--sm" title={page} onClick={() => void openUrl(page)}>
                <Icon name="external" size={13} /> {(program ? hostOf(page) : source) || hostOf(page)}
              </button>
            )}
          </div>
        </div>

        {failed ? (
          <div className="hubwork__fail">
            <span>{failed}</span>
            <button type="button" className="btn btn--sm" onClick={() => setRound((n) => n + 1)}>
              <Icon name="retry" size={13} /> {t("Retry")}
            </button>
          </div>
        ) : !files ? (
          <p className="text-tertiary">{t("Looking…")}</p>
        ) : (
          <>
            {program && !files.some((f) => f.best) && <p className="hubwork__none">{t("Nothing here is made for {system}.", { system: SYSTEMS[work.system as HubSystem] ?? "" })}</p>}
            {!program && !files.length && <p className="hubwork__none">{t("No file was found on its page.")}</p>}
            {(files.length > 1 || (program && files.length > 0)) && (
              <div className="hubwork__files">
                {files.map((f) => (
                  <Checkbox
                    key={f.url}
                    checked={picked.has(f.url)}
                    onChange={(v) =>
                      setPicked((p) => {
                        const n = new Set(p);
                        if (v) n.add(f.url);
                        else n.delete(f.url);
                        return n;
                      })
                    }
                  >
                    <span className="hubwork__file" data-kind={work.kind}>
                      <span className="ellipsis" title={f.name}>
                        {f.name}
                      </span>
                      <small className="tnum">{[f.height ? `${f.height}p` : "", program ? runsOn(f) : "", f.size ? formatBytes(f.size) : ""].filter(Boolean).join(" · ")}</small>
                    </span>
                  </Checkbox>
                ))}
              </div>
            )}
          </>
        )}
      </div>
      <div className="hub__foot">
        {from && (
          <p className="hubwork__from">
            <span className="ellipsis">{t("Downloads from {site}", { site: from })}</span>
            {program && chosen.every((f) => f.checksum) && (
              <span>
                <Icon name="check" size={12} strokeWidth={2.4} /> {t("Checked against its checksum after the download")}
              </span>
            )}
          </p>
        )}
        {page && !program && (failed || files?.length === 0) ? (
          <button type="button" className="btn btn--primary btn--lg" title={page} onClick={() => void attempt(openUrl(page))}>
            <Icon name="external" size={16} /> {t("Open the page")}
          </button>
        ) : (
          <button type="button" className="btn btn--primary btn--lg" disabled={busy || !chosen.length} onClick={() => void download()}>
            <Icon name={taken ? "download-again" : "download"} size={16} /> {taken ? t("Download again") : t("Download")}
            {(chosen.length > 1 || bytes > 0) && <small className="tnum">{[chosen.length > 1 ? t("{count} files", { count: chosen.length }) : "", bytes ? formatBytes(bytes) : ""].filter(Boolean).join(" · ")}</small>}
          </button>
        )}
      </div>
    </>
  );
}
