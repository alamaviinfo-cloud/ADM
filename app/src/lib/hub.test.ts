import { beforeEach, describe, expect, it, vi } from "vitest";

const hubSearch = vi.fn();
vi.mock("./api", () => ({ api: { hubSources: async () => sources, hubSearch: (...a: unknown[]) => hubSearch(...a), hubSetSource: async (id: string, on: boolean) => void (sources.find((s) => s.id === id)!.on = on) } }));

import type { HubFile, HubFound, HubSource, HubTopic } from "./api";
import { archName, askAgain, browserSearch, creditLine, inBrowser, inOrder, interleave, isTaken, previewFile, runsOn, search, searchFor, showMore, switchSource, terms, topicOf, topicSources, useHub } from "./hub";

let sources: HubSource[] = [];
const source = (id: string, kinds = ["video"], on = true) => ({ id, name: id, home: "https://a.org", hosts: ["a.org"], kinds, on, added: false }) as HubSource;
const work = (source: string, n: number, extra: Partial<HubFound> = {}): HubFound =>
  ({ source, kind: "video", title: `${source}${n}`, by: "", year: "", license: null, thumb: "", page: `https://${source}.org/${n}`, file: `https://${source}.org/${n}.mp4`, files: "", fileName: "", ...extra }) as HubFound;
const page = (id: string, from: number, count: number) => Array.from({ length: count }, (_, i) => work(id, from + i));

beforeEach(() => {
  sources = [source("a"), source("b"), source("c", ["audio"]), source("d", ["video"], false)];
  hubSearch.mockReset();
  useHub.setState({ sources: [], query: "", asked: "", kind: "video", results: {}, state: {}, page: {}, more: {}, panel: null });
});

describe("searching", () => {
  it("asks only the sources that are on and have this kind", async () => {
    hubSearch.mockImplementation(async (id: string) => page(id, 0, 2));
    await search(" moon ");
    expect(hubSearch.mock.calls).toEqual([["a", "video", "moon", 1], ["b", "video", "moon", 1]]);
    expect(useHub.getState().state).toEqual({ a: "done", b: "done" });
  });

  it("tells an add-on that didn't work from a site that didn't answer", async () => {
    hubSearch.mockImplementation(async (id: string) => {
      throw id === "a" ? "addon-failed: x (main.js:1)" : "error sending request";
    });
    await search("moon");
    expect(useHub.getState().state).toEqual({ a: "broken", b: "silent" });
  });

  it("asks an add-on for another page however few it gave", async () => {
    sources = [{ ...source("a"), addon: "a" }, source("b")];
    hubSearch.mockImplementation(async (id: string) => page(id, 0, 2));
    await search("moon");
    expect(useHub.getState().more).toEqual({ a: true, b: false });
  });

  it("keeps the others when one source is busy, and asks that one again", async () => {
    hubSearch.mockImplementation(async (id: string) => {
      if (id === "a") throw "source-busy";
      return page(id, 0, 1);
    });
    await search("moon");
    expect(useHub.getState().state).toEqual({ a: "busy", b: "done" });
    hubSearch.mockImplementation(async (id: string) => page(id, 0, 1));
    await askAgain("a");
    expect(hubSearch.mock.lastCall).toEqual(["a", "video", "moon", 1]);
    expect(useHub.getState().results.a).toHaveLength(1);
  });

  it("drops an answer that comes after newer words", async () => {
    let late = (_: HubFound[]) => {};
    hubSearch.mockImplementationOnce(() => new Promise((r) => (late = r)));
    sources = [source("a")];
    const first = search("old");
    await Promise.resolve();
    await Promise.resolve();
    hubSearch.mockImplementation(async () => page("a", 50, 1));
    await search("new");
    late(page("a", 0, 5));
    await first;
    expect(useHub.getState().results.a!.map((f) => f.title)).toEqual(["a50"]);
  });

  it("never asks a site that is searched in the browser", async () => {
    const site = { ...source("e"), browser: "https://e.org/?s={query}" };
    sources = [site, source("a")];
    hubSearch.mockImplementation(async (id: string) => page(id, 0, 1));
    await search("ئۇيغۇر تارىخى");
    expect(hubSearch.mock.calls.map(([id]) => id)).toEqual(["a"]);
    expect(inBrowser(sources, "video", "mac")).toEqual([site]);
    expect(inBrowser([{ ...site, on: false }], "video", "mac")).toEqual([]);
    expect(decodeURIComponent(browserSearch(site, "a&b $& c"))).toBe("https://e.org/?s=a&b $& c");
    expect(browserSearch(site, "a&b")).toBe("https://e.org/?s=a%26b");
  });

  it("goes on with a web page as long as anything new comes", async () => {
    sources = [{ ...source("a"), page: true }];
    hubSearch.mockImplementation(async (_: string, _k: string, _q: string, n: number) => (n < 3 ? page("a", n * 10, 10) : []));
    await search("moon");
    expect(useHub.getState().more.a).toBe(true);
    await showMore();
    await showMore();
    expect(useHub.getState()).toMatchObject({ more: { a: false }, page: { a: 3 } });
    expect(useHub.getState().results.a).toHaveLength(20);
  });

  it("adds the next page and stops when nothing new comes", async () => {
    sources = [source("a")];
    hubSearch.mockImplementation(async (_: string, _k: string, _q: string, n: number) => (n < 3 ? page("a", (n - 1) * 20, 20) : page("a", 0, 20)));
    await search("moon");
    await showMore();
    expect(useHub.getState().results.a).toHaveLength(40);
    await showMore();
    expect(useHub.getState().results.a).toHaveLength(40);
    expect(useHub.getState().more.a).toBe(false);
  });

  it("takes a source's works away when it is switched off, and asks it when it is switched on", async () => {
    hubSearch.mockImplementation(async (id: string) => page(id, 0, 1));
    await search("moon");
    await switchSource("a", false);
    expect(useHub.getState().results.a).toEqual([]);
    expect(useHub.getState().state).toEqual({ b: "done" });
    await switchSource("d", true);
    expect(useHub.getState().results.d).toHaveLength(1);
  });
});

describe("showing", () => {
  it("takes one from each source in turn", () => {
    expect(interleave(["a", "b"], { a: page("a", 1, 3), b: page("b", 1, 1) }).map((f) => f.title)).toEqual(["a1", "b1", "a2", "a3"]);
    expect(interleave([], {})).toEqual([]);
  });

  it("says what a licence allows, and nothing when it is unknown", () => {
    const l = { name: "CC BY-NC 4.0", url: "", commercial: false, changes: true, credit: true };
    expect(terms(l)).toEqual([{ text: "commercial", ok: false }, { text: "changes", ok: true }, { text: "credit", ok: true }]);
    expect(terms({ ...l, commercial: null, changes: null, credit: null })).toEqual([]);
    expect(terms(null)).toEqual([]);
  });

  it("knows a work that was downloaded before", () => {
    const one = work("a", 1);
    const many = work("a", 2, { file: "", files: "https://a.org/list" });
    expect(isTaken(one, new Set([one.file]))).toBe(true);
    // Its page alone may hold other works.
    expect(isTaken(one, new Set([one.page]))).toBe(false);
    expect(isTaken(many, new Set([many.page]))).toBe(true);
    expect(isTaken(work("a", 3, { page: "" }), new Set([""]))).toBe(false);
  });

  it("plays the lightest copy of the ticked film", () => {
    const f = (name: string, size: number | null, best = false) => ({ name, url: name, size, original: false, best }) as HubFile;
    const name = (l: HubFile[], kind: "video" | "audio" | "document" = "video") => previewFile(l, kind)?.name;
    expect(name([f("a.mpeg", 900, true), f("a.mp4", 90), f("a_512kb.mp4", 40), f("b.mp4", 1)])).toBe("a_512kb.mp4");
    expect(name([f("m~orig.mp4", null, true), f("m~large.mp4", null), f("m~mobile.mp4", null), f("m.srt", null)])).toBe("m~mobile.mp4");
    expect(name([f("a.mpeg", 900, true), f("b.mp4", 1)])).toBeUndefined();
    expect(name([f("1.mp3", 9, true), f("2.mp3", 3, true)], "audio")).toBe("1.mp3");
    expect(name([f("a.pdf", 9, true)], "document")).toBeUndefined();
  });

  it("writes the credit", () => {
    expect(creditLine(work("a", 1, { by: "Méliès", license: { name: "CC0", url: "", commercial: true, changes: true, credit: false } }))).toBe("a1 — Méliès, CC0, https://a.org/1");
  });
});

describe("programs", () => {
  const shop = (id: string, systems: string[]) => ({ ...source(id, ["program"]), systems }) as HubSource;

  it("asks only the catalogs of the chosen system, and tells them which one it is", async () => {
    sources = [shop("brew", ["mac"]), shop("winget", ["windows"]), shop("github", ["mac", "windows", "linux", "android"]), source("a")];
    useHub.setState({ system: "mac" });
    hubSearch.mockImplementation(async (id: string) => page(id, 0, 1));
    await search("vlc", "program");
    expect(hubSearch.mock.calls).toEqual([["brew", "program", "vlc", 1, "mac"], ["github", "program", "vlc", 1, "mac"]]);
    hubSearch.mockClear();
    await searchFor("windows");
    expect(hubSearch.mock.calls).toEqual([["winget", "program", "vlc", 1, "windows"], ["github", "program", "vlc", 1, "windows"]]);
    expect(useHub.getState().results.brew).toBeUndefined();
  });

  it("shows the catalog's programs before the projects", () => {
    const all = [shop("github", ["mac", "windows"]), shop("brew", ["mac"])];
    const titles = (l: HubFound[]) => l.map((f) => f.title);
    expect(titles(inOrder(all, "program", { github: page("github", 1, 2), brew: page("brew", 1, 2) }))).toEqual(["brew1", "brew2", "github1", "github2"]);
    // What comes with the next page goes after what is on the screen.
    const first = titles(inOrder(all, "program", { github: page("github", 1, 24), brew: page("brew", 1, 24) }));
    const more = titles(inOrder(all, "program", { github: page("github", 1, 48), brew: page("brew", 1, 48) }));
    expect(more.slice(0, 48)).toEqual(first);
    expect(titles(inOrder(all, "video", { github: page("github", 1, 2), brew: page("brew", 1, 1) }))).toEqual(["github1", "brew1", "github2"]);
  });

  it("says in the words of each system what a file runs on", () => {
    const f = (system: string, arch: string) => ({ name: "", url: "", original: false, best: false, system, arch }) as HubFile;
    expect(runsOn(f("mac", "arm64"))).toBe("macOS · Apple silicon");
    expect(runsOn(f("windows", "arm64"))).toBe("Windows · ARM64");
    expect(runsOn(f("linux", ""))).toBe("Linux");
    expect(runsOn(f("other", "riscv"))).toBe("");
    expect(archName(f("mac", "x64"))).toBe("Intel");
  });

  it("knows a program is there already by any of its files", () => {
    const f = work("brew", 1, { file: "https://a.org/arm.dmg", own: [{ name: "x", url: "https://a.org/intel.dmg", original: false, best: false }] });
    expect(isTaken(f, new Set(["https://a.org/intel.dmg"]))).toBe(true);
    expect(isTaken(f, new Set(["https://a.org/other.dmg"]))).toBe(false);
  });
});

describe("followed topics", () => {
  const topic = (id: string, words: string, kind = "video") => ({ id, words, kind }) as HubTopic;
  it("knows the search it already follows, however it is typed", () => {
    const all = [topic("1", "van gogh", "document"), topic("2", "Van Gogh")];
    expect(topicOf(all, "  VAN   gogh ", "video")?.id).toBe("2");
    expect(topicOf(all, "van gogh", "audio")).toBeUndefined();
    expect(topicOf(all, "gogh", "video")).toBeUndefined();
    expect(topicOf([topic("3", "AC DC live")], "AC/DC: (live)", "video")?.id).toBe("3");
  });
  it("looks where a search would, and never in the browser", () => {
    const all = [source("a"), source("b", ["audio"]), source("c", ["video"], false), { ...source("d"), browser: "https://d.org/?q={query}" }];
    expect(topicSources(all, "video").map((s) => s.id)).toEqual(["a"]);
  });
});
