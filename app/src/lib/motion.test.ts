import { describe, expect, it } from "vitest";
import { clampSide, dragSide, SIDE_DEFAULT, SIDE_MAX, SIDE_MIN } from "./motion";

describe("the sidebar's width", () => {
  it("keeps what someone chose, within what the panel can show", () => {
    expect(clampSide(300, 1600)).toBe(300);
    expect(clampSide(20, 1600)).toBe(SIDE_MIN);
    expect(clampSide(4000, 1600)).toBe(SIDE_MAX);
  });

  it("leaves the list its room in a small window", () => {
    expect(clampSide(360, 760)).toBe(236);
    // Never narrower than its texts need, however small the window.
    expect(clampSide(360, 500)).toBe(SIDE_MIN);
  });

  it("falls back to the usual width when what was stored makes no sense", () => {
    for (const broken of [undefined, null, "wide", Number.NaN, {}, Number.POSITIVE_INFINITY]) {
      expect(clampSide(broken, 1600)).toBe(SIDE_DEFAULT);
    }
  });

  it("dragged well past its narrowest, it becomes the icon rail, and comes back when dragged out", () => {
    expect(dragSide(190, 1600)).toEqual({ rail: false, width: SIDE_MIN });
    expect(dragSide(120, 1600).rail).toBe(true);
    expect(dragSide(280, 1600)).toEqual({ rail: false, width: 280 });
  });
});
