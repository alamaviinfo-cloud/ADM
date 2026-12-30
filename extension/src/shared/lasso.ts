/** The lasso's geometry (pure, tested). */
export interface Point {
  x: number;
  y: number;
}

/** Ray casting; the drawn line closes itself from its last point to its first. */
export function inside(p: Point, line: Point[]): boolean {
  let hit = false;
  for (let i = 0, j = line.length - 1; i < line.length; j = i++) {
    const [a, b] = [line[i]!, line[j]!];
    if (a.y > p.y !== b.y > p.y && p.x < ((b.x - a.x) * (p.y - a.y)) / (b.y - a.y) + a.x) hit = !hit;
  }
  return hit;
}

/** A click with a shaky hand, not a line drawn around something. */
export function isClick(line: Point[]): boolean {
  const xs = line.map((p) => p.x);
  const ys = line.map((p) => p.y);
  return Math.max(...xs) - Math.min(...xs) < 8 && Math.max(...ys) - Math.min(...ys) < 8;
}
