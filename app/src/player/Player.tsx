import { useCallback, useEffect, useRef, useState, type PointerEvent as Pointer, type ReactNode } from "react";
import { Icon, type IconName } from "../design/icons";
import {
  clock, filled, keyDoes, message, RATES, reach, shown, slowNotice, stuckSince,
  type Adm, type Does, type Message, type Slow, type Stands, type Track, type Vlc,
} from "./model";
import type { Texts } from "./texts";

/** What ADM opens the window with. */
export interface Opened {
  title: string;
  seekable: boolean;
  lang: string;
  rtl: boolean;
  /** Animations; off with "Reduce motion". */
  motion: boolean;
  texts: Texts;
}

export type News = { open: Opened } | { adm: Adm } | { vlc: Vlc };

const NO_ADM: Adm = { ranges: [], size: null, speed: 0, status: "downloading", error: null, waiting: false };
const NO_VLC: Vlc = {
  time: 0, length: 0, state: "nothing", shows: false, volume: 100, muted: false, rate: 1, full: false,
  audio: [], audioId: -1, subs: [], subId: -1,
};
const SPEAKS = { gone: "warning", cantOpen: "warning", failed: "warning" } as Partial<Record<Message, IconName>>;

export function Player({ tell, listen }: { tell: (d: Does) => void; listen: (on: (n: News) => void) => void }) {
  const [film, setFilm] = useState<Opened | null>(null);
  const [adm, setAdm] = useState(NO_ADM);
  const [vlc, setVlc] = useState(NO_VLC);
  const [now, setNow] = useState(() => performance.now());
  const [moved, setMoved] = useState(() => performance.now());
  const [menu, setMenu] = useState<"audio" | "subs" | "speed" | null>(null);
  const [drag, setDrag] = useState<number | null>(null);
  const [slow, setSlow] = useState<Slow>({ from: null, said: false, minutes: 0 });
  const stands = useRef<Stands>({ time: 0, since: 0 });
  const live = useRef({ adm, vlc, seekable: true });
  live.current = { adm, vlc, seekable: film?.seekable ?? true };
  /** Until when it is said that this site doesn't allow the jump. */
  const [refused, setRefused] = useState(0);
  /** Every jump goes through here. */
  const seek = useCallback(
    (ms: number) => {
      const { adm, vlc, seekable } = live.current;
      const most = reach(adm, vlc, seekable);
      if (ms > most) setRefused(performance.now() + 4_000);
      const to = Math.round(Math.min(ms, most));
      if (ms > most && to <= vlc.time) return;
      setVlc((v) => ({ ...v, time: to }));
      tell({ do: "seek", ms: to });
    },
    [tell],
  );

  useEffect(() => {
    listen((n) => {
      const at = performance.now();
      setNow(at);
      if ("open" in n) {
        setFilm(n.open);
        setAdm(NO_ADM);
        setVlc((v) => ({ ...NO_VLC, volume: v.volume, muted: v.muted, full: v.full }));
        setSlow({ from: null, said: false, minutes: 0 });
        setRefused(0);
        setMoved(at);
        setMenu(null);
        document.documentElement.lang = n.open.lang;
        document.documentElement.dir = n.open.rtl ? "rtl" : "ltr";
        document.documentElement.classList.toggle("still", !n.open.motion);
      } else if ("adm" in n) setAdm(n.adm);
      else {
        stands.current = stuckSince(stands.current, at, n.vlc);
        setVlc(n.vlc);
        setSlow((s) => slowNotice(s, at, live.current.adm, n.vlc));
      }
    });
    tell({ do: "ready" });
  }, [listen, tell]);

  // Something moved: the controls come back, and go when it is quiet.
  const wake = useCallback(() => {
    const at = performance.now();
    setMoved(at);
    setNow(at);
  }, []);
  useEffect(() => {
    const id = setTimeout(() => setNow(performance.now()), 3_050);
    return () => clearTimeout(id);
  }, [moved]);

  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      if (e.key === "Escape" && menu) return setMenu(null);
      // A button or a menu that has the focus takes the space bar and the arrows itself.
      const own = (e.target as Element).closest?.("button, [role=menu]");
      if (own && (e.key === " " || (menu && e.key.startsWith("Arrow")))) return;
      const d = keyDoes(e, live.current.vlc);
      if (!d) return;
      e.preventDefault();
      if (d.do === "seek") seek(d.ms);
      else if (d.do !== "pause" || !e.repeat) tell(d);
      wake();
    };
    addEventListener("keydown", on);
    return () => removeEventListener("keydown", on);
  }, [tell, menu, wake, seek]);

  const says = film ? message(adm, vlc, now - stands.current.since, film.seekable) : null;
  const rests = vlc.state === "paused" || vlc.state === "ended";
  const controls = shown({ now, moved, paused: rests, held: drag !== null || menu !== null, says: says !== null });
  useEffect(() => tell({ do: "controls", on: controls }), [controls, tell]);

  const click = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  if (!film) return null;
  const x = film.texts;
  const time = drag ?? vlc.time;
  const pause = () => tell({ do: "pause", on: !rests });
  const minutes = new Intl.NumberFormat(film.lang, { style: "unit", unit: "minute", unitDisplay: "long" });
  const percent = new Intl.NumberFormat(film.lang, { style: "percent" });
  const whole = filled(adm.ranges, adm.size);
  const have = whole.reduce((sum, r) => sum + r.to - r.from, 0);

  return (
    <div className="film" data-controls={controls} onPointerMove={wake} onPointerDown={wake}>
      <div
        className="picture"
        onClick={() => {
          if (menu) return setMenu(null);
          clearTimeout(click.current);
          click.current = setTimeout(pause, 220);
        }}
        onDoubleClick={() => {
          clearTimeout(click.current);
          tell({ do: "full", on: !vlc.full });
        }}
      />
      <header className="title" onPointerDown={(e) => e.button === 0 && tell({ do: "drag" })}>
        <bdi>{film.title}</bdi>
      </header>

      {says && (
        <div className="says" role="status" key={says}>
          {SPEAKS[says] ? <Icon name={SPEAKS[says]} size={22} /> : says !== "paused" && <span className="turns" aria-hidden />}
          <p>{x[says]}</p>
          {says === "preparing" && adm.status !== "done" && adm.size !== null && <small>{percent.format(have)}</small>}
          {says === "failed" && adm.error && <small>{adm.error}</small>}
          {says === "paused" && <button onClick={() => tell({ do: "resume" })}>{x.resume}</button>}
          {says === "failed" && <button onClick={() => tell({ do: "retry" })}>{x.retry}</button>}
          {says === "cantOpen" && adm.status === "done" && <button onClick={() => tell({ do: "show" })}>{x.show}</button>}
        </div>
      )}
      {!says && refused > now && (
        <div className="hint" role="status">{x.noSeek}</div>
      )}
      {!says && refused <= now && slow.minutes > 0 && (
        <div className="hint" role="status">{x.slow.replace("{time}", minutes.format(slow.minutes))}</div>
      )}

      <footer className="bar">
        <Line
          label={x.place}
          time={time}
          length={vlc.length}
          whole={whole}
          onDrag={setDrag}
          onSeek={(ms) => {
            setDrag(null);
            seek(ms);
          }}
        />
        {/* As on every player: the buttons go with the line, from left to right. */}
        <div className="row" dir="ltr">
          <Button icon={vlc.state === "ended" ? "retry" : rests ? "play" : "pause"} label={vlc.state === "ended" ? x.again : rests ? x.play : x.pause} onClick={pause} />
          <span className="time" dir="ltr">
            {clock(time, vlc.length)} <i>/ {clock(vlc.length)}</i>
          </span>
          <span className="space" />
          <Button icon={vlc.muted || vlc.volume === 0 ? "sound-off" : "sound"} label={vlc.muted ? x.unmute : x.mute} onClick={() => tell({ do: "mute", on: !vlc.muted })} />
          <input
            className="volume"
            type="range"
            min={0}
            max={100}
            dir="ltr"
            aria-label={x.volume}
            value={vlc.muted ? 0 : vlc.volume}
            style={{ "--at": `${vlc.muted ? 0 : vlc.volume}%` } as React.CSSProperties}
            onChange={(e) => tell({ do: "volume", to: Number(e.target.value) })}
          />
          {vlc.audio.filter(([id]) => id >= 0).length > 1 && (
            <Pick icon="music-note" label={x.audio} rtl={film.rtl} open={menu === "audio"} onOpen={(on) => setMenu(on ? "audio" : null)}>
              <Tracks all={vlc.audio.filter(([id]) => id >= 0)} now={vlc.audioId} onPick={(id) => tell({ do: "audio", id })} />
            </Pick>
          )}
          <Pick icon="subtitle" label={x.subs} rtl={film.rtl} open={menu === "subs"} on={vlc.subId >= 0} onOpen={(on) => setMenu(on ? "subs" : null)}>
            <Tracks all={[[-1, x.off], ...vlc.subs.filter(([id]) => id >= 0)]} now={Math.max(-1, vlc.subId)} onPick={(id) => tell({ do: "sub", id })} />
            <hr />
            <button role="menuitem" onClick={() => tell({ do: "subfile" })}>{x.pick}</button>
          </Pick>
          <Pick text={`${vlc.rate}×`} label={x.speed} open={menu === "speed"} on={vlc.rate !== 1} onOpen={(on) => setMenu(on ? "speed" : null)}>
            {RATES.map((r) => (
              <button key={r} role="menuitemradio" aria-checked={Math.abs(vlc.rate - r) < 0.01} dir="ltr" onClick={() => tell({ do: "rate", to: r })}>
                {r}×
              </button>
            ))}
          </Pick>
          <button className="button" aria-label={vlc.full ? x.exitFull : x.full} title={vlc.full ? x.exitFull : x.full} onClick={() => tell({ do: "full", on: !vlc.full })}>
            <svg className="icon" width={20} height={20} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.75} strokeLinecap="round" strokeLinejoin="round" aria-hidden>
              <path d={vlc.full ? "M19 11h-6V5M5 13h6v6M13 11l7-7M11 13l-7 7" : "M14 4h6v6M10 20H4v-6M20 4l-7 7M4 20l7-7"} />
            </svg>
          </button>
        </div>
      </footer>
    </div>
  );
}

function Button({ icon, label, onClick }: { icon: IconName; label: string; onClick: () => void }) {
  return (
    <button className="button" aria-label={label} title={label} onClick={onClick}>
      <Icon name={icon} size={20} />
    </button>
  );
}

function Pick(p: { icon?: IconName; text?: string; label: string; rtl?: boolean; open: boolean; on?: boolean; onOpen: (on: boolean) => void; children: ReactNode }) {
  const menu = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (p.open) menu.current?.querySelector<HTMLElement>("[aria-checked=true], button")?.focus();
  }, [p.open]);
  const step = (e: React.KeyboardEvent) => {
    const by = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (!by) return;
    e.preventDefault();
    const all = [...(menu.current?.querySelectorAll("button") ?? [])];
    all[(all.indexOf(document.activeElement as HTMLButtonElement) + by + all.length) % all.length]?.focus();
  };
  return (
    <span className="pick">
      <button className="button" data-on={p.on} aria-haspopup="menu" aria-expanded={p.open} aria-label={p.label} title={p.label} onClick={() => p.onOpen(!p.open)}>
        {p.icon ? <Icon name={p.icon} size={20} /> : <b dir="ltr">{p.text}</b>}
      </button>
      {p.open && (
        <div className="menu" role="menu" dir={p.rtl ? "rtl" : "ltr"} aria-label={p.label} ref={menu} onKeyDown={step} onClick={() => p.onOpen(false)}>
          {p.children}
        </div>
      )}
    </span>
  );
}

function Tracks({ all, now, onPick }: { all: Track[]; now: number; onPick: (id: number) => void }) {
  return all.map(([id, name]) => (
    <button key={id} role="menuitemradio" aria-checked={id === now} onClick={() => onPick(id)}>
      <bdi>{name}</bdi>
    </button>
  ));
}

/** The film's line. Time runs from left to right in every language. */
function Line(p: {
  label: string;
  time: number;
  length: number;
  whole: { from: number; to: number }[];
  onDrag: (ms: number | null) => void;
  onSeek: (ms: number) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [over, setOver] = useState<number | null>(null);
  const place = (e: Pointer) => {
    const b = ref.current!.getBoundingClientRect();
    return Math.max(0, Math.min(1, (e.clientX - b.left) / b.width));
  };
  const at = p.length ? Math.min(1, p.time / p.length) : 0;
  const wide = (n: number) => `${n * 100}%`;
  const held = (e: Pointer) => ref.current?.hasPointerCapture(e.pointerId);
  return (
    <div
      ref={ref}
      className="line"
      dir="ltr"
      role="slider"
      tabIndex={0}
      aria-label={p.label}
      aria-valuemin={0}
      aria-valuemax={Math.round(p.length / 1000)}
      aria-valuenow={Math.round(p.time / 1000)}
      aria-valuetext={clock(p.time, p.length)}
      onPointerDown={(e) => {
        if (!p.length || e.button !== 0) return;
        ref.current!.setPointerCapture(e.pointerId);
        p.onDrag(place(e) * p.length);
      }}
      onPointerMove={(e) => {
        setOver(place(e));
        if (held(e)) p.onDrag(place(e) * p.length);
      }}
      onPointerLeave={() => setOver(null)}
      onPointerUp={(e) => held(e) && p.onSeek(Math.round(place(e) * p.length))}
      onPointerCancel={() => p.onDrag(null)}
    >
      <div className="track">
        {p.whole.map((r) => (
          <i key={r.from} className="there" style={{ left: wide(r.from), width: wide(r.to - r.from) }} />
        ))}
        <i className="seen" style={{ width: wide(at) }} />
      </div>
      <i className="knob" style={{ left: wide(at) }} />
      {over !== null && p.length > 0 && (
        <span className="over" style={{ left: `clamp(24px, ${wide(over)}, 100% - 24px)` }}>{clock(over * p.length, p.length)}</span>
      )}
    </div>
  );
}
