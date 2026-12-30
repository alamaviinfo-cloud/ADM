// The wheel that opens while files are dragged: what it offers for them, and where its petals are.
// The idea comes from Nashi (https://github.com/orkunisitmak/nashi-app, MIT).

import type { IconName } from "../design/icons/names";
import { fileExtension } from "./format";
import { t } from "./i18n";
import { kindByName, type MediaTarget, quickTargets, TARGET_NAMES } from "./media";
import { baseName } from "./media";

export type WheelAction = { type: "convert"; target: MediaTarget } | { type: "shrink" } | { type: "send" } | { type: "search" } | { type: "zip" } | { type: "torrent" };
export interface Petal {
  id: string;
  label: string;
  icon: IconName;
  action: WheelAction;
}

/** What can be done with all of these files. */
export function petalsFor(paths: string[]): Petal[] {
  const names = paths.map(baseName);
  if (!names.length) return [];
  if (names.every((n) => fileExtension(n) === "torrent")) return [{ id: "torrent", label: t("Download"), icon: "download", action: { type: "torrent" } }];
  const kinds = names.map(kindByName);
  const targets = names.map(quickTargets).reduce((a, b) => a.filter((x) => b.includes(x)));
  // The one asked for most first: it sits at the top.
  const order: MediaTarget[] = ["mp3", "mp4", "jpg", "png", "webp", "m4a", "wav", "flac", "webm", "gif"];
  const out: Petal[] = [...targets]
    .sort((a, b) => order.indexOf(a) - order.indexOf(b))
    .map((target) => ({ id: target, label: TARGET_NAMES[target], icon: "convert", action: { type: "convert", target } }));
  if (kinds.every((k) => k !== "other")) out.push({ id: "shrink", label: t("Make smaller"), icon: "shrink", action: { type: "shrink" } });
  out.push({ id: "send", label: t("To the phone"), icon: "phone", action: { type: "send" } });
  if (kinds.every((k) => k === "video" || k === "audio")) out.push({ id: "search", label: t("Search inside"), icon: "search", action: { type: "search" } });
  out.push({ id: "zip", label: "ZIP", icon: "file-archive", action: { type: "zip" } });
  return out;
}

/** In a circle of radius 100 around 0,0. */
export const OUTER = 96;
export const INNER = 40;

/** The petal under a point (`x`, `y` in the wheel's units); null in the middle or outside. */
export function petalAt(x: number, y: number, count: number): number | null {
  const r = Math.hypot(x, y);
  if (!count || r < INNER || r > 100) return null;
  const turn = 360 / count;
  const angle = (Math.atan2(y, x) * 180) / Math.PI + 90 + turn / 2;
  return Math.floor((((angle % 360) + 360) % 360) / turn) % count;
}

const point = (r: number, deg: number) => {
  const a = ((deg - 90) * Math.PI) / 180;
  return [r * Math.cos(a), r * Math.sin(a)] as const;
};

/** The outline of petal `i`, drawn with a round-cornered stroke of width 6 around it. */
export function petalPath(i: number, count: number): string {
  const [a, b] = [INNER + 4, OUTER - 4];
  const turn = 360 / count;
  const n = (v: number) => v.toFixed(2);
  if (count === 1) return `M0 ${-b}A${b} ${b} 0 1 1 -0.01 ${-b}ZM0 ${-a}A${a} ${a} 0 1 0 -0.01 ${-a}Z`;
  // The same gap between two petals inside and outside.
  const gap = (r: number) => (4.4 / r) * (180 / Math.PI);
  const from = i * turn - turn / 2;
  const to = from + turn;
  const [x1, y1] = point(b, from + gap(b));
  const [x2, y2] = point(b, to - gap(b));
  const [x3, y3] = point(a, to - gap(a));
  const [x4, y4] = point(a, from + gap(a));
  const big = turn > 180 ? 1 : 0;
  return `M${n(x1)} ${n(y1)}A${b} ${b} 0 ${big} 1 ${n(x2)} ${n(y2)}L${n(x3)} ${n(y3)}A${a} ${a} 0 ${big} 0 ${n(x4)} ${n(y4)}Z`;
}

/** The middle of petal `i`, for its icon and name. */
export function petalMiddle(i: number, count: number): readonly [number, number] {
  return point(count === 1 ? (OUTER + INNER) / 2 : (OUTER + INNER) / 2 + 2, (i * 360) / count);
}
