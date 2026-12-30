/** What the popup's grid lists: the page's own video, the streams heard on the tab, its pictures (pure, tested). */
import { type MediaItem, type StreamFamily, groupStreams, humanSize, postUrl } from '../shared/media';
import type { PageContent, PickedItem } from '../shared/messages';
import { type PageFile, type Work, savedName } from '../shared/page-files';
import { isVideoSite } from '../shared/rules';
import { t } from '../shared/i18n';
import { clock } from '../shared/time';

export type ThingKind = 'video' | 'audio' | 'image' | 'book' | 'file';

export interface Thing {
  id: string;
  kind: ThingKind;
  name: string;
  /** Hovering the name shows it. */
  url: string;
  /** Picture to show; none: an icon stands for it. */
  thumb?: string;
  /** Quality, length, size, as far as they're known. */
  labels: string[];
  size?: number;
  pick: PickedItem;
  family?: StreamFamily;
  /** A book or another file: every format of it. */
  formats?: PageFile[];
}

/** The video this address is about, when the app reads the site itself (its streams aren't listed then). */
export function pageVideo(tabUrl: string | undefined, videoSites: string[]): string | undefined {
  return tabUrl && isVideoSite(tabUrl, videoSites) ? postUrl(tabUrl, tabUrl) : undefined;
}

export function thingsOf(input: {
  media: MediaItem[];
  content: PageContent;
  tabUrl?: string;
  tabTitle?: string;
  videoSites: string[];
  /** The rendition picked in a stream's list, by family; a book's format, by its id. */
  chosen: Map<string, string>;
  works?: Work[];
}): Thing[] {
  const { media, content, tabUrl, videoSites, chosen } = input;
  const out: Thing[] = [];
  const page = pageVideo(tabUrl, videoSites);
  if (page) {
    const v = content.videos.find((x) => x.duration);
    const yt = /(?:^|\.)youtube\.com$/.test(new URL(page).hostname) ? /(?:[?&]v=|\/shorts\/)([\w-]{11})/.exec(page)?.[1] : undefined;
    const thumb = yt ? `https://i.ytimg.com/vi/${yt}/mqdefault.jpg` : v?.poster;
    out.push({
      id: 'page',
      kind: 'video',
      name: input.tabTitle || t('thisVideo'),
      url: page,
      ...(thumb ? { thumb } : {}),
      labels: [t('bestQuality'), v?.duration ? clock(v.duration) : ''].filter(Boolean),
      pick: { url: page, kind: 'video', page: true },
    });
  }
  const families = groupStreams(media);
  for (const f of families) {
    const m = f.ordered.find((x) => x.key === chosen.get(f.key)) ?? f.primary;
    const v = content.videos.find((x) => x.src && f.ordered.some((o) => o.url === x.src)) ?? (families.length === 1 && content.videos.length === 1 ? content.videos[0] : undefined);
    const quality = m.quality || (m.kind === 'hls' ? 'HLS' : m.kind === 'dash' ? 'DASH' : '');
    out.push({
      id: `s:${f.key}`,
      kind: m.kind === 'audio' ? 'audio' : 'video',
      name: m.name,
      url: m.url,
      ...(v?.poster ? { thumb: v.poster } : {}),
      labels: [f.ordered.length > 1 ? '' : quality, v?.duration ? clock(v.duration) : '', humanSize(m.size)].filter(Boolean),
      ...(m.size ? { size: m.size } : {}),
      pick: { url: m.url, kind: m.kind === 'audio' ? 'audio' : 'video', mediaKey: m.key },
      family: f,
    });
  }
  const heard = new Set(media.map((m) => m.url));
  for (const w of input.works ?? []) {
    if (w.files.some((f) => heard.has(f.url))) continue;
    const id = `w:${w.files[0]!.url}`;
    const f = w.files.find((x) => x.url === chosen.get(id)) ?? w.files[0]!;
    out.push({
      id,
      kind: w.group,
      name: w.title,
      url: f.url,
      ...(w.thumb ? { thumb: w.thumb } : {}),
      labels: [f.ext],
      pick: { url: f.url, kind: 'link', text: w.title, filename: savedName(f, w.title), ...(w.from ? { from: w.from } : {}) },
      formats: w.files,
    });
  }
  for (const i of content.images) {
    out.push({
      id: `i:${i.url}`,
      kind: 'image',
      name: i.text || decodeURIComponentSafe(i.url.split(/[?#]/)[0]!.split('/').pop() || i.url),
      url: i.url,
      thumb: i.thumb,
      labels: i.width ? [`${i.width}×${i.height}`] : [],
      pick: { url: i.url, kind: 'image', ...(i.text ? { text: i.text } : {}) },
    });
  }
  return out;
}

function decodeURIComponentSafe(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

/** The picks' total, once every size is known (a sum that leaves some out would mislead). */
export function totalOf(picked: Thing[], sizes: Record<string, number>): number | undefined {
  let sum = 0;
  for (const p of picked) {
    const n = p.size ?? sizes[p.url];
    if (!n) return undefined;
    sum += n;
  }
  return sum || undefined;
}
