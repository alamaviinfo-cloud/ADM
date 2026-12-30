import { type CSSProperties, useEffect, useRef } from "react";
import { Icon } from "../design/icons";
import { DROP_END, dropFrame, isStill, type Slosh, stepSlosh } from "../lib/glassDrop";
import { fileVisual } from "../lib/present";
import type { DownloadItem } from "../lib/types";

const SIZE = 140;
const CX = 70;
const CY = 74;
const R = 50;
const MINT = "127,216,195";
const BLUE = "63,136,236";
const PEACH = "255,180,140";
/** Each stream's way down: where it starts and where it meets the others. */
const STREAMS: [string, number, number][] = [
  [MINT, 20, 65],
  [PEACH, 120, 75],
  [BLUE, 70, 70],
];

/** A point `u` (0..1) of the way down a stream: first towards the middle, then straight down. */
function streamAt(from: number, to: number, u: number): [number, number] {
  const k = Math.min(1, u / 0.6);
  return [from + (to - from) * k * k * (3 - 2 * k), u * 112];
}

function drawBack(g: CanvasRenderingContext2D, t: number, lean: number) {
  const f = dropFrame(t);
  g.clearRect(0, 0, SIZE, SIZE);
  // The colour the drop throws on what is under it.
  const glow = g.createRadialGradient(CX, CY + 10, 10, CX, CY + 10, SIZE - CY - 10);
  glow.addColorStop(0, `rgba(${BLUE},${0.34 * (f.level + 0.3)})`);
  glow.addColorStop(1, `rgba(${BLUE},0)`);
  g.fillStyle = glow;
  g.fillRect(0, 0, SIZE, SIZE);
  const glass = g.createLinearGradient(CX - R, CY - R, CX + R, CY + R);
  glass.addColorStop(0, "rgba(255,255,255,.85)");
  glass.addColorStop(0.55, "rgba(214,232,252,.42)");
  glass.addColorStop(1, "rgba(255,255,255,.6)");
  g.fillStyle = glass;
  g.beginPath();
  g.arc(CX, CY, R, 0, Math.PI * 2);
  g.fill();
  if (f.head > f.tail) {
    g.lineCap = "round";
    g.lineJoin = "round";
    for (const [color, from, to] of STREAMS) {
      g.beginPath();
      for (let i = 0; i <= 24; i++) g.lineTo(...streamAt(from, to, f.tail + ((f.head - f.tail) * i) / 24));
      g.strokeStyle = `rgb(${color})`;
      g.lineWidth = 9;
      g.stroke();
      g.strokeStyle = "rgba(255,255,255,.45)";
      g.lineWidth = 2;
      g.stroke();
    }
  }
  liquid(g, t, lean, 0.45, 2.1);
}

function drawFront(g: CanvasRenderingContext2D, t: number, lean: number) {
  g.clearRect(0, 0, SIZE, SIZE);
  liquid(g, t, lean, 0.72, 0);
  // Glass: a darker edge that also shows on white, a bright rim inside it, and the light on top.
  g.lineWidth = 1.2;
  g.strokeStyle = "rgba(58,110,184,.34)";
  g.beginPath();
  g.arc(CX, CY, R - 0.6, 0, Math.PI * 2);
  g.stroke();
  const rim = g.createLinearGradient(CX, CY - R, CX, CY + R);
  rim.addColorStop(0, "rgba(255,255,255,.95)");
  rim.addColorStop(0.5, "rgba(255,255,255,.15)");
  rim.addColorStop(1, "rgba(255,255,255,.7)");
  g.strokeStyle = rim;
  g.lineWidth = 2;
  g.beginPath();
  g.arc(CX, CY, R - 2.4, 0, Math.PI * 2);
  g.stroke();
  g.lineCap = "round";
  g.strokeStyle = "rgba(255,255,255,.9)";
  g.lineWidth = 5;
  g.beginPath();
  g.arc(CX, CY, R - 10, Math.PI * 1.08, Math.PI * 1.32);
  g.stroke();
  g.beginPath();
  g.arc(CX, CY, R - 10, Math.PI * 1.39, Math.PI * 1.4);
  g.stroke();
}

function liquid(g: CanvasRenderingContext2D, t: number, lean: number, alpha: number, phase: number) {
  const f = dropFrame(t);
  if (f.level <= 0) return;
  const r = R - 3.5;
  const top = CY + r - 2 * r * f.level;
  g.save();
  g.beginPath();
  g.arc(CX, CY, r, 0, Math.PI * 2);
  g.clip();
  const ink = g.createLinearGradient(CX - r, top, CX + r, CY + r);
  ink.addColorStop(0, `rgba(${MINT},${alpha})`);
  ink.addColorStop(0.48, `rgba(${BLUE},${alpha})`);
  ink.addColorStop(1, `rgba(${PEACH},${alpha})`);
  const surface = () => {
    for (let x = CX - r; x <= CX + r; x += 3) {
      const ripple = Math.sin(x * 0.085 + t * 0.0085 + phase) * f.wave + Math.sin(x * 0.05 + phase) * 1.6;
      g.lineTo(x, top + ripple + lean * (x - CX));
    }
  };
  g.beginPath();
  surface();
  g.lineTo(CX + r, CY + r);
  g.lineTo(CX - r, CY + r);
  g.closePath();
  g.fillStyle = ink;
  g.fill();
  g.beginPath();
  surface();
  g.strokeStyle = "rgba(255,255,255,.75)";
  g.lineWidth = 1.4;
  g.stroke();
  g.restore();
}

/** A finished file: three streams fill a glass drop and the file floats up in it. Plays once and
 *  then stops drawing; the pointer can stir the liquid. Still, and finished, with less motion. */
export function GlassDrop({ item }: { item?: Pick<DownloadItem, "fileName" | "kind" | "category" | "media"> }) {
  const root = useRef<HTMLSpanElement>(null);
  const back = useRef<HTMLCanvasElement>(null);
  const front = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const el = root.current;
    const ctx = [back.current?.getContext("2d"), front.current?.getContext("2d")];
    const [bg, fg] = ctx;
    if (!el || !bg || !fg) return;
    const still = () => document.documentElement.classList.contains("reduce-motion");
    const scale = Math.max(2, window.devicePixelRatio || 1);
    for (const g of [bg, fg]) {
      g.canvas.width = g.canvas.height = SIZE * scale;
      g.scale(scale, scale);
    }
    let slosh: Slosh = { tilt: 0, speed: 0 };
    let t = 0;
    let last = 0;
    let frame = 0;
    const draw = () => {
      const f = dropFrame(t);
      drawBack(bg, t, -slosh.tilt * 0.6);
      drawFront(fg, t, slosh.tilt);
      el.style.setProperty("--rise", String(f.file));
      el.style.setProperty("--lean", `${slosh.tilt * 26}deg`);
      el.style.setProperty("--check", String(f.check));
    };
    const tick = (now: number) => {
      const dt = last ? Math.min(now - last, 50) : 16;
      last = now;
      t = Math.min(DROP_END, t + dt);
      slosh = stepSlosh(slosh, dt);
      const done = t >= DROP_END && isStill(slosh);
      if (done) slosh = { tilt: 0, speed: 0 };
      draw();
      frame = done ? 0 : requestAnimationFrame(tick);
    };
    const run = () => {
      if (frame) return;
      last = 0;
      frame = requestAnimationFrame(tick);
    };
    const play = () => {
      if (document.hidden) return;
      document.removeEventListener("visibilitychange", play);
      t = 0;
      run();
    };
    const stir = (e: PointerEvent) => {
      if (still() || t < DROP_END * 0.5) return;
      slosh = { ...slosh, speed: Math.max(-3, Math.min(3, slosh.speed + e.movementX * 0.05)) };
      run();
    };
    // Finished until it plays: a window nobody sees yet, or one with less motion, has the picture.
    t = DROP_END;
    draw();
    if (!still()) {
      if (document.hidden) document.addEventListener("visibilitychange", play);
      else play();
    }
    el.addEventListener("pointermove", stir);
    return () => {
      cancelAnimationFrame(frame);
      document.removeEventListener("visibilitychange", play);
      el.removeEventListener("pointermove", stir);
    };
  }, []);

  const v = item ? fileVisual(item) : null;
  return (
    <span ref={root} className="glassdrop" style={v ? ({ "--tint": `var(${v.tint})` } as CSSProperties) : undefined}>
      <canvas ref={back} aria-hidden="true" />
      <span className="glassdrop__file">{v && <Icon name={v.icon} size={22} strokeWidth={2} />}</span>
      <canvas ref={front} aria-hidden="true" />
      <span className="glassdrop__check">
        <Icon name="check" size={15} strokeWidth={3} />
      </span>
    </span>
  );
}
