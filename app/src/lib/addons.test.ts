import { beforeEach, describe, expect, it, vi } from "vitest";

const offer = vi.fn();
const install = vi.fn();
const kept = vi.fn();
const list = vi.fn();
vi.mock("./api", () => ({
  inTauri: true,
  api: { addons: async () => installed, addonListKept: () => kept(), addonList: (a: boolean) => list(a), addonLookForUpdates: async () => undefined, addonOfferLink: (u: string) => offer(u), addonInstall: (d: string) => install(d), hubSources: async () => [] },
}));

import type { AddonInfo, HubFile, HubFound, ListedAddon } from "./api";
import { aboutOf, elsewhere, iconOf, loadCommunity, matching, offerFrom, pictureOf, put, tidyLog, useAddons, why } from "./addons";
import { workKey } from "./hub";

let installed: AddonInfo[] = [];
const work = (extra: Partial<HubFound>) => ({ source: "addon:ornek", title: "A", thumb: "", file: "", files: "", ...extra }) as HubFound;
const file = (url: string) => ({ name: "a", url }) as HubFile;

beforeEach(() => {
  installed = [];
  offer.mockReset();
  install.mockReset();
  useAddons.setState({ list: [], offer: null, busy: false, wrong: null });
});

describe("works of add-ons", () => {
  it("tells works apart by their id, and others as before", () => {
    expect(workKey(work({ id: "1" }))).not.toBe(workKey(work({ id: "2" })));
    expect(workKey(work({ source: "archive", files: "https://a.org/x" }))).toBe("archive https://a.org/x");
    expect(workKey(work({ source: "archive", file: "https://a.org/x.pdf" }))).toBe("archive https://a.org/x.pdf");
  });

  it("shows an add-on's pictures through ADM, and only those", () => {
    const url = "https://ornek.org/كىتاب.jpg?w=200&h=1+2#x";
    const shown = pictureOf(work({ thumb: url }));
    expect(shown).toMatch(/^(adm-img:\/\/localhost|http:\/\/adm-img\.localhost)\/ornek\?u=/);
    expect(new URL(shown.replace("adm-img:", "http:")).searchParams.get("u")).toBe(url);
    expect(pictureOf(work({ source: "archive", thumb: url }))).toBe(url);
    expect(pictureOf(work({}))).toBe("");
  });

  it("asks for a new icon when the version changes", () => {
    const a = { id: "ornek", icon: true, version: "1.0" } as AddonInfo;
    expect(iconOf(a)).not.toBe(iconOf({ ...a, version: "1.1" }));
    expect(iconOf({ ...a, icon: false })).toBe("");
    // Before it is installed the draft has the icon.
    expect(iconOf(a, "draft-1")).toContain("/draft-1?");
  });

  it("names the sites that aren't the add-on's own", () => {
    expect(elsewhere([file("https://ornek.org/a"), file("https://cdn.ornek.org/b"), file("https://d.org/c"), file("https://d.org/e")], ["ornek.org"])).toEqual(["d.org"]);
    expect(elsewhere([file("https://notornek.org/a")], ["ornek.org"])).toEqual(["notornek.org"]);
    expect(elsewhere([file("not an address")], ["ornek.org"])).toEqual([]);
  });
});

describe("what went wrong", () => {
  it("has words of its own for every code", () => {
    const codes = ["addon-bad: x", "addon-site: a.org", "addon-newer", "addon-system", "addon-stopped", "addon-slow", "addon-failed: x (a.js:1)", "addon-off", "addon-programs", "addon-secret", "addon-blocked", "addon-changed", "addon-unlisted", "addon-older", "source-closed", "source-busy", "source-missing", "source-draft"];
    const said = codes.map((c) => why(c).text);
    const silent = why("something else").text;
    expect(new Set(said).size).toBe(codes.length);
    for (const s of said) expect(s).not.toBe(silent);
  });

  it("keeps what an add-on said, and the site it asked for", () => {
    expect(why("addon-failed: x is not a function (main.js:12)").body).toBe("x is not a function (main.js:12)");
    expect(why(new Error("addon-bad: name is missing")).body).toBe("name is missing");
    expect(why("addon-site: takip.org").text).toContain("takip.org");
  });
});

describe("the card", () => {
  it("shows an offer, and the reason when there is none", async () => {
    offer.mockRejectedValueOnce("source-missing");
    await offerFrom({ link: "https://a.org/x.admaddon" });
    expect(useAddons.getState()).toMatchObject({ offer: null, busy: false });
    expect(useAddons.getState().wrong).not.toBeNull();
    offer.mockResolvedValueOnce({ draft: "d" });
    await offerFrom({ link: "https://a.org/x.admaddon" });
    expect(useAddons.getState()).toMatchObject({ offer: { draft: "d" }, wrong: null });
  });

  it("keeps the card open when installing fails", async () => {
    useAddons.setState({ offer: { draft: "d", addon: { id: "ornek" } } as never });
    install.mockRejectedValueOnce("addon-system");
    expect(await put()).toBe(false);
    expect(useAddons.getState().offer).not.toBeNull();
    expect(useAddons.getState().wrong).not.toBeNull();
    install.mockResolvedValueOnce({});
    installed = [{ id: "ornek" } as AddonInfo];
    expect(await put()).toBe(true);
    expect(useAddons.getState()).toMatchObject({ offer: null, list: [{ id: "ornek" }] });
  });

  it("shows the newer link when an older one answers late", async () => {
    let late: (o: unknown) => void = () => {};
    offer.mockReturnValueOnce(new Promise((r) => (late = r)));
    const first = offerFrom({ link: "https://a.org/1.admaddon" });
    offer.mockResolvedValueOnce({ draft: "2" });
    await offerFrom({ link: "https://a.org/2.admaddon" });
    late({ draft: "1" });
    await first;
    expect(useAddons.getState().offer).toMatchObject({ draft: "2" });
  });

  it("says what it is in the language of the window, else in English, else in any", () => {
    expect(aboutOf({ en: "Books", tr: "Kitaplar" }, "tr")).toBe("Kitaplar");
    expect(aboutOf({ en: "Books", tr: "Kitaplar" }, "ug")).toBe("Books");
    expect(aboutOf({ tr: "Kitaplar" }, "de")).toBe("Kitaplar");
    expect(aboutOf({}, "de")).toBe("");
  });
});

describe("the community", () => {
  const one = (id: string, name: string, kinds: string[], about: Record<string, string>, host = "a.org") => ({ id, name, author: "Ayşe", kinds, about, hosts: [host] }) as unknown as ListedAddon;
  const all = [one("a", "Köy türküleri", ["audio"], { en: "Village songs", tr: "Köylerde kaydedildi" }, "songs.example.org"), one("b", "Theses", ["document"], { en: "Given away by universities" })];
  const ids = (words: string, kind: "all" | "audio" | "document" = "all", language = "tr") => matching(all, words, kind, language).map((a) => a.id);

  it("is searched by name, author, what it does and its sites, letters with or without their marks", () => {
    expect(ids("")).toEqual(["a", "b"]);
    expect(ids("koy TURKU")).toEqual(["a"]);
    expect(ids("ayse universities")).toEqual(["b"]);
    expect(ids("songs.example")).toEqual(["a"]);
    expect(ids("kaydedildi", "all", "de")).toEqual([]);
    expect(ids("yok")).toEqual([]);
  });

  it("shows the last good list while the newest one is on its way", async () => {
    useAddons.setState({ community: null, asking: false });
    let come: (c: unknown) => void = () => {};
    kept.mockResolvedValue({ there: true, addons: [{ id: "old" }], wrong: "" });
    list.mockReturnValueOnce(new Promise((r) => (come = r)));
    const first = loadCommunity();
    await vi.waitFor(() => expect(useAddons.getState().community?.addons).toEqual([{ id: "old" }]));
    expect(useAddons.getState().asking).toBe(true);
    // Not a second time meanwhile.
    await loadCommunity(true);
    expect(list).toHaveBeenCalledTimes(1);
    come({ there: true, addons: [{ id: "new" }], wrong: "" });
    await first;
    expect(useAddons.getState()).toMatchObject({ asking: false, community: { addons: [{ id: "new" }] } });
    // After an error it can be asked for again.
    list.mockRejectedValueOnce("x");
    await expect(loadCommunity(true)).rejects.toBe("x");
    expect(useAddons.getState().asking).toBe(false);
  });

  it("can be narrowed to a kind", () => {
    expect(ids("", "audio")).toEqual(["a"]);
    expect(ids("koy", "document")).toEqual([]);
  });
});

it("writes a log that can be pasted", () => {
  expect(tidyLog([{ at: 0, kind: "error", text: "x (main.js:1)" }])).toMatch(/^\d\d:\d\d:\d\d error {3}x \(main\.js:1\)$/);
});
