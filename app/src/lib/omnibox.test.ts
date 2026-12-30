import { describe, expect, it } from "vitest";
import { omniboxLinks } from "./omnibox";

describe("omnibox", () => {
  it("reads a pasted address as a link, not as a search", () => {
    expect(omniboxLinks("https://example.com/a.zip")).toEqual(["https://example.com/a.zip"]);
    expect(omniboxLinks("  https://example.com/a.zip \n")).toEqual(["https://example.com/a.zip"]);
    expect(omniboxLinks("magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a")).toHaveLength(1);
  });

  it("reads several pasted addresses as a batch, each once", () => {
    expect(omniboxLinks("https://a.com/1\nhttps://a.com/2 https://a.com/1")).toEqual(["https://a.com/1", "https://a.com/2"]);
  });

  it("leaves everything else to the search", () => {
    expect(omniboxLinks("")).toEqual([]);
    expect(omniboxLinks("ubuntu")).toEqual([]);
    expect(omniboxLinks("report.pdf")).toEqual([]);
    // Words around an address: a search, so nothing downloads by surprise.
    expect(omniboxLinks("notes https://a.com/1")).toEqual([]);
  });
});
