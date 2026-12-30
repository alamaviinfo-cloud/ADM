import { describe, expect, it } from "vitest";
import type { HubListed, HubSample } from "./api";
import { canMap, choicesOf, draftOf, exampleOf, guess, guessKind, isBrowserOnly, isWhole, kindsAreFree, type Recipe, withChoices, withKinds } from "./hubDraft";

const list = (fields: Record<string, string>, path = "results"): HubListed => ({ path, count: 10, fields: Object.entries(fields).map(([path, example]) => ({ path, example })) });

// As DOAJ answers.
const papers = list({
  "bibjson.abstract": "We looked at coffee.",
  "bibjson.author.0.affiliations": "A university",
  "bibjson.author.0.name": "Ada One",
  "bibjson.identifier.0.id": "10.1/x",
  "bibjson.journal.title": "Coffee Letters",
  "bibjson.link.0.type": "fulltext",
  "bibjson.link.0.url": "https://a.org/articles/1",
  "bibjson.title": "On coffee",
  "bibjson.year": "2019",
  created_date: "2020-01-01",
  id: "abc",
});
const songs = list({ name: "Rain", artist_name: "Bo", audio: "https://s.org/?track=1", image: "https://s.org/1.jpg", license_ccurl: "http://creativecommons.org/licenses/by/3.0/", shareurl: "https://s.org/t/1", releasedate: "2010-01-02" });
const sample: HubSample = { id: "a-org", name: "a.org", home: "https://api.a.org", host: "api.a.org", url: "https://api.a.org/?q={query}&page={page}", lists: [papers] };

describe("guessing", () => {
  it("tells a paper's parts", () => {
    expect(guess(papers)).toEqual({ title: "{bibjson.title}", file: "{bibjson.link.0.url}", by: "{bibjson.author.0.name}", year: "{bibjson.year}" });
  });

  it("tells a song's parts", () => {
    expect(guess(songs)).toEqual({ title: "{name}", file: "{audio}", by: "{artist_name}", year: "{releasedate}", thumb: "{image}", license: "{license_ccurl}" });
  });

  it("takes a picture for the file only when there is nothing else, and never its small copy", () => {
    const g = guess(list({ title: "Moon", thumbnail: "https://p.org/s.jpg", url: "https://p.org/l.jpg", landing_url: "https://p.org/1" }));
    expect(g).toMatchObject({ file: "{url}", thumb: "{thumbnail}" });
    expect(guessKind(list({ url: "https://p.org/l.jpg" }), "{url}")).toBe("picture");
  });

  it("leaves out what it can't tell", () => {
    expect(guess(list({ id: "1", note: "x" }))).toEqual({});
    expect(isWhole({ title: "{t}" })).toBe(false);
    expect(isWhole({ title: "{t}", file: "https://a.org/{id}.pdf" })).toBe(true);
  });
});

describe("a recipe", () => {
  it("has every file of a list that came with the work", () => {
    const r = draftOf(sample, papers);
    expect(r.search[0]).toMatchObject({ kinds: { document: "" }, list: "results", item: { title: "{bibjson.title}", inside: "bibjson.link" } });
    expect(r.search[0]!.item.file).toBeUndefined();
    expect(r.files).toEqual({ list: "bibjson.link", item: { url: "{url}" } });
    expect(choicesOf(r)).toEqual(guess(papers));
  });

  it("goes back to one file, also at an address put together by hand", () => {
    const r = withChoices(draftOf(sample, papers), "results", { title: "{bibjson.title}", file: "https://a.org/{id}.pdf" });
    expect(r.files).toBeUndefined();
    expect(r.search[0]!.item).toEqual({ title: "{bibjson.title}", file: "https://a.org/{id}.pdf" });
    expect(exampleOf(papers, "https://a.org/{id}.pdf")).toBe("https://a.org/abc.pdf");
    expect(exampleOf(papers, "{gone}")).toBe("");
  });

  it("keeps what the window doesn't know", () => {
    const r: Recipe = {
      id: "x", name: "X", home: "https://x.org", hosts: ["x.org"], license: "CC0",
      search: [{ kinds: { video: "film" }, url: "https://x.org/?q={query}&t={kind}", list: "r", sort: "n", item: { title: "{t}", files: "https://x.org/{id}/files", size: "{s}" } }],
      files: { list: "files", item: { url: "{u}", name: "{n}" }, skip: [".xml"] },
    };
    // Its files are listed elsewhere: there is no file to choose, and saving changes nothing.
    expect(choicesOf(r)).toEqual({ title: "{t}" });
    expect(withChoices(r, "r", choicesOf(r))).toEqual(r);
    expect(withChoices(r, "r", { title: "{other}" }).search[0]).toMatchObject({ sort: "n", item: { title: "{other}", size: "{s}", files: "https://x.org/{id}/files" } });
    expect(kindsAreFree(r)).toBe(false);
  });

  it("changes one part and nothing beside it", () => {
    const files = { list: "files", item: { url: "{u}", size: "{s}" }, skip: [".xml"] };
    const of = (item: Record<string, string>): Recipe => ({ ...draftOf(sample, papers), search: [{ kinds: { document: "" }, url: "https://api.a.org/?q={query}", list: "r", item }], files });
    for (const item of [
      { title: "{t}", file: "{f}", files: "https://a.org/{id}", license: "{lurl}", licenseName: "{lname}" },
      { title: "{t}", inside: "own", files: "https://a.org/{id}", license: "{lurl}", licenseName: "{lname}" },
    ]) {
      const r = of(item as unknown as Record<string, string>);
      const now = withChoices(r, "r", { ...choicesOf(r), title: "{other}" });
      expect(now).toEqual({ ...r, search: [{ ...r.search[0], item: { ...item, title: "{other}" } }] });
    }
  });

  it("can have other kinds", () => {
    expect(withKinds(draftOf(sample, papers), ["audio", "document"]).search[0]!.kinds).toEqual({ audio: "", document: "" });
  });

  it("of a feed has nothing to choose", () => {
    const feed = { id: "f", name: "F", home: "https://f.org", hosts: ["f.org"], search: [{ kinds: { audio: "" }, url: "https://f.org/rss", local: true, list: "entries", item: { title: "{title}", inside: "files" } }] };
    expect(canMap(feed)).toBe(false);
    expect(canMap(draftOf(sample, papers))).toBe(true);
  });

  it("read from a web page, or searched in the browser, has nothing to choose either", () => {
    const site = { id: "s", name: "S", home: "https://s.org", hosts: ["s.org"] };
    const page = { ...site, search: [{ kinds: { document: "" }, url: "https://s.org/?s={query}", list: "entries", item: { title: "{title}" }, html: { list: "li" } }] };
    const browser = { ...site, search: [{ kinds: { document: "" }, url: "https://s.org/?s={query}", list: "", item: {}, browser: true }] };
    expect([canMap(page), canMap(browser)]).toEqual([false, false]);
    expect([isBrowserOnly(page), isBrowserOnly(browser)]).toEqual([false, true]);
    // Its name and kinds can be changed, and everything else stays.
    expect(withKinds(page, ["audio"]).search[0]).toEqual({ ...page.search[0], kinds: { audio: "" } });
  });
});
