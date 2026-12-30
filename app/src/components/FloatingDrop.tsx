import { useId } from "react";

const WAVE = "M-60 0 Q-47.5 -7 -35 0 T-10 0 T15 0 T40 0 T65 0 T90 0 T115 0 T140 0 T165 0";

/**
 * The drop of the browser extension ("Damla", extension/src/shared/drop.ts) in the app's own web
 * views: glass, and ADM's three colours as the liquid. What moves is the air above the liquid.
 * `lean` pushes the wave to one side (-1 or 1).
 */
export function FloatingDrop({ level, lean, failed }: { level: number; lean: number; failed: boolean }) {
  const id = useId().replace(/:/g, "");
  // Empty: the surface is just under the glass. Full: just above it, the wave out of sight.
  const y = 101 - 109 * Math.min(1, Math.max(0, level));
  const [a, b, c] = failed ? ["#f2a5a0", "#d8505a", "#ffb48c"] : ["#7fd8c3", "#3f88ec", "#ffb48c"];
  return (
    <svg viewBox="0 0 100 100" aria-hidden="true">
      <defs>
        <clipPath id={`${id}c`}><circle cx="50" cy="50" r="45" /></clipPath>
        <linearGradient id={`${id}l`} x1="0" y1="0" x2="100" y2="100" gradientUnits="userSpaceOnUse">
          <stop stopColor={a} />
          <stop offset=".5" stopColor={b} />
          <stop offset="1" stopColor={c} />
        </linearGradient>
      </defs>
      <circle cx="50" cy="50" r="48.5" fill="#eef5fd" stroke="#a9c3e2" strokeWidth="1.5" />
      <g clipPath={`url(#${id}c)`}>
        <rect width="100" height="100" fill={`url(#${id}l)`} />
        <g className="fdrop__air" style={{ transform: `translate(${lean * 14}px, ${y.toFixed(1)}px)` }}>
          <path d={`${WAVE} V-130 H-60Z`} fill="#eef5fd" />
          <path d={WAVE} fill="none" stroke="#fff" strokeWidth="2.5" opacity=".85" />
        </g>
      </g>
      <path d="M17 40A35 35 0 0 1 38 18" fill="none" stroke="#fff" strokeWidth="6" strokeLinecap="round" />
      <circle cx="46" cy="15.500" r="2.800" fill="#fff" />
    </svg>
  );
}
