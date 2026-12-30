import type { PageContent } from './messages';

/**
 * The page's pictures, each at the largest version it names, and its videos. Runs inside the page
 * (serialized by executeScript): must be self-contained. `only`: these pictures, small ones too
 * (the lasso).
 */
export function readPage(only?: HTMLImageElement[]): PageContent {
  const abs = (raw: string | null | undefined): string | undefined => {
    if (!raw) return undefined;
    try {
      const u = new URL(raw, document.baseURI);
      return /^https?:$/.test(u.protocol) ? u.href.replace(/#.*$/, '') : undefined;
    } catch {
      return undefined;
    }
  };
  const imageExt = /\.(jpe?g|png|gif|webp|avif|bmp|tiff?|heic)$/i;
  const images: PageContent['images'] = [];
  const seen = new Set<string>();
  for (const img of only ?? document.querySelectorAll('img')) {
    const shown = abs(img.currentSrc || img.src);
    if (!shown) continue;
    const box = img.getBoundingClientRect();
    const w = img.naturalWidth || box.width;
    const h = img.naturalHeight || box.height;
    // Icons, avatars and tracking pixels aren't what anyone comes for.
    if (!only && (w < 160 || h < 120)) continue;
    let best = shown;
    let bestW = w;
    const consider = (set: string | null) => {
      for (const part of (set ?? '').split(/,\s+/)) {
        const [u, d] = part.trim().split(/\s+/);
        const width = d?.endsWith('w') ? parseFloat(d) : d?.endsWith('x') ? parseFloat(d) * (img.width || w) : 0;
        const a = abs(u);
        if (a && width > bestW) {
          best = a;
          bestW = width;
        }
      }
    };
    consider(img.getAttribute('srcset'));
    img.closest('picture')?.querySelectorAll('source').forEach((s) => consider(s.getAttribute('srcset')));
    // A thumbnail that links to the picture itself: that one.
    const link = img.closest('a');
    const linked = link && imageExt.test(link.pathname) ? abs(link.href) : undefined;
    const url = linked ?? best;
    if (seen.has(url)) continue;
    seen.add(url);
    const known = !linked;
    const text = (img.alt || '').replace(/\s+/g, ' ').trim().slice(0, 120);
    images.push({
      url,
      thumb: shown,
      width: known ? Math.round(bestW) : 0,
      height: known ? Math.round((bestW * h) / w) : 0,
      ...(text ? { text } : {}),
    });
    if (images.length >= 300) break;
  }
  const videos: PageContent['videos'] = [];
  for (const v of only ? [] : document.querySelectorAll('video')) {
    const src = abs(v.currentSrc || v.src);
    const poster = abs(v.poster);
    videos.push({
      ...(src ? { src } : {}),
      ...(poster ? { poster } : {}),
      ...(Number.isFinite(v.duration) && v.duration > 0 ? { duration: v.duration } : {}),
      ...(v.videoHeight ? { height: v.videoHeight } : {}),
    });
  }
  return { images, videos };
}
