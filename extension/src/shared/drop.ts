/**
 * The drop ("Damla"): a glass drop filling with ADM's three colours. Drawn, not blurred, so it can
 * sit over a video (#369): no filter, shadow or backdrop. The liquid moves only when its level
 * changes (a CSS transition on `.liq`), never by itself.
 */

let seq = 0;

/** Where the liquid's group sits for a level of 0..1: up as it fills, and sideways so the wave runs. */
export function liquidTransform(level: number): string {
  const l = Math.min(1, Math.max(0, Number.isFinite(level) ? level : 0));
  // Empty: below the glass. Full: above it, the wave out of sight.
  return `translate(${(-100 * l).toFixed(1)}px, ${(100 - 108 * l).toFixed(1)}px)`;
}

/** `inner`: what stands in the middle (a number, an icon). It stays readable on glass and liquid. */
export function dropSvg(level: number, inner = ''): string {
  const id = `d${++seq}`;
  const wave = 'M0 4 Q12.5 -3 25 4 T50 4 T75 4 T100 4 T125 4 T150 4 T175 4 T200 4';
  return `<span class="drop"><svg viewBox="0 0 100 100" aria-hidden="true">
<defs><clipPath id="${id}c"><circle cx="50" cy="50" r="45"/></clipPath>
<linearGradient id="${id}l" x1="0" y1="0" x2="100" y2="100" gradientUnits="userSpaceOnUse"><stop stop-color="#7fd8c3"/><stop offset=".5" stop-color="#3f88ec"/><stop offset="1" stop-color="#ffb48c"/></linearGradient>
<linearGradient id="${id}g" x1="0" y1="0" x2="1" y2="1"><stop stop-color="#fff"/><stop offset=".55" stop-color="#dcebfb"/><stop offset="1" stop-color="#f6faff"/></linearGradient>
<mask id="${id}m"><g class="liq" style="transform:${liquidTransform(level)}"><path d="${wave} V120 H0Z" fill="#fff"/></g></mask></defs>
<circle cx="50" cy="50" r="48.5" fill="url(#${id}g)" stroke="#a9c3e2" stroke-width="1.5"/>
<g clip-path="url(#${id}c)"><rect width="100" height="100" fill="url(#${id}l)" mask="url(#${id}m)"/>
<g class="liq" style="transform:${liquidTransform(level)}"><path d="${wave}" fill="none" stroke="#fff" stroke-width="2.5" opacity=".85"/></g></g>
<path d="M17 40A35 35 0 0 1 38 18" fill="none" stroke="#fff" stroke-width="6" stroke-linecap="round"/><circle cx="46" cy="15.5" r="2.8" fill="#fff"/>
</svg><span class="in">${inner}</span></span>`;
}

/** Moves the liquid of a drop already on the page. */
export function setLevel(root: ParentNode, level: number): void {
  const to = liquidTransform(level);
  root.querySelectorAll<SVGGElement>('.liq').forEach((g) => {
    if (g.style.transform !== to) g.style.transform = to;
  });
}

/** Shared by the button over videos, the popup and the lasso (each has its own document or shadow root). */
export const DROP_CSS = `
.drop { position: relative; display: block; width: var(--drop, 48px); height: var(--drop, 48px); flex: none; }
.drop svg:first-child { display: block; width: 100%; height: 100%; }
.drop .liq { transition: transform .7s cubic-bezier(.3,.8,.3,1); }
.drop .in { position: absolute; inset: 0; display: grid; place-items: center; color: #12304a; font-weight: 700; line-height: 1; }
.drop .in svg { display: block; }
.drop .num { padding: 3px 5px; border-radius: 9px; background: #f7fbff; font-size: calc(var(--drop, 48px) * .235); font-variant-numeric: tabular-nums; }
.drop .badge { display: grid; place-items: center; width: 52%; height: 52%; border-radius: 50%; background: #f7fbff; color: #1b6fd6; }
@media (prefers-reduced-motion: reduce) { .drop .liq { transition: none; } }
`;

export const num = (text: string): string => `<span class="num">${text}</span>`;
export const badge = (icon: string): string => `<span class="badge">${icon}</span>`;
