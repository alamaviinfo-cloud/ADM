// A source being written or changed: what is what in a site's answer, and the recipe made of it.
// The recipe's meaning is prism-core's (`hub/recipe.rs`); here it is only put together.

import type { HubField, HubKind, HubListed, HubSample } from "./api";

export const ROLES = ["title", "file", "by", "year", "thumb", "page", "license"] as const;
export type Role = (typeof ROLES)[number];
/** What each part of a work is, as a recipe writes it: `{bibjson.title}` or `https://a.org/{id}.pdf`. */
export type Choices = Partial<Record<Role, string>>;

type Fields = Record<string, string>;
export interface Recipe {
  id: string;
  name: string;
  home: string;
  hosts: string[];
  search: { kinds: Record<string, string>; url: string; list: string; item: Fields; local?: boolean; html?: unknown; browser?: boolean; [more: string]: unknown }[];
  files?: { list: string; item: Fields; [more: string]: unknown };
  [more: string]: unknown;
}

const ENDINGS: Record<HubKind, RegExp> = {
  video: /\.(mp4|m4v|webm|mkv|mov|mpe?g|avi|ogv)$/i,
  audio: /\.(mp3|m4a|ogg|opus|flac|wav)$/i,
  picture: /\.(jpe?g|png|webp|tiff?|gif|svg)$/i,
  document: /\.(pdf|epub|docx|txt|zip|azw3|mobi|fb2|djvu|cbz)$/i,
  program: /\.(dmg|pkg|exe|msi|msix|appimage|deb|rpm|flatpakref|apk)$/i,
};
const pathOf = (url: string) => url.split(/[?#]/)[0]!;
const isLink = (f: HubField) => /^(https?:)?\/\//.test(f.example);
const kindOf = (f: HubField) => (isLink(f) || f.example.startsWith("/") ? (Object.keys(ENDINGS) as HubKind[]).find((k) => ENDINGS[k].test(pathOf(f.example))) : undefined);
/** The field's own name and the ones around it, without the numbers of lists. */
const words = (f: HubField) => f.path.split(".").filter((p) => !/^\d+$/.test(p));

/** The first field that fits the earliest rule; of equals, the one least deep in the answer. */
function pick(fields: HubField[], ...rules: ((f: HubField, own: string, path: string) => boolean)[]): string | undefined {
  const near = [...fields].sort((a, b) => words(a).length - words(b).length);
  for (const rule of rules) {
    const hit = near.find((f) => rule(f, words(f).at(-1) ?? "", f.path));
    if (hit) return `{${hit.path}}`;
  }
  return undefined;
}

/** What is probably what, from the names and the looks of the fields. */
export function guess(list: HubListed): Choices {
  const f = list.fields;
  const file = pick(
    f,
    (x) => !!kindOf(x) && kindOf(x) !== "picture",
    (x, _, path) => isLink(x) && /pdf|epub|download|fulltext|enclosure|audio|video/i.test(path),
    (x, own) => isLink(x) && /^(file|fulltext)?_?url$|^file$/i.test(own),
    (x, own, path) => isLink(x) && /^(url|href|link)$/i.test(own) && /link|file|resource|bitstream/i.test(path),
    (x, _, path) => kindOf(x) === "picture" && !/thumb|cover|icon|avatar|logo|preview/i.test(path),
  );
  const free = f.filter((x) => `{${x.path}}` !== file);
  const out: Choices = {
    title: pick(f, (_, own) => /^(title|display_?title|name|label|caption)$/i.test(own), (_, own) => /title|name/i.test(own)),
    file,
    by: pick(f, (_, own, path) => /author|creator|artist|contributor|photographer/i.test(path) && /^(name|full_?name|display_?name|authors?|author_\w+|creators?|artist(_name)?|photographer)$/i.test(own)),
    year: pick(f, (_, own) => /^(year|date|published|issued)$/i.test(own), (_, own) => /year|release|publi\w*_?date|date_?publi|issued/i.test(own)),
    thumb: pick(free, (x, _, path) => (isLink(x) || kindOf(x) === "picture") && /thumb|cover|preview/i.test(path), (x) => kindOf(x) === "picture"),
    page: pick(free, (x, own) => isLink(x) && !kindOf(x) && /page|html|landing|permalink|web|details/i.test(own), (x, own) => isLink(x) && !kindOf(x) && /^(url|link|href)$/i.test(own)),
    license: pick(f, (x, _, path) => /licen[sc]e/i.test(path) && isLink(x), (_, own, path) => /licen[sc]e|rights/i.test(own) || /licen[sc]e/i.test(path)),
  };
  for (const r of ROLES) if (!out[r]) delete out[r];
  return out;
}

/** The kind the chosen file seems to be; most searches with JSON answers are for papers and books. */
export function guessKind(list: HubListed, file: string | undefined): HubKind {
  const f = list.fields.find((x) => `{${x.path}}` === file);
  return (f && kindOf(f)) ?? "document";
}

/** What a choice gives for the shown example, or nothing. */
export function exampleOf(list: HubListed, choice: string | undefined): string {
  if (!choice) return "";
  let whole = true;
  const text = choice.replace(/\{([^}]*)\}/g, (_, path: string) => {
    const f = list.fields.find((x) => x.path === path);
    whole &&= !!f;
    return f?.example ?? "";
  });
  return whole ? text : "";
}

/** Whether these make a source: a work without a title or a file isn't shown. */
export const isWhole = (c: Choices) => !!c.title?.includes("{") && !!c.file?.includes("{");

/** Puts the choices into a recipe. Only what was chosen differently changes; the rest, also what
 *  this window doesn't know, stays as it is. */
export function withChoices(recipe: Recipe, list: string, choices: Choices): Recipe {
  const [search, ...others] = recipe.search;
  if (!search) return recipe;
  const before = choicesOf(recipe);
  const changed = (r: Role) => (before[r] ?? "") !== (choices[r] ?? "");
  const item = { ...search.item };
  const put = (field: string, value: string | undefined) => {
    if (value) item[field] = value;
    else delete item[field];
  };
  for (const r of ["title", "by", "year", "thumb", "page"] as const) if (changed(r)) put(r, choices[r]);
  if (changed("license")) {
    put("license", choices.license);
    put("licenseName", choices.license);
  }
  let files = recipe.files;
  if (changed("file")) {
    const inside = item.inside;
    for (const f of ["file", "inside", "files"]) delete item[f];
    // `{links.0.url}`: every file of the list belongs to the work, not only the first.
    const many = /^\{(.+)\.0\.([^{}]+)\}$/.exec(choices.file ?? "");
    if (many) {
      const same = inside === many[1] ? files : undefined;
      item.inside = many[1]!;
      files = { ...same, list: many[1]!, item: { ...same?.item, url: `{${many[2]}}` } };
    } else {
      put("file", choices.file);
      files = undefined;
    }
  }
  const { files: _files, ...rest } = recipe;
  return { ...rest, search: [{ ...search, list, item }, ...others], ...(files ? { files } : {}) };
}

/** The choices a recipe was made of. */
export function choicesOf(recipe: Recipe): Choices {
  const item = recipe.search[0]?.item ?? {};
  const url = /^\{([^{}]+)\}$/.exec(recipe.files?.item.url ?? "")?.[1];
  const file = item.inside && url ? `{${item.inside}.0.${url}}` : item.file;
  const all: Choices = { title: item.title, file, by: item.by, year: item.year, thumb: item.thumb, page: item.page, license: item.license || item.licenseName };
  for (const r of ROLES) if (!all[r]) delete all[r];
  return all;
}

export const kindsOf = (r: Recipe) => [...new Set(r.search.flatMap((s) => Object.keys(s.kinds)))] as HubKind[];

/** Another set of kinds, when the site isn't asked for each by a word of its own. */
export function withKinds(recipe: Recipe, kinds: HubKind[]): Recipe {
  return { ...recipe, search: recipe.search.map((s) => ({ ...s, kinds: Object.fromEntries(kinds.map((k) => [k, s.kinds[k] ?? ""])) })) };
}
export const kindsAreFree = (r: Recipe) => r.search.length === 1 && !r.search[0]!.url.includes("{kind}");

/** Its search opens in the browser; nothing is read here. */
export const isBrowserOnly = (r: Recipe) => r.search.every((s) => s.browser);

/** A feed or a web page is read by the app itself; only a search with JSON answers has something to choose. */
export const canMap = (r: Recipe) => r.search.length === 1 && !r.search[0]!.html && !r.search[0]!.browser && !r.search[0]!.local && !(r.search[0]!.list === "entries" && r.search[0]!.item.inside === "files");

/** The first draft for a search nobody described yet. */
export function draftOf(sample: HubSample, list: HubListed): Recipe {
  const choices = guess(list);
  const blank: Recipe = {
    id: sample.id,
    name: sample.name,
    home: sample.home,
    hosts: [sample.host],
    search: [{ kinds: { [guessKind(list, choices.file)]: "" }, url: sample.url, list: list.path, item: {} }],
  };
  return withChoices(blank, list.path, choices);
}
