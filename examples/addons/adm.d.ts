// What an add-on finds in ADM, for the completion of your editor. Put it beside your main.js and
// begin that file with:  /// <reference path="./adm.d.ts" />
// It isn't part of the add-on: ADM packs only the card, the code, the recipe and the icon.

type AdmKind = "video" | "picture" | "audio" | "document";

/** A file somebody can download. */
interface AdmFile {
  url: string;
  name?: string;
  /** Bytes. */
  size?: number;
  /** Length of a recording. */
  seconds?: number;
  /** Of a picture or a video, in pixels. */
  height?: number;
  /** As `sha256:…`; ADM compares it after the download. */
  checksum?: string;
}

/** Something that was found. */
interface AdmWork {
  /** Yours to choose, no two alike in your add-on, 500 letters at most. */
  id: string | number;
  title: string;
  /** Needed on a page; in `search` it is the kind that was asked for. */
  kind?: AdmKind;
  by?: string;
  year?: string | number;
  note?: string;
  /** Its name or the address of its text. */
  license?: string;
  /** A picture on one of the card's `hosts`. */
  thumb?: string;
  /** Its page, for people. */
  page?: string;
  /** If they are known already; then `files()` isn't called for it. */
  files?: AdmFile[];
}

type AdmState = Record<string, unknown>;

type AdmPart =
  | { type: "heading" | "text"; text: string }
  | { type: "search"; id: string; label: string; state?: AdmState }
  | { type: "choice"; id: string; label: string; options: (string | { id: string; label: string })[]; state?: AdmState }
  | { type: "button"; label: string; state: AdmState }
  | { type: "list" | "grid"; items: (AdmWork | { title: string; note?: string; thumb?: string; state: AdmState })[] }
  | { type: "link"; text: string; url: string };

// What your main.js may export; an editor that checks JavaScript knows them by a comment such as
// `@type {AdmSearch}` before the function. Without `async` they work too.
type AdmSearch = (asked: { kind: AdmKind; words: string; page: number }) => Promise<AdmWork[]>;
type AdmFiles = (work: AdmWork) => Promise<AdmFile[]>;
type AdmScreen = (id: string, now: { state: AdmState }) => Promise<{ parts: AdmPart[] }>;

interface AdmAnswer {
  readonly status: number;
  /** 200 to 299. */
  readonly ok: boolean;
  /** Where it came from after all redirects. */
  readonly url: string;
  /** Names in small letters. */
  readonly headers: Readonly<Record<string, string>>;
  text(): string;
  json(): any;
}

interface AdmElement {
  /** Everything inside it that fits a CSS selector. */
  all(selector: string): AdmElement[];
  one(selector: string): AdmElement | null;
  text(): string;
  attr(name: string): string | null;
}

declare const adm: {
  /** The language of ADM's window, such as "tr". */
  readonly lang: string;
  /** What the user chose, by the ids of the card's `settings`. */
  readonly settings: Readonly<Record<string, string | boolean>>;
  /** Only `https`, and only the card's `hosts` and what is under them. */
  get(url: string, more?: { headers?: Record<string, string> }): Promise<AdmAnswer>;
  post(url: string, more?: { json?: unknown; form?: Record<string, unknown>; headers?: Record<string, string> }): Promise<AdmAnswer>;
  /** Reads a web page. */
  html(page: string): AdmElement;
  /** The whole address of a link on a page. */
  link(address: string, page: string): string | null;
  /** A small box that stays, 1 MB in all. It goes when the add-on is removed. */
  readonly store: {
    get(key: string): Promise<any>;
    set(key: string, value: unknown): Promise<void>;
    remove(key: string): Promise<void>;
  };
  /** Shown under Add-ons › Developer. */
  log(...words: unknown[]): void;
};
