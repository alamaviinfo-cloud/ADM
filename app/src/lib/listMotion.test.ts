import { describe, expect, it } from "vitest";
import { type Listing, listMove, MOST_LEAVING } from "./listMotion";

const listing = (ids: string[], patch: Partial<Listing> = {}): Listing => ({ ids, view: "all", search: "", ...patch });

describe("how the list moves when it changes", () => {
  it("a deleted row leaves and the others close up", () => {
    const move = listMove(listing(["a", "b", "c"]), listing(["a", "c"]), ["a", "b", "c"]);
    expect(move).toEqual({ glide: true, leaving: ["b"], arriving: new Set(), swap: false });
  });

  it("only rows that were on the screen are seen leaving, and never a crowd of them", () => {
    const many = Array.from({ length: 500 }, (_, i) => `d${i}`);
    expect(listMove(listing(many), listing([]), many.slice(0, 12)).leaving).toEqual(many.slice(0, 12));
    expect(listMove(listing(many), listing([]), many).leaving).toHaveLength(MOST_LEAVING);
  });

  it("another order glides, with nobody leaving", () => {
    expect(listMove(listing(["a", "b"]), listing(["b", "a"]), ["a", "b"])).toEqual({ glide: true, leaving: [], arriving: new Set(), swap: false });
  });

  it("a row that comes back arrives", () => {
    const move = listMove(listing(["a"]), listing(["a", "b"]), ["a"]);
    expect([...move.arriving]).toEqual(["b"]);
    expect(move.leaving).toEqual([]);
  });

  it("nothing flies about while someone types a search", () => {
    const move = listMove(listing(["a", "b"]), listing(["b"], { search: "b" }), ["a", "b"]);
    expect(move).toEqual({ glide: false, leaving: [], arriving: new Set(), swap: false });
  });

  it("another section is a new page, not the old rows on the move", () => {
    const move = listMove(listing(["a", "b"]), listing(["b", "x"], { view: "trash" }), ["a", "b"]);
    expect(move).toEqual({ glide: false, leaving: [], arriving: new Set(), swap: true });
  });
});
