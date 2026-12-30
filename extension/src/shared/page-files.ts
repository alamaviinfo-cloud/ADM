/** The books and other files a page offers, from its links alone (pure, tested). Nothing is fetched. */
import type { PageLink, PageLinks } from './read-links';

export type FileGroup = 'book' | 'file';

export interface PageFile {
  url: string;
  name: string;
  /** Upper case: `PDF`. */
  ext: string;
  group: FileGroup;
  text: string;
  near?: string;
}

/** One book in all its formats, or one other file. */
export interface Work {
  title: string;
  group: FileGroup;
  files: PageFile[];
  /** Only linked from the page's menu, header or footer. */
  side?: true;
  thumb?: string;
  /** An article, not a book. */
  paper?: true;
  /** The page it was found on, when that isn't the open one. */
  from?: string;
}

const BOOKS = new Set('PDF EPUB MOBI AZW AZW3 DJVU FB2 CBZ CBR'.split(' '));
const FILES = new Set(
  ('DOC DOCX ODT RTF TXT XLS XLSX ODS CSV TSV JSON PPT PPTX PPS PPSX ODP ' +
    'ZIP 7Z RAR TAR GZ TGZ BZ2 XZ ZST ISO IMG DMG PKG EXE MSI MSIX APK DEB RPM APPIMAGE TORRENT ' +
    'SRT VTT ASS TTF OTF MP3 M4A M4B FLAC OGG OPUS WAV MP4 MKV WEBM MOV AVI').split(' '),
);
const SAME: Record<string, string> = { EPUB3: 'EPUB', KF8: 'AZW3', DJV: 'DJVU' };
const TYPES: Record<string, string> = {
  'application/pdf': 'PDF',
  'application/epub+zip': 'EPUB',
  'application/x-mobipocket-ebook': 'MOBI',
  'application/vnd.amazon.ebook': 'AZW',
  'image/vnd.djvu': 'DJVU',
};
/** Pages that pass a file on to another service, or show it: not the file. */
const NOT_THE_FILE = /\/(?:send|share|sharer|intent)\//i;
/** A page *about* a file in a wiki: `/wiki/File:Map.pdf`. */
const WIKI_PAGE = /\/[^/:]+:[^/]+$/;
const SCRIPT = /\.(?:php|aspx?|ashx|jsp|cgi|do)$/i;

const known = (ext: string): string | undefined => {
  const e = SAME[ext.toUpperCase()] ?? ext.toUpperCase();
  return BOOKS.has(e) || FILES.has(e) ? e : undefined;
};

/** `book.epub3.images` (Gutenberg) → [`book`, `EPUB`]. */
function split(name: string): [string, string] | undefined {
  const last = /^(.+)\.([a-z0-9]{2,8})$/i.exec(name.replace(/\.(?:no)?images$/i, '').replace(/\.kepub\.epub$/i, '.epub'));
  const ext = last && known(last[2]!);
  return ext ? [last[1]!, ext] : undefined;
}

const decoded = (s: string): string => {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
};

export function fileOf(link: PageLink): PageFile | undefined {
  let u: URL;
  try {
    u = new URL(link.url);
  } catch {
    return undefined;
  }
  if (NOT_THE_FILE.test(u.pathname) || WIKI_PAGE.test(u.pathname) || /^text\/html/i.test(link.type ?? '')) return undefined;
  // GitHub shows a file on a page at `/blob/`; `/raw/` is the file.
  if (u.hostname === 'github.com') u.pathname = u.pathname.replace(/^(\/[^/]+\/[^/]+)\/blob\//, '$1/raw/');
  const last = decoded(u.pathname.split('/').pop() ?? '');
  let parts = split(last);
  if (!parts && SCRIPT.test(last)) {
    for (const v of u.searchParams.values()) parts ??= split(v.split('/').pop() ?? '');
  }
  if (!parts) {
    const ext = TYPES[(link.type ?? '').toLowerCase()] ?? (/\/pdf\/[^/]+$/i.test(u.pathname) && /\bpdf\b/i.test(link.text) ? 'PDF' : undefined);
    if (ext && last) parts = [last, ext];
  }
  if (!parts) return undefined;
  const [stem, ext] = parts;
  return { url: u.href, name: `${stem}.${ext.toLowerCase()}`, ext, group: BOOKS.has(ext) ? 'book' : 'file', text: link.text, ...(link.near ? { near: link.near } : {}) };
}

const stemOf = (f: PageFile): string => f.name.slice(0, f.name.lastIndexOf('.'));
/** Words that say how a file comes, not what it is. */
const plain = (s: string): string => s.replace(/\b(?:pdf|e?pub\d?|mobi|azw\d?|kindle|djvu|fb2|download|view|open|file|format|full|text|indir|[kmg]i?b)\b|[\d\W_]/giu, '');
const says = (s: string): boolean => plain(s).length > 2 || /[^\x00-\x7f]{3}/.test(s);

export function works(page: PageLinks): Work[] {
  const out = new Map<string, Work>();
  const seen = new Set<string>();
  /** Which works each link text stands for: one that stands for several ("Download") names none. */
  const texts = new Map<string, Set<string>>();
  for (const l of page.links) {
    const f = fileOf(l);
    if (!f) continue;
    const key = f.group === 'book' ? stemOf(f).toLowerCase() : f.url;
    if (l.text) texts.set(l.text, (texts.get(l.text) ?? new Set()).add(key));
    const w = out.get(key) ?? { title: '', group: f.group, files: [], side: true as const };
    if (!l.side) delete w.side;
    if (l.thumb) w.thumb ??= l.thumb;
    if (seen.has(f.url)) {
      const old = w.files.find((x) => x.url === f.url);
      if (old && !says(old.text)) old.text = f.text;
    } else w.files.push(f);
    seen.add(f.url);
    out.set(key, w);
  }
  const books = [...out.values()].filter((w) => w.group === 'book' && !w.side);
  for (const [key, w] of out) {
    if (w === books[0] && books.length === 1 && page.title) w.title = page.title;
    else {
      const named = w.files.map((f) => f.text).filter((s) => says(s) && texts.get(s)?.size === 1);
      w.title = named.sort((a, b) => b.length - a.length)[0] ?? w.files.find((f) => f.near && says(f.near))?.near ?? (w.group === 'book' ? stemOf(w.files[0]!).replace(/[_-]+/g, ' ').trim() || key : w.files[0]!.name);
    }
  }
  return [...out.values()];
}

/** What tells a book's formats apart: `EPUB`, or the link's words where two are alike. */
export function formatLabel(f: PageFile, all: PageFile[]): string {
  if (all.filter((x) => x.ext === f.ext).length < 2) return f.ext;
  const n = all.filter((x) => x.ext === f.ext).indexOf(f) + 1;
  return f.text && all.filter((x) => x.text === f.text).length === 1 ? `${f.ext} · ${f.text.slice(0, 60)}` : `${f.ext} ${n}`;
}

/** The name to save under: the book's own title where the file is only called by a number. */
export function savedName(f: PageFile, title: string): string {
  if (f.group !== 'book' || /\p{L}{2}/u.test(stemOf(f))) return f.name;
  const t = title.replace(/[\\/:*?"<>|\x00-\x1f]+/g, ' ').replace(/\s+/g, ' ').trim().slice(0, 120).trim();
  return t ? `${t}.${f.ext.toLowerCase()}` : f.name;
}

/** The files JSON-LD names for the book or paper the page is about. */
function declared(page: PageLinks): PageFile[] {
  const out: PageFile[] = [];
  const walk = (v: unknown, inWork: boolean, depth: number): void => {
    if (!v || typeof v !== 'object' || depth > 8) return;
    if (Array.isArray(v)) return v.forEach((x) => walk(x, inWork, depth + 1));
    const o = v as Record<string, unknown>;
    const work = inWork || [o['@type']].flat().some((x) => /^(?:Book|ScholarlyArticle|DigitalDocument|Thesis|Report)$/.test(String(x)));
    if (work && typeof o.contentUrl === 'string') {
      const f = fileOf({ url: o.contentUrl, text: '', type: String(o.encodingFormat ?? '') });
      if (f?.group === 'book' && !out.some((x) => x.url === f.url)) out.push(f);
    }
    for (const x of Object.values(o)) walk(x, work, depth + 1);
  };
  for (const d of page.data) {
    try {
      walk(JSON.parse(d), false, 0);
    } catch {
      /* not JSON after all */
    }
  }
  return out;
}

/** The book the page is about; undefined when it only mentions files. */
export function subject(page: PageLinks): Work | undefined {
  const all = works(page).filter((w) => w.group === 'book' && !w.side);
  const as = (files: PageFile[]): Work => {
    const stems = new Set(files.map((f) => stemOf(f).toLowerCase()));
    const more = all.filter((w) => stems.has(stemOf(w.files[0]!).toLowerCase())).flatMap((w) => w.files);
    return { title: page.title || files[0]!.name, group: 'book', files: [...files, ...more.filter((f) => !files.some((x) => x.url === f.url))].slice(0, 20), ...(page.image ? { thumb: page.image } : {}) };
  };
  const named = declared(page);
  // More than one: a list of books, each with its own file.
  if (named.length && new Set(named.map(stemOf)).size === 1) return as(named);
  const paper = page.pdf && fileOf({ url: page.pdf, text: 'PDF', type: 'application/pdf' });
  if (paper) return { ...as([paper]), ...(page.book ? {} : { paper: true as const }) };
  // The book before its variants (`book_bw.pdf`).
  const files = [...all].sort((a, b) => stemOf(a.files[0]!).length - stemOf(b.files[0]!).length).flatMap((w) => w.files);
  if (page.book && files.length) return as(files);
  // `book.pdf` and `book_bw.pdf` are the same book.
  const stems = all.map((w) => stemOf(w.files[0]!).toLowerCase()).sort((a, b) => a.length - b.length);
  if (!files.length || !stems.every((s) => s === stems[0] || /^[-_. ]/.test(s.slice(stems[0]!.length)) && s.startsWith(stems[0]!))) return undefined;
  // A PDF in a line of text is mentioned; a button, a cover or an e-book format is offered.
  const offered = page.links.some((l) => !l.side && (l.thumb || l.saves) && files.some((f) => f.url === l.url));
  return offered || files.some((f) => f.ext !== 'PDF') ? as(files) : undefined;
}

/** What the page offers, for the list: the book it is about first and whole, then the rest. */
export function offers(page: PageLinks): Work[] {
  const own = subject(page);
  const has = new Set(own?.files.map((f) => f.url));
  const rest = works(page).filter((w) => !w.side && !w.files.some((f) => has.has(f.url)));
  return own ? [own, ...rest] : rest;
}

export interface Deeper {
  url: string;
  title: string;
  thumb?: string;
}

export const DEEPER_MAX = 60;
/** Lists, accounts and the site's own papers: no book is there. */
const NOT_A_WORK = /\/(?:category|categories|tags?|authors?|page|search|feed|log-?in|log-?out|sign-?(?:in|up|out)|register|account|cart|checkout|wp-(?:admin|login|json|content)|privacy|terms|contact|about|help|donate|cdn-cgi)(?:[/.?-]|$)/i;

/** The same site, its subdomains too. */
export function sameSite(a: string, b: string): boolean {
  const [x, y] = [new URL(a).hostname, new URL(b).hostname].map((h) => h.replace(/^www\./, '')) as [string, string];
  if (x === y || x.endsWith(`.${y}`) || y.endsWith(`.${x}`)) return true;
  const [p, q] = [x.split('.').slice(-2), y.split('.').slice(-2)];
  // `co.uk` is no site.
  return p.join('.') === q.join('.') && p[0]!.length > 3;
}

/** The pages behind this page's links that may each hold a book, in the page's order. */
export function deeper(page: PageLinks): Deeper[] {
  const out = new Map<string, Deeper>();
  const here = page.url.replace(/[?#].*$/, '');
  for (const l of page.links) {
    if (l.side || fileOf(l) || !sameSite(l.url, page.url)) continue;
    const u = new URL(l.url);
    if (l.url.replace(/[?#].*$/, '') === here || u.pathname === '/' || NOT_A_WORK.test(u.pathname)) continue;
    if (/\.(?:jpe?g|png|gif|webp|svg|css|js|xml|rss)$/i.test(u.pathname)) continue;
    const old = out.get(l.url);
    if (!old) out.set(l.url, { url: l.url, title: l.text, ...(l.thumb ? { thumb: l.thumb } : {}) });
    else {
      if (l.text.length > old.title.length) old.title = l.text;
      if (l.thumb) old.thumb ??= l.thumb;
    }
  }
  return [...out.values()].slice(0, DEEPER_MAX);
}

/** The books of a page behind a link; one alone goes by the link's own title and cover. */
export function worksBehind(link: Deeper, page: PageLinks): Work[] {
  const own = subject(page);
  const books = own ? [own] : works(page).filter((w) => w.group === 'book' && !w.side);
  return books.map((w) => ({
    ...w,
    from: page.url,
    ...(books.length === 1 ? { title: link.title || w.title, ...(link.thumb ? { thumb: link.thumb } : {}) } : {}),
  }));
}
