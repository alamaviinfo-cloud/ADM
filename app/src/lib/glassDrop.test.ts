import { describe, expect, it } from "vitest";
import { DROP_END, DROP_LEVEL, dropFrame, isStill, type Slosh, stepSlosh } from "./glassDrop";

describe("finished-download animation", () => {
  it("starts empty", () => {
    expect(dropFrame(0)).toEqual({ head: 0, tail: 0, level: 0, wave: 0, file: 0, check: 0 });
  });

  it("ends at rest: poured out, calm, the file floating and checked", () => {
    expect(dropFrame(DROP_END)).toEqual({ head: 1, tail: 1, level: DROP_LEVEL, wave: 0, file: 1, check: 1 });
    expect(dropFrame(DROP_END * 10)).toEqual(dropFrame(DROP_END));
  });

  it("only ever fills up, and the streams' end never overtakes their start", () => {
    let last = -1;
    for (let t = 0; t <= DROP_END; t += 16) {
      const f = dropFrame(t);
      expect(f.level).toBeGreaterThanOrEqual(last);
      expect(f.tail).toBeLessThanOrEqual(f.head);
      last = f.level;
    }
  });

  it("comes to rest after a push, so nothing keeps drawing", () => {
    let s: Slosh = { tilt: 0, speed: 4 };
    let steps = 0;
    while (!isStill(s) && steps < 2000) {
      s = stepSlosh(s, 16);
      steps++;
    }
    expect(steps * 16).toBeLessThan(6000);
  });
});
