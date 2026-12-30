// "Discover": what was looked for in the open archives, kept while other views are open.

import { create } from "zustand";
import { api, type HubFile, type HubFound, type HubKind, type HubLicense, type HubSource, type HubSystem, type HubTopic } from "./api";
import { IS_MAC, IS_WINDOWS } from "./platform";

/** `broken`: an add-on that didn't work. */
export type SourceState = "looking" | "done" | "busy" | "silent" | "broken";

interface HubState {
  sources: HubSource[];
  query: string;
  /** The words and the kind the results below are for. */
  asked: string;
  kind: HubKind;
  /** The computer programs are looked for; this one, until another is chosen. */
  system: HubSystem;
  results: Record<string, HubFound[]>;
  state: Record<string, SourceState>;
  /** The last page asked of each source, and whether it may have another. */
  page: Record<string, number>;
  more: Record<string, boolean>;
  commercial: boolean;
  panel: { work: HubFound } | "sources" | "topics" | "follow" | null;
  topics: HubTopic[];
}

export const useHub = create<HubState>(() => ({ sources: [], query: "", asked: "", kind: "video", system: IS_MAC ? "mac" : IS_WINDOWS ? "windows" : "linux", results: {}, state: {}, page: {}, more: {}, commercial: false, panel: null, topics: [] }));

const set = useHub.setState;
// Answers to words asked before the current ones are dropped.
let turn = 0;

export async function loadSources() {
  const sources = await api.hubSources();
  set({ sources });
  return sources;
}

/** Whether a source has this kind at all, on or off; of programs, whether for this system. */
export const has = (s: HubSource, kind: HubKind, system: HubSystem) => s.kinds.includes(kind) && (kind !== "program" || s.systems.includes(system));
const askable = (sources: HubSource[], kind: HubKind) => sources.filter((s) => s.on && !s.browser && has(s, kind, useHub.getState().system));

/** The sites that are searched in the browser, and only when that is clicked. */
export const inBrowser = (sources: HubSource[], kind: HubKind, system: HubSystem) => sources.filter((s) => s.on && !!s.browser && has(s, kind, system));
export const browserSearch = (s: HubSource, words: string) => s.browser!.replace("{query}", () => encodeURIComponent(words));

async function ask(id: string, page: number, mine: number) {
  const { asked, kind, system, sources } = useHub.getState();
  const from = sources.find((s) => s.id === id);
  const webPage = !!from?.page;
  set((s) => ({ state: { ...s.state, [id]: "looking" } }));
  let found: HubFound[] = [];
  let state: SourceState = "done";
  try {
    found = await (kind === "program" ? api.hubSearch(id, kind, asked, page, system) : api.hubSearch(id, kind, asked, page));
  } catch (e) {
    state = String(e).includes("source-busy") ? "busy" : String(e).includes("addon-") ? "broken" : "silent";
  }
  if (mine !== turn) return;
  set((s) => {
    const old = page > 1 ? (s.results[id] ?? []) : [];
    const seen = new Set(old.map(workKey));
    const fresh = found.filter((f) => !seen.has(workKey(f)));
    return {
      state: { ...s.state, [id]: state },
      results: { ...s.results, [id]: [...old, ...fresh] },
      page: { ...s.page, [id]: state === "done" ? page : (s.page[id] ?? 0) },
      // A page with nothing new is the last one; a full page may have another behind it. How many a
      // web page shows is up to its site, and to an add-on what it gives.
      more: { ...s.more, [id]: state === "done" ? fresh.length >= (webPage || from?.addon ? 1 : 15) : (s.more[id] ?? false) },
    };
  });
  // It may have been found changed just now.
  if (webPage && state === "done" && page === 1) void loadSources();
}

/** Asks every source that is on, each on its own. */
export async function search(query = useHub.getState().query, kind = useHub.getState().kind) {
  const mine = ++turn;
  const asked = query.trim();
  set({ query, asked, kind, results: {}, state: {}, page: {}, more: {}, panel: null });
  if (!asked) return;
  const sources = useHub.getState().sources.length ? useHub.getState().sources : await loadSources();
  if (mine !== turn) return;
  await Promise.all(askable(sources, kind).map((s) => ask(s.id, 1, mine)));
}

/** Where a topic of this kind is looked for. */
export const topicSources = (sources: HubSource[], kind: HubKind) => sources.filter((s) => s.on && !s.browser && s.kinds.includes(kind));

/** The words as a topic keeps them (prism-core `plain_words`), whatever their case. */
const folded = (words: string) =>
  words
    .replace(/[()[\]{}":\\^~*?!+&|/<>=;,]/g, " ")
    .split(/\s+/)
    .map((w) => w.replace(/^-+/, "").toLowerCase())
    .filter(Boolean)
    .join(" ");
/** The followed topic that is this search. */
export const topicOf = (topics: HubTopic[], words: string, kind: HubKind) => topics.find((x) => x.kind === kind && folded(x.words) === folded(words));

/** Looks for programs for another computer. */
export function searchFor(system: HubSystem) {
  set({ system });
  return search(useHub.getState().asked, "program");
}

/** The next page of every source that has one. */
export async function showMore() {
  const { more, page, state } = useHub.getState();
  await Promise.all(Object.keys(more).filter((id) => more[id] && state[id] !== "looking").map((id) => ask(id, (page[id] ?? 0) + 1, turn)));
}

/** Asks a source again that was busy or didn't answer. */
export const askAgain = (id: string) => ask(id, (useHub.getState().page[id] ?? 0) + 1, turn);

export async function switchSource(id: string, on: boolean) {
  await api.hubSetSource(id, on);
  await loadSources();
  const { asked, kind, sources, page } = useHub.getState();
  if (!asked) return;
  if (!on) set((s) => ({ results: { ...s.results, [id]: [] }, state: without(s.state, id), page: without(s.page, id), more: without(s.more, id) }));
  else if (!page[id] && askable(sources, kind).some((s) => s.id === id)) await ask(id, 1, turn);
}

function without<T>(o: Record<string, T>, id: string): Record<string, T> {
  const { [id]: _, ...rest } = o;
  return rest;
}

export const workKey = (f: HubFound) => `${f.source} ${f.id || f.files || f.file}`;

/** One from each source in turn, so no source fills the first screen alone; or `run` from each. */
export function interleave(order: string[], results: Record<string, HubFound[]>, run = 1): HubFound[] {
  const lists = order.map((id) => results[id] ?? []);
  const longest = Math.max(0, ...lists.map((l) => l.length));
  const out: HubFound[] = [];
  for (let i = 0; i < longest; i += run) for (const l of lists) out.push(...l.slice(i, i + run));
  return out;
}

/** A page of a catalog. */
const PAGE = 24;

/** Of programs, a catalog's page comes whole and first: it has the files of each, while a project
    found by its name often has none. */
export function inOrder(sources: HubSource[], kind: HubKind, results: Record<string, HubFound[]>): HubFound[] {
  const ids = (l: HubSource[]) => l.map((s) => s.id);
  if (kind !== "program") return interleave(ids(sources), results);
  const catalog = (s: HubSource) => s.systems.length === 1;
  return interleave(ids([...sources.filter(catalog), ...sources.filter((s) => !catalog(s))]), results, PAGE);
}

export type Term = { text: "commercial" | "changes" | "credit"; ok: boolean };

/** What a licence says, as answers to three questions. Empty: it says nothing. */
export function terms(l: HubLicense | null | undefined): Term[] {
  if (!l || l.commercial == null) return [];
  return [
    { text: "commercial", ok: l.commercial },
    { text: "changes", ok: l.changes === true },
    ...(l.credit ? [{ text: "credit" as const, ok: true }] : []),
  ];
}

/** The line most licences ask for beside the work. */
export function creditLine(f: HubFound): string {
  return [[f.title, f.by].filter(Boolean).join(" — "), f.license?.name, f.page].filter(Boolean).join(", ");
}

/** Whether this work is in the list already: by its file, or by the page it came from. */
export const isTaken = (f: HubFound, taken: Set<string>) => (!!f.file && taken.has(f.file)) || (!!f.files && !!f.page && taken.has(f.page)) || !!f.own?.some((x) => taken.has(x.url));

const PLAYS: Partial<Record<HubKind, string[]>> = { video: ["mp4", "m4v", "mov", "webm"], audio: ["mp3", "m4a", "aac", "wav", "ogg", "opus", "flac"] };
const extension = (name: string) => name.toLowerCase().match(/\.([a-z0-9]+)$/)?.[1] ?? "";
/** A name without its ending and the marks of a smaller copy. */
const thing = (name: string) => name.toLowerCase().replace(/\.[a-z0-9]+$/, "").replace(/(_512kb|_64kb|_vbr|_edit|\.ia|~\w+)+$/, "");

/** The names of systems and processors are the same in every language. */
export const SYSTEMS: Record<HubSystem, string> = { mac: "macOS", windows: "Windows", linux: "Linux", android: "Android" };
export function archName(f: HubFile): string {
  if (f.system === "mac") return { arm64: "Apple silicon", x64: "Intel", universal: "Universal" }[f.arch ?? ""] ?? "";
  return { arm64: "ARM64", x64: "x64", x86: "x86", arm: "ARM", universal: "Universal" }[f.arch ?? ""] ?? "";
}
/** What a program's file runs on, as far as it says: "Windows · ARM64". */
export const runsOn = (f: HubFile) => [SYSTEMS[f.system as HubSystem], archName(f)].filter(Boolean).join(" · ");

/** What to play before downloading: the lightest copy of the ticked file that a player here can
 *  open. A site that tells no sizes lists the largest first. */
export function previewFile(files: HubFile[], kind: HubKind): HubFile | undefined {
  const plays = PLAYS[kind];
  const best = files.find((f) => f.best);
  if (!plays || !best) return undefined;
  const same = files.filter((f) => thing(f.name) === thing(best.name) && plays.includes(extension(f.name)));
  const sort = plays.find((e) => same.some((f) => extension(f.name) === e));
  const copies = same.filter((f) => extension(f.name) === sort);
  return copies.every((f) => f.size) ? [...copies].sort((a, b) => a.size! - b.size!)[0] : copies[copies.length - 1];
}
