import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { WindowFrame } from "../components/WindowFrame";
import { Icon } from "../design/icons";
import { api, inTauri, onAppEvent, onCoreEvent } from "../lib/api";
import { t } from "../lib/i18n";
import { baseName, type MediaJob, type MediaTarget, problemText } from "../lib/media";
import { hexEncode } from "../lib/route";
import { type Petal, petalAt, petalMiddle, petalPath, petalsFor } from "../lib/wheel";

type Phase = { step: "pick" } | { step: "work"; ids: string[]; progress: number | null } | { step: "done"; output: string | null } | { step: "failed"; text: string };

const DEMO = ["/demo/holiday.mkv"];

/** Files dragged with Shift held (macOS) or over the drop zone: drop them on what to do. */
export default function WheelWindow() {
  const [paths, setPaths] = useState<string[]>(inTauri ? [] : DEMO);
  const [over, setOver] = useState<number | null>(null);
  const [phase, setPhase] = useState<Phase>({ step: "pick" });
  const petals = useMemo(() => petalsFor(paths), [paths]);
  const timer = useRef(0);
  const working = useRef(false);

  const hideIn = useCallback((ms: number) => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      working.current = false;
      if (inTauri) void api.hideWheel();
      setPhase({ step: "pick" });
      setOver(null);
      setPaths(inTauri ? [] : DEMO);
    }, ms);
  }, []);
  const stay = () => window.clearTimeout(timer.current);

  const run = useCallback(
    async (petal: Petal, files: string[]) => {
      stay();
      working.current = true;
      const a = petal.action;
      try {
        if (a.type === "convert" || a.type === "zip") {
          const jobs = await api.mediaStart(a.type === "zip" ? { op: "zip", paths: files } : { op: "convert", paths: files, target: a.target });
          setPhase({ step: "work", ids: jobs.map((j) => j.id), progress: null });
          return;
        }
        if (a.type === "shrink") await api.openTools({ tab: "shrink", paths: files });
        else if (a.type === "send") await api.openSend(files);
        else if (a.type === "torrent") for (const f of files) await api.openWindow("torrent", hexEncode(f));
        else {
          await api.openWindow("find");
          await api.makeSearchable(files);
        }
        hideIn(0);
      } catch (e) {
        setPhase({ step: "failed", text: e instanceof Error ? e.message : String(e) });
        hideIn(5000);
      }
    },
    [hideIn],
  );

  // The jobs it started.
  const jobs = useRef(new Map<string, MediaJob>());
  const ids = phase.step === "work" ? phase.ids : null;
  useEffect(() => {
    if (!ids) return;
    jobs.current.clear();
    const look = () => {
      const all = ids.map((id) => jobs.current.get(id));
      const bad = all.find((j) => j?.state === "failed");
      const over = all.every((j) => j && ["done", "failed", "cancelled"].includes(j.state));
      if (over) {
        if (bad) {
          const op = bad.op;
          setPhase({ step: "failed", text: problemText(bad.problem ?? "failed", op.type === "convert" ? { target: op.target as MediaTarget } : {}) });
        } else setPhase({ step: "done", output: all.find((j) => j?.output)?.output ?? null });
        hideIn(bad ? 6000 : 3500);
        return;
      }
      const sum = all.reduce((n, j) => n + (j?.state === "done" ? 1 : (j?.progress ?? 0)), 0);
      setPhase({ step: "work", ids, progress: sum / ids.length });
    };
    const take = (j: MediaJob) => {
      if (!ids.includes(j.id)) return;
      jobs.current.set(j.id, j);
      look();
    };
    let off: (() => void) | undefined;
    let gone = false;
    void onCoreEvent((e) => e.type === "mediaJob" && take(e.payload)).then((u) => (gone ? u() : (off = u)));
    // A short job can be over before anybody listens.
    void api.mediaJobs().then((l) => !gone && l.forEach(take));
    return () => {
      gone = true;
      off?.();
    };
  }, [ids?.join(), hideIn]); // eslint-disable-line react-hooks/exhaustive-deps

  // The drag itself. Tauri says where it is in the window's own pixels.
  const now = useRef({ petals, paths });
  now.current = { petals, paths };
  useEffect(() => {
    if (!inTauri) return;
    const offs: (() => void)[] = [];
    let gone = false;
    const keep = (u: () => void) => (gone ? u() : void offs.push(u));
    void onAppEvent<string>("wheel", (what) => {
      if (working.current) return;
      if (what === "open") {
        setPaths([]);
        setOver(null);
        setPhase({ step: "pick" });
        // Nothing came in: the drag ended before the wheel was there.
        hideIn(3000);
      } else hideIn(0);
    }).then(keep);
    hideIn(4000);
    void Promise.all([import("@tauri-apps/api/webview"), import("@tauri-apps/api/window")]).then(async ([{ getCurrentWebview }, { getCurrentWindow }]) => {
      const at = async (p: { x: number; y: number }, count: number) => {
        const size = await getCurrentWindow().innerSize();
        return petalAt((p.x / size.width) * 200 - 100, (p.y / size.height) * 200 - 100, count);
      };
      const off = await getCurrentWebview().onDragDropEvent(async ({ payload: p }) => {
        if (working.current) return;
        if (p.type === "leave") {
          setOver(null);
          hideIn(900);
          return;
        }
        stay();
        if (p.type === "enter") {
          setPaths(p.paths);
          setOver(await at(p.position, petalsFor(p.paths).length));
        } else if (p.type === "over") {
          setOver(await at(p.position, now.current.petals.length));
        } else {
          const list = petalsFor(p.paths);
          const i = await at(p.position, list.length);
          setPaths(p.paths);
          setOver(i);
          if (i === null) hideIn(0);
          else void run(list[i], p.paths);
        }
      });
      keep(off);
    });
    return () => {
      gone = true;
      for (const u of offs) u();
    };
  }, [hideIn, run]);

  const middle =
    phase.step === "work" ? (
      <>
        <b>{phase.progress ? `${Math.round(phase.progress * 100)}%` : <Icon name="retry" size={22} className="anim-spin" />}</b>
      </>
    ) : phase.step === "done" ? (
      <button type="button" className="wheel__done" aria-label={t("Show in folder")} onClick={() => phase.output && void api.revealPath(phase.output).then(() => hideIn(0))}>
        <Icon name="check" size={26} strokeWidth={2.4} />
        <small className="ellipsis">{phase.output ? baseName(phase.output) : ""}</small>
      </button>
    ) : phase.step === "failed" ? (
      <small className="wheel__bad">{phase.text}</small>
    ) : (
      <small>{over !== null ? petals[over]?.label : paths.length > 1 ? t("{count} files", { count: paths.length }) : paths.length ? baseName(paths[0]) : ""}</small>
    );
  const picked = phase.step === "pick" ? over : null;
  const ring = phase.step === "work" ? (phase.progress ?? 0) : phase.step === "done" ? 1 : 0;

  const wheel = (
    <div
      className={`wheel is-${phase.step}`}
      onMouseEnter={stay}
      onMouseLeave={() => phase.step !== "work" && inTauri && hideIn(900)}
      onMouseMove={(e) => {
        if (inTauri || phase.step !== "pick") return;
        const r = e.currentTarget.getBoundingClientRect();
        setOver(petalAt(((e.clientX - r.left) / r.width) * 200 - 100, ((e.clientY - r.top) / r.height) * 200 - 100, petals.length));
      }}
      onClick={() => !inTauri && phase.step === "pick" && over !== null && void run(petals[over], paths)}
    >
      <svg viewBox="-100 -100 200 200" aria-hidden="true">
        <circle className="wheel__back" r={99} />
        {petals.map((p, i) => (
          <path key={p.id} className={`petal${picked === i ? " is-on" : ""}`} d={petalPath(i, petals.length)} fillRule="evenodd" />
        ))}
        <circle className="wheel__mid" r={36} />
        <circle className="wheel__ring" r={36} pathLength={1} strokeDasharray={`${ring} 2`} transform="rotate(-90)" />
      </svg>
      {petals.map((p, i) => {
        const [x, y] = petalMiddle(i, petals.length);
        return (
          <span key={p.id} className={`petal__name${picked === i ? " is-on" : ""}`} style={{ left: `${50 + x / 2}%`, top: `${50 + y / 2}%` }}>
            <Icon name={p.icon} size={20} />
            {p.label}
          </span>
        );
      })}
      <div className="wheel__center" role="status">
        {middle}
      </div>
    </div>
  );
  return inTauri ? (
    wheel
  ) : (
    <WindowFrame kind="wheel" bare className="wheel-frame">
      {wheel}
    </WindowFrame>
  );
}
