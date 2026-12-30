/** A page's links and what it says about itself. */
export interface PageLink {
  url: string;
  text: string;
  /** The title of the entry the link stands in, for a link that only says "pdf". */
  near?: string;
  /** The `type` attribute. */
  type?: string;
  /** The page asks to save it (`download`). */
  saves?: true;
  /** In the page's menu, header or footer, not in what the page is about. */
  side?: true;
  /** The picture inside the link: a cover. */
  thumb?: string;
}

export interface PageLinks {
  url: string;
  title: string;
  links: PageLink[];
  /** `citation_pdf_url`: the paper this page is about. */
  pdf?: string;
  /** `og:image`: the cover, on a page about a book. */
  image?: string;
  /** `og:type` says book. */
  book?: true;
  /** JSON-LD blocks, as they stand. */
  data: string[];
}

/**
 * Runs inside the page (serialized by executeScript), or on a page the popup fetched: must be
 * self-contained. `base`: that page's address.
 */
export function readLinks(root?: Document, base?: string): PageLinks {
  const doc = root ?? document;
  const from = base ?? document.baseURI;
  const abs = (raw: string | null | undefined): string | undefined => {
    if (!raw) return undefined;
    try {
      const u = new URL(raw, from);
      return /^https?:$/.test(u.protocol) ? u.href.replace(/#.*$/, '') : undefined;
    } catch {
      return undefined;
    }
  };
  const clean = (s: string | null | undefined) => (s ?? '').replace(/\s+/g, ' ').trim().slice(0, 200);
  const meta = (name: string) => clean(doc.querySelector(`meta[name="${name}"], meta[property="${name}"]`)?.getAttribute('content'));
  const main = doc.querySelector('main, [role="main"]');
  const TITLE = 'h1, h2, h3, h4, .title, [class$="-title"], [class*="-title "], [itemprop="name"]';
  const links: PageLink[] = [];
  for (const a of Array.from(doc.querySelectorAll('a[href]')).slice(0, 5000)) {
    const url = abs(a.getAttribute('href'));
    if (!url) continue;
    const img = a.querySelector('img');
    // A whole entry as a link: its title, not its author and numbers too.
    const text = clean(a.querySelector(TITLE)?.textContent) || clean(a.textContent) || clean(a.getAttribute('title')) || clean(a.getAttribute('aria-label')) || clean(img?.getAttribute('alt'));
    const type = clean(a.getAttribute('type'));
    const entry = text.length < 20 ? (a.closest('dt')?.nextElementSibling ?? a.closest('li, tr, article')) : undefined;
    const near = clean(entry?.querySelector(TITLE)?.textContent).replace(/^title:\s*/i, '');
    const thumb = abs(img?.getAttribute('src'));
    links.push({
      url,
      text,
      ...(near && near !== text ? { near } : {}),
      ...(type ? { type } : {}),
      ...(a.hasAttribute('download') ? { saves: true as const } : {}),
      ...(a.closest('nav, footer, aside, [role="navigation"], [role="contentinfo"]') || (main && !main.contains(a)) ? { side: true as const } : {}),
      ...(thumb ? { thumb } : {}),
    });
  }
  const heads = doc.querySelectorAll('h1');
  const named = doc.querySelector('h1 [itemprop="name"], h1[itemprop="name"]');
  const image = abs(meta('og:image'));
  const pdf = abs(meta('citation_pdf_url'));
  return {
    url: root ? from : location.href,
    title: meta('citation_title') || clean(named?.textContent) || (heads.length === 1 ? clean(heads[0]!.textContent) : '') || meta('og:title') || clean(doc.title),
    links,
    ...(pdf ? { pdf } : {}),
    ...(image ? { image } : {}),
    ...(/^books?(?:\.book)?$/i.test(meta('og:type')) ? { book: true as const } : {}),
    data: Array.from(doc.querySelectorAll('script[type="application/ld+json"]'))
      .slice(0, 10)
      .map((s) => s.textContent ?? '')
      .filter((s) => s.length < 200_000),
  };
}
