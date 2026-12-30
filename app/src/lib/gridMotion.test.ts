import { describe, expect, it } from "vitest";
import { arrivals } from "./gridMotion";

describe("cards coming in", () => {
  it("one after another, and nobody waits long", () => {
    const keys = Array.from({ length: 40 }, (_, i) => `k${i}`);
    const order = arrivals(new Map(), keys);
    expect([order.get("k0"), order.get("k1"), order.get("k12"), order.get("k39")]).toEqual([0, 1, 12, 12]);
  });

  it("a second source's cards start from the first again, and those there keep theirs", () => {
    const first = arrivals(new Map(), ["a", "b"]);
    const second = arrivals(first, ["a", "x", "b", "y"]);
    expect(Object.fromEntries(second)).toEqual({ a: 0, x: 0, b: 1, y: 1 });
  });
});
