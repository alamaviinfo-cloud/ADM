import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ProgressBar } from "../components/Visuals";
import { Switch, TextField } from "../components/Controls";
import { WindowFrame } from "../components/WindowFrame";
import { Icon } from "../design/icons";
import { patchSettings } from "../lib/actions";
import { api, inTauri, onCoreEvent, type SearchableFile, type SpeechStatus, type SpokenHit, type SpokenLine } from "../lib/api";
import { formatBytes, formatClock } from "../lib/format";
import { t } from "../lib/i18n";
import { baseName, kindByName } from "../lib/media";
import { showInFolderLabel } from "../lib/platform";
import { markWords, takeWaiting } from "../lib/spoken";
import { useApp } from "../lib/store";
import type { SpeechJob } from "../lib/types";
import { attempt, toast } from "../lib/ui";

const MEDIA = ["mp4", "mkv", "webm", "mov", "avi", "m4v", "ts", "flv", "mp3", "m4a", "aac", "wav", "flac", "ogg", "opus", "wma"];

async function chooseMedia(): Promise<string[]> {
  if (!inTauri) return [];
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: true, directory: false, filters: [{ name: t("Video"), extensions: MEDIA }] });
  return Array.isArray(r) ? r : typeof r === "string" ? [r] : [];
}

function Marked({ text, query }: { text: string; query: string }) {
  return <>{markWords(text, query).map((p, i) => (p.hit ? <mark key={i}>{p.text}</mark> : p.text))}</>;
}

/** Every word said in the downloaded videos, found and played from that second. */
export default function FindWindow() {
  const auto = useApp((s) => s.settings?.video.autoTranscribe ?? false);
  const [status, setStatus] = useState<SpeechStatus | null>(null);
  const [files, setFiles] = useState<SearchableFile[] | null>(null);
  const [unread, setUnread] = useState<string[]>([]);
  const [jobs, setJobs] = useState<SpeechJob[]>([]);
  const [fetching, setFetching] = useState<number | null>(null);
  // Files waiting for a yes to the first download.
  const [asking, setAsking] = useState<string[]>([]);
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SpokenHit[]>([]);
  const [open, setOpen] = useState<{ id: string; at: number; play: boolean } | null>(null);

  const reload = useCallback(async () => {
    const [s, f, u] = await Promise.all([api.speechStatus(), api.searchableFiles(), api.unsearchedFiles()]);
    setStatus(s);
    setFiles(f);
    setUnread(u);
    return s;
  }, []);

  const start = async (paths: string[]) => {
    setAsking([]);
    const n = await attempt(api.makeSearchable(paths));
    if (n === 0) toast(t("Only videos and recordings can be searched."), { kind: "error" });
  };
  const add = useCallback(async (paths: string[]) => {
    if (!paths.length) return;
    const s = await api.speechStatus();
    if (s.ready) void start(paths);
    else setAsking((a) => [...new Set([...a, ...paths])]);
  }, []);

  useEffect(() => {
    void attempt(reload());
    void api.speechJobs().then(setJobs);
    void add(takeWaiting());
    const focus = () => void add(takeWaiting());
    window.addEventListener("focus", focus);
    let off: (() => void) | undefined;
    let gone = false;
    void onCoreEvent((e) => {
      if (e.type === "toolsProgress") {
        const { downloaded, total } = e.payload;
        setFetching(total && downloaded < total ? downloaded / total : null);
      } else if (e.type === "speechJob") {
        const j = e.payload;
        setJobs((all) => [...all.filter((x) => x.path !== j.path), ...(j.state === "done" || j.state === "cancelled" ? [] : [j])]);
        if (j.state === "done") void reload();
      }
    }).then((u) => (gone ? u() : (off = u)));
    return () => {
      gone = true;
      off?.();
      window.removeEventListener("focus", focus);
    };
  }, [reload, add]);

  // Every key press asks; an answer that comes late for an older text is dropped.
  useEffect(() => {
    let live = true;
    const q = query.trim();
    if (!q) return setHits([]);
    const timer = setTimeout(() => void api.searchSpoken(q).then((h) => live && setHits(h)), 120);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [query, files]);

  const groups = useMemo(() => {
    const m = new Map<string, SpokenHit[]>();
    for (const h of hits) m.set(h.id, [...(m.get(h.id) ?? []), h]);
    return [...m];
  }, [hits]);
  const byId = useMemo(() => new Map((files ?? []).map((f) => [f.id, f])), [files]);
  const current = open ? byId.get(open.id) : undefined;
  const searching = query.trim() !== "";
  const order = (j: SpeechJob) => (j.state === "running" || j.state === "preparing" ? 0 : j.state === "queued" ? 1 : 2);
  const shownJobs = [...jobs].sort((a, b) => order(a) - order(b));

  return (
    <WindowFrame kind="find" title={t("Search inside videos")} icon={<Icon name="search" size={17} className="text-accent" />} className="findwin" minimizable>
      <div className="find">
        <div className="find__side">
          <TextField value={query} onChange={setQuery} label={t("Search inside videos")} placeholder={t("A word somebody said…")} icon="search" autoFocus />
          <div className="find__list">
            {asking.length > 0 && (
              <div className="find__ask">
                <p>{t("To understand speech, Prism downloads a listener once ({size}). After that it works without the internet, and nothing you have leaves this computer.", { size: formatBytes(status?.downloadBytes) })}</p>
                <div className="inline">
                  <button type="button" className="btn btn--primary btn--sm" onClick={() => void start(asking)}>
                    <Icon name="download" size={14} /> {t("Download and start")}
                  </button>
                  <button type="button" className="btn btn--ghost btn--sm" onClick={() => setAsking([])}>
                    {t("Cancel")}
                  </button>
                </div>
              </div>
            )}
            {!searching &&
              shownJobs.map((j) => (
                <div key={j.path} className="fjob" title={j.path}>
                  <div className="fjob__txt">
                    <b className="ellipsis">{j.title}</b>
                    <small className={j.state === "failed" ? "text-danger" : "text-tertiary"} title={j.error ?? undefined}>
                      {j.state === "running"
                        ? t("Listening… {progress}", { progress: `${Math.round(j.progress * 100)}%` })
                        : j.state === "preparing"
                          ? fetching !== null
                            ? t("Getting the listener… {progress}", { progress: `${Math.round(fetching * 100)}%` })
                            : t("Reading…")
                          : j.state === "failed"
                            ? t("Failed")
                            : t("Queued")}
                    </small>
                    {(j.state === "running" || (j.state === "preparing" && fetching !== null)) && <ProgressBar value={j.state === "running" ? j.progress : fetching} state="active" size="thin" label={j.title} />}
                  </div>
                  {j.state === "failed" && (
                    <button type="button" className="btn btn--icon btn--ghost btn--sm" aria-label={t("Retry")} data-tip={t("Retry")} onClick={() => void start([j.path])}>
                      <Icon name="retry" size={13} />
                    </button>
                  )}
                  <button
                    type="button"
                    className="btn btn--icon btn--ghost btn--sm"
                    aria-label={j.state === "failed" ? t("Remove") : t("Stop")}
                    data-tip={j.state === "failed" ? t("Remove") : t("Stop")}
                    onClick={() => {
                      void api.speechCancel(j.path);
                      if (j.state === "failed") setJobs((all) => all.filter((x) => x.path !== j.path));
                    }}
                  >
                    <Icon name="close" size={13} />
                  </button>
                </div>
              ))}
            {searching
              ? groups.map(([id, list]) => (
                  <div key={id} className="fgroup">
                    <div className="fgroup__head ellipsis">{byId.get(id)?.title}</div>
                    {list.map((h) => (
                      <button key={h.n} type="button" className={`fhit${open?.id === id && open.at === h.start ? " on" : ""}`} onClick={() => setOpen({ id, at: h.start, play: true })}>
                        <span className="tnum">{formatClock(h.start)}</span>
                        <span>
                          <Marked text={h.text} query={query} />
                        </span>
                      </button>
                    ))}
                  </div>
                ))
              : files?.map((f) => (
                  <button key={f.id} type="button" className={`ffile${open?.id === f.id ? " on" : ""}`} title={f.path} onClick={() => setOpen({ id: f.id, at: 0, play: false })}>
                    <Icon name={kindByName(f.path) === "audio" ? "music" : "video"} size={16} />
                    <span className="ffile__txt">
                      <span className="ellipsis">{f.title}</span>
                      <small className="text-tertiary">{f.missing ? t("The file isn’t there any more.") : `${formatClock(f.duration)} · ${f.language.toUpperCase()}`}</small>
                    </span>
                  </button>
                ))}
            {searching && !groups.length && <p className="find__none">{t("Nobody says this in your searchable files.")}</p>}
          </div>
          <div className="find__foot">
            {unread.length > 0 && !jobs.length && (
              <button type="button" className="btn btn--sm" onClick={() => void add(unread)}>
                <Icon name="music" size={14} /> {`${t("Listen to all downloads")} (${unread.length})`}
              </button>
            )}
            <button type="button" className="btn btn--ghost btn--sm" onClick={async () => void add(await chooseMedia())}>
              <Icon name="plus" size={14} /> {t("Add files…")}
            </button>
            <label className="find__auto">
              <Switch checked={auto} onChange={(v) => void patchSettings({ video: { autoTranscribe: v } })} label={t("Listen to new downloads by itself")} />
              <span>{t("Listen to new downloads by itself")}</span>
            </label>
          </div>
        </div>
        {current && open ? (
          <Reader
            key={current.id}
            file={current}
            at={open.at}
            play={open.play}
            jump={open}
            query={query}
            onForget={async () => {
              await attempt(api.forgetTranscript(current.id));
              setOpen(null);
              void reload();
            }}
          />
        ) : (
          <div className="find__blank">
            <span className="empty__icon">
              <Icon name="search" size={24} />
            </span>
            <b>{t("Find the second somebody said it")}</b>
            <p>{t("Prism writes down what is said in your videos. Type a word, click the sentence, and the video plays from there.")}</p>
          </div>
        )}
      </div>
    </WindowFrame>
  );
}

/** The player and the whole text of one file. */
function Reader({ file, at, play, jump, query, onForget }: { file: SearchableFile; at: number; play: boolean; jump: unknown; query: string; onForget: () => void }) {
  const [lines, setLines] = useState<SpokenLine[]>([]);
  const [src, setSrc] = useState("");
  const [broken, setBroken] = useState(false);
  const [now, setNow] = useState(at);
  // The lines picked for "Save this part": first and last.
  const [sel, setSel] = useState<[number, number] | null>(null);
  const [saving, setSaving] = useState(false);
  const player = useRef<HTMLVideoElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const goal = useRef<{ at: number; play: boolean } | null>(null);

  useEffect(() => {
    void attempt(api.spokenLines(file.id)).then((l) => setLines(l ?? []));
    if (file.missing) return setBroken(true);
    void attempt(api.spokenMedia(file.id)).then(async (path) => {
      if (!path) return setBroken(true);
      if (!inTauri) return setSrc(path);
      const { convertFileSrc } = await import("@tauri-apps/api/core");
      setSrc(convertFileSrc(path));
    });
  }, [file.id, file.missing]);

  const go = (secs: number, start: boolean) => {
    setNow(secs);
    const v = player.current;
    // Before the file is read, the player takes no position: it goes there once it can.
    if (!v || v.readyState < 1) return void (goal.current = { at: secs, play: start });
    v.currentTime = secs;
    if (start) void v.play().catch(() => {});
  };

  useEffect(() => {
    go(at, play);
    const i = lines.findIndex((l) => l.start === at);
    if (i >= 0 && play) setSel([i, i]);
    // `jump` is new for every click, also on the same sentence.
  }, [jump, lines]);

  const current = lines.findIndex((l, i) => now >= l.start - 0.05 && now < (lines[i + 1]?.start ?? Infinity));
  useEffect(() => {
    list.current?.querySelector(".sline.now")?.scrollIntoView({ block: "nearest" });
  }, [current]);

  const part = sel && lines[sel[0]] && lines[sel[1]] ? { start: lines[sel[0]].start, end: lines[sel[1]].end } : null;
  const saved = (path: string | undefined) =>
    path && toast(t("Saved"), { kind: "success", body: baseName(path), action: { label: showInFolderLabel(), run: () => void attempt(api.revealPath(path), t("Could not open the folder")) }, ms: 7000 });

  return (
    <div className="reader">
      <div className="reader__head">
        <b className="ellipsis" title={file.path}>
          {file.title}
        </b>
        <button type="button" className="btn btn--ghost btn--sm" disabled={file.missing} onClick={async () => saved(await attempt(api.saveSubtitles(file.id)))}>
          <Icon name="subtitle" size={14} /> {t("Save subtitles")}
        </button>
        <button type="button" className="btn btn--icon btn--ghost btn--sm" aria-label={t("Remove")} data-tip={t("Remove")} onClick={onForget}>
          <Icon name="delete" size={14} />
        </button>
      </div>
      {broken ? (
        <div className="reader__broken">
          <span>{file.missing ? t("The file isn’t there any more.") : t("This kind of file can’t play here.")}</span>
          {!file.missing && (
            <button type="button" className="btn btn--sm" onClick={() => void attempt(api.openPath(file.path))}>
              {t("Open")}
            </button>
          )}
        </div>
      ) : (
        <video
          ref={player}
          className={kindByName(file.path) === "audio" ? "is-audio" : undefined}
          src={src || undefined}
          controls
          playsInline
          onLoadedMetadata={() => {
            const g = goal.current;
            goal.current = null;
            if (g) go(g.at, g.play);
          }}
          onTimeUpdate={(e) => setNow(e.currentTarget.currentTime)}
          onError={() => src && setBroken(true)}
        />
      )}
      <div ref={list} className="reader__lines" role="listbox" aria-label={file.title} aria-multiselectable>
        {lines.map((l, i) => (
          <button
            key={i}
            type="button"
            role="option"
            aria-selected={!!sel && i >= sel[0] && i <= sel[1]}
            className={`sline${i === current ? " now" : ""}${sel && i >= sel[0] && i <= sel[1] ? " sel" : ""}`}
            onClick={(e) => {
              if (e.shiftKey && sel) return setSel([Math.min(sel[0], i), Math.max(sel[1], i)]);
              setSel([i, i]);
              go(l.start, true);
            }}
          >
            <span className="tnum">{formatClock(l.start)}</span>
            <span>
              <Marked text={l.text} query={query} />
            </span>
          </button>
        ))}
      </div>
      <div className="reader__foot">
        <span className="t-small text-tertiary">{t("Hold Shift and click another line to take everything between.")}</span>
        <button
          type="button"
          className="btn btn--primary btn--sm"
          disabled={!part || saving || file.missing}
          onClick={async () => {
            if (!part) return;
            setSaving(true);
            const out = await attempt(api.saveSpokenClip(file.id, part.start, part.end));
            setSaving(false);
            saved(out);
          }}
        >
          <Icon name={saving ? "retry" : "export"} size={14} className={saving ? "anim-spin" : undefined} />
          {t("Save this part")}
          {part && <span className="tnum" dir="ltr">{`${formatClock(part.start)}–${formatClock(part.end)}`}</span>}
        </button>
      </div>
    </div>
  );
}
