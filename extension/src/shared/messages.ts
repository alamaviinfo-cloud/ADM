/** Messages between content scripts / popup / options and the background (field `kind`). */
import type { ElementSource, MediaItem } from './media';
import type { PageLinks } from './read-links';
import type { BatchKind, DownloadAction, DownloadBrief, SourceBrief, SourceLookReply, StartWhen, VideoPart, VideoStream } from './protocol';
import type { StoredState } from './settings';

export type ConnectionState = 'unknown' | 'connected' | 'app_down' | 'host_missing' | 'error';

export interface ConnectionInfo {
  state: ConnectionState;
  appVersion?: string;
  error?: string;
  errorCode?: string;
  checkedAt?: number;
}

export interface VideoOption {
  id: string;
  label: string;
  detail?: string;
  /** `element` = a source of the hovered <video> itself; `stream` = anything else sniffed in the tab. */
  group: 'element' | 'video' | 'audio' | 'stream';
  /** For app-resolved formats. */
  formatId?: string;
  /** For sniffed streams. */
  stream?: VideoStream;
}

export interface VideoOptionsResult {
  source: 'probe' | 'sniffed';
  /** The page the app read the formats from (the hovered post on a feed); downloads use it. */
  pageUrl?: string;
  title?: string;
  options: VideoOption[];
  notice?: string;
}

/** What the drop can tell before anything is read or probed: only what the tab and the app know. */
export interface Glance {
  /** Streams found in the tab. */
  count: number;
  /** A page the app reads itself (YouTube, Vimeo, ...). */
  site: boolean;
  /** The hovered video's own best source, or the tab's only stream. */
  best?: VideoOption;
  /** The app answers `part`, `subtitles` and `audio`. */
  parts: boolean;
}

/** One thing picked in the popup or with the lasso. */
export interface PickedItem {
  url: string;
  kind: 'image' | 'video' | 'audio' | 'link';
  text?: string;
  /** A stream found in the tab: goes with its headers. */
  mediaKey?: string;
  /** The page's own video, on a site the app reads: best quality. */
  page?: boolean;
  /** Its name, where the address doesn't end in one. */
  filename?: string;
  /** The page that links to it, when that isn't the tab's. */
  from?: string;
}

/** What the popup's grid shows beside the streams. */
export interface PageImage {
  /** The largest version the page names. */
  url: string;
  /** What the page shows now (already loaded: the thumbnail). */
  thumb: string;
  width: number;
  height: number;
  text?: string;
}

export interface PageVideo {
  src?: string;
  poster?: string;
  duration?: number;
  height?: number;
}

export interface PageContent {
  images: PageImage[];
  videos: PageVideo[];
  /** The tab's own links (not its frames'). */
  links?: PageLinks;
}

export type InternalMessage =
  | { kind: 'glance'; pageUrl: string; postUrl?: string; sources?: ElementSource[] }
  /** The state in the app's list of these addresses. */
  | { kind: 'known'; urls: string[] }
  | { kind: 'downloadControl'; id: string; action: DownloadAction }
  /** `tabId`: from the popup; a content script's own tab otherwise. */
  | { kind: 'getPicked'; tabId?: number; items: PickedItem[]; start: StartWhen; zip?: boolean }
  /** Sizes of the pictures picked with the lasso, asked from their servers. */
  | { kind: 'sizes'; urls: string[] }
  /** `from`: the page that led to the file, when the tab shows the file itself. */
  | { kind: 'getFile'; url: string; from?: string; filename?: string }
  /** The PDF this tab shows with a viewer of its own, if any (`ShownFile`). */
  | { kind: 'openFile' }
  /** A link to a PDF was clicked: the tab it opens may ask for it. */
  | { kind: 'pdfClicked'; url: string }
  | { kind: 'pageContent'; tabId: number }
  | { kind: 'lasso'; tabId: number }
  | { kind: 'running' }
  | { kind: 'setSite'; host: string; on: boolean }
  | { kind: 'bypass'; url?: string; ts: number }
  | { kind: 'videoOptions'; pageUrl: string; title: string; sources?: ElementSource[]; postUrl?: string }
  | { kind: 'videoDownload'; pageUrl: string; title: string; option: VideoOption; part?: VideoPart; subtitles?: boolean }
  | { kind: 'popupState'; tabId: number }
  | { kind: 'refreshStatus' }
  | { kind: 'downloadMedia'; tabId: number; key: string }
  /** The popup's Clear: forget the media found on this tab so far (#234). */
  | { kind: 'clearMedia'; tabId: number }
  | { kind: 'collect'; tabId: number; mode: BatchKind; frameId?: number }
  | { kind: 'freeze'; tabId: number }
  /** The popup: whether the tab's site is a source of Discover, and the card that makes it one. */
  | { kind: 'sourceHas'; tabId: number }
  | { kind: 'sourceStart'; tabId: number }
  /** The card, about its own tab. */
  | { kind: 'sourceLook'; searches: string[]; pageOnly?: boolean }
  | { kind: 'sourceShow' }
  | { kind: 'sourceTeach'; link: string; searches: string[] }
  | { kind: 'sourceAdd'; draft: string }
  | { kind: 'setPaused'; paused: boolean }
  | { kind: 'openApp'; page?: 'main' | 'browserIntegration' | 'settings' }
  | { kind: 'syncSettings' }
  | { kind: 'saveSettings'; settings: unknown };

export interface PopupState {
  connection: ConnectionInfo;
  media: MediaItem[];
  state: StoredState;
  tabUrl?: string;
  /** The tab is in a private window. */
  private?: boolean;
}

/** Reply to `running`; `supported` false: an app without the live list. */
export interface RunningResult {
  supported: boolean;
  total: number;
  speed: number;
  downloads: DownloadBrief[];
}

/** Reply to `sourceLook` and `sourceTeach`; `code`: the app's word for why not. */
export type SourceLooked = (SourceLookReply & { ok: true }) | { ok: false; error?: string; code?: string };
export type SourceHas = { source: SourceBrief | null };

/** How the card starts (`globalThis.__admSource`, set right before its script). */
export type SourceCardMode = 'look' | 'teach';

export interface ActionResult {
  ok: boolean;
  error?: string;
  count?: number;
}
