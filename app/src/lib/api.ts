// Typed bridge to the Rust side. When the UI runs outside Tauri (plain browser
// during development, design reviews, marketing screenshots) calls are served by
// an in-memory demo backend instead.

import type { MediaFile, MediaJob, MediaRequest, ShrinkPlan, ToolsRequest } from "./media";
import type {
  BatchInfo,
  Bootstrap,
  CaptureInfo,
  Category,
  CoreEvent,
  DownloadItem,
  ExtractOutcome,
  GrabberConfig,
  GrabberProject,
  ItemDetails,
  PostAction,
  Queue,
  Settings,
  Statistics,
  SniffedStream,
  SpeechJob,
  StartMode,
  VideoCapture,
  ZipFile,
  VideoSection,
} from "./types";
import type { VideoChapter } from "./videoPart";
import { demoBackend } from "./demoHost";

export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

type InvokeFn = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

let invokeImpl: InvokeFn | null = null;

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!invokeImpl) {
    if (inTauri) {
      const core = await import("@tauri-apps/api/core");
      invokeImpl = core.invoke as InvokeFn;
    } else {
      const mock = await demoBackend();
      invokeImpl = mock.invoke as InvokeFn;
    }
  }
  return invokeImpl<T>(cmd, args);
}

/** Subscribe to core events. Returns an unsubscribe function. */
export async function onCoreEvent(handler: (e: CoreEvent) => void): Promise<() => void> {
  if (inTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<CoreEvent>("core", (e) => handler(e.payload));
  }
  const mock = await demoBackend();
  return mock.subscribe(handler);
}

/** Subscribe to a named app event emitted by the shell (e.g. `update-progress`). */
export async function onAppEvent<T>(name: string, handler: (payload: T) => void): Promise<() => void> {
  if (inTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<T>(name, (e) => handler(e.payload));
  }
  const mock = await demoBackend();
  return mock.subscribeApp(name, handler as (p: unknown) => void);
}

export interface CaptureDecision {
  id: string;
  fileName?: string;
  saveDir?: string;
  category?: string;
  description?: string;
  mode: StartMode;
  username?: string;
  password?: string;
  rememberDir?: boolean;
  conflict?: "rename" | "overwrite";
  /** "Open when finished", only when the user changed it (#391). */
  openWhenFinished?: boolean;
}

export interface ItemPatch {
  fileName?: string;
  saveDir?: string;
  description?: string;
  category?: string;
  queueId?: string | null;
  url?: string;
  connections?: number;
  speedLimit?: number;
  checksum?: string | null;
  username?: string;
  password?: string;
}

export interface VideoDecision {
  captureId: string;
  pageUrl: string;
  choice: VideoChoice;
  options: VideoOutputOptions;
  saveDir?: string;
  title?: string;
  thumbnail?: string;
  duration?: number;
  /** Playlist entries to download (each with its title and 1-based position). */
  entries: VideoEntry[];
  mode: StartMode;
  /** Playlists: one video after another (the "One at a time" queue). */
  oneAtATime?: boolean;
  /** Playlists: in a folder named after the playlist (#375); unset = as Settings › Video says. */
  playlistFolder?: boolean;
  /** A single video: only this part of it. */
  section?: VideoSection;
  /** A single video: the name typed in the window (the format adds the extension). */
  fileName?: string;
  /** When a file of that name is already in the folder: keep both (default) or replace it. */
  conflict?: "rename" | "overwrite";
  /** A single video: "Open when finished", only when the user changed it (#391). */
  openWhenFinished?: boolean;
}

export interface VideoEntry {
  url: string;
  title?: string | null;
  index?: number;
}

export interface TorrentMeta {
  infoHash: string;
  name: string;
  totalSize: number;
  files: { index: number; path: string; size: number }[];
}

export type TorrentSource = { type: "url"; value: string } | { type: "file"; value: string };

/** A model (or dataset) on Hugging Face and its files (#29). */
export type HfKind = "model" | "dataset";
export interface HfFile {
  path: string;
  size: number;
  sha256?: string | null;
}
export interface HfVariant {
  label: string;
  files: string[];
  size: number;
}
export interface HfRepo {
  kind: HfKind;
  id: string;
  sha: string;
  revision: string;
  gated: boolean;
  private: boolean;
  downloads?: number | null;
  likes?: number | null;
  pipelineTag?: string | null;
  library?: string | null;
  gguf: boolean;
  files: HfFile[];
  path?: string | null;
  pageUrl: string;
  folder: string;
  suggestion: { variants: HfVariant[]; variant?: string | null; extras: string[]; files: string[] };
}
export interface HfHit {
  id: string;
  downloads?: number | null;
  likes?: number | null;
  pipelineTag?: string | null;
  gguf: boolean;
  gated: boolean;
}
export interface HfContext {
  endpoint: string;
  token?: "settings" | "environment" | "login" | null;
  folder: string;
  lmStudio?: string | null;
}
export interface HfPresent {
  onDisk: string[];
  listed: string[];
}

export const api = {
  bootstrap: () => invoke<Bootstrap>("bootstrap"),
  updateSettings: (patch: unknown) => invoke<Settings>("update_settings", { patch }),
  toggleSpeedLimiter: () => invoke<boolean>("toggle_speed_limiter"),

  addUrl: (args: { url: string; referer?: string; username?: string; password?: string; fileName?: string }) =>
    invoke<CaptureInfo>("add_url", { args }),
  getCapture: (id: string) => invoke<CaptureInfo | null>("get_capture", { id }),
  confirmCapture: (decision: CaptureDecision) => invoke<DownloadItem>("confirm_capture", { decision }),
  cancelCapture: (id: string) => invoke<void>("cancel_capture", { id }),
  reprobeCapture: (id: string, username?: string, password?: string) =>
    invoke<void>("reprobe_capture", { id, username, password }),
  /** The files in a captured ZIP, read from its end. Rejects with a code: `zip:noRanges`, `zip:notZip`, `zip:split`, `zip:tooBig`, `zip:protected`, `zip:changed`, `zip:network`, `zip:damaged`, `zip:server`. */
  zipContents: (id: string) => invoke<ZipFile[]>("zip_contents", { id }),
  /** Downloads one file of it into `dir` and returns its path (progress: `zipProgress` events). Also rejects with `zip:disk`, `zip:threat`, `zip:cancelled`. */
  extractZipFile: (id: string, index: number, dir: string) => invoke<string>("extract_zip_file", { id, index, dir }),
  cancelZipFile: (id: string, index: number) => invoke<void>("cancel_zip_file", { id, index }),

  batchFromPattern: (pattern: string) => invoke<BatchInfo>("batch_from_pattern", { pattern }),
  batchFromText: (text: string) => invoke<BatchInfo>("batch_from_text", { text }),
  getBatch: (id: string) => invoke<BatchInfo | null>("get_batch", { id }),
  /** The size of one link in the batch window; null when its server doesn't tell. */
  batchLinkSize: (id: string, url: string) => invoke<number | null>("batch_link_size", { id, url }),
  confirmBatch: (decision: { id: string; urls: string[]; saveDir?: string; mode: StartMode; names?: Record<string, string> }) =>
    invoke<number>("confirm_batch", { decision }),
  cancelBatch: (id: string) => invoke<void>("cancel_batch", { id }),

  getVideo: (id: string) => invoke<VideoCapture | null>("get_video", { id }),
  openVideoUrl: (url: string) => invoke<VideoCapture>("open_video_url", { url }),
  probeVideo: (url: string) => invoke<VideoProbe>("probe_video", { url }),
  confirmVideo: (decision: VideoDecision) => invoke<number>("confirm_video", { decision }),
  confirmPictures: (decision: PicturesDecision) => invoke<number>("confirm_pictures", { decision }),
  speechStatus: () => invoke<SpeechStatus>("speech_status"),
  speechJobs: () => invoke<SpeechJob[]>("speech_jobs"),
  /** Listens to files in the background; returns how many were taken. */
  makeSearchable: (paths: string[]) => invoke<number>("make_searchable", { paths }),
  speechCancel: (path: string) => invoke<void>("speech_cancel", { path }),
  unsearchedFiles: () => invoke<string[]>("unsearched_files"),
  searchableFiles: () => invoke<SearchableFile[]>("searchable_files"),
  spokenLines: (id: string) => invoke<SpokenLine[]>("spoken_lines", { id }),
  searchSpoken: (query: string) => invoke<SpokenHit[]>("search_spoken", { query }),
  forgetTranscript: (id: string) => invoke<void>("forget_transcript", { id }),
  saveSubtitles: (id: string) => invoke<string>("save_subtitles", { id }),
  saveSpokenClip: (id: string, start: number, end: number) => invoke<string>("save_spoken_clip", { id, start, end }),
  /** The file's path, which the player may read from now on. */
  spokenMedia: (id: string) => invoke<string>("spoken_media", { id }),
  follows: () => invoke<Follow[]>("follows"),
  /** Discover (prism-core `hub`): free works in open archives. */
  hubSources: () => invoke<HubSource[]>("hub_sources"),
  hubSearch: (source: string, kind: HubKind, query: string, page: number, system?: HubSystem) => invoke<HubFound[]>("hub_search", { source, kind, query, page, system }),
  hubFiles: (found: HubFound) => invoke<HubOpened>("hub_files", { found }),
  hubDownload: (found: HubFound, files: HubFile[], mode?: StartMode) => invoke<number>("hub_download", { found, files, mode }),
  hubCheckSource: (input: string) => invoke<HubChecked>("hub_check_source", { input }),
  hubTrySource: (recipe: string, words: string) => invoke<HubTried>("hub_try_source", { recipe, words }),
  hubRecipe: (id: string) => invoke<string>("hub_recipe", { id }),
  hubExportSources: (path: string) => invoke<void>("hub_export_sources", { path }),
  hubReadSources: (path: string) => invoke<HubOffered[]>("hub_read_sources", { path }),
  hubAddSource: (recipe: string) => invoke<void>("hub_add_source", { recipe }),
  hubRemoveSource: (id: string) => invoke<void>("hub_remove_source", { id }),
  hubSetSource: (id: string, on: boolean) => invoke<void>("hub_set_source", { id, on }),
  /** The film player (prism-core `play`). `look` also asks VideoLAN for the newest version. */
  playerInfo: (look: boolean) => invoke<PlayerInfo>("player_info", { look }),
  /** Installs or updates it (progress: `playerInstall` events) and returns the version. */
  playerInstall: () => invoke<string>("player_install"),
  playerRemove: () => invoke<void>("player_remove"),
  /** Opens a film, also one that still comes. Rejects with `player-missing` when there is no player; the main window then offers it. */
  /** `file`: which of a torrent's films, by its index. */
  watch: (id: string, file: number | null, page: { lang: string; rtl: boolean; motion: boolean; texts: Record<string, string> }) => invoke<void>("watch", { id, file, page }),
  /** The film the player is to be offered for, once. */
  playerOfferWaiting: () => invoke<{ id: string; file: number | null } | null>("player_offer_waiting"),
  /** Followed topics (prism-core `hub/topics.rs`). */
  hubTopics: () => invoke<HubTopic[]>("hub_topics"),
  hubFollowTopic: (request: { words: string; kind: HubKind; commercial: boolean; perDay: number; maxBytes: number }) => invoke<HubTopic>("hub_follow_topic", { request }),
  hubChangeTopic: (id: string, change: { paused?: boolean; perDay?: number; maxBytes?: number }) => invoke<void>("hub_change_topic", { id, change }),
  hubUnfollowTopic: (id: string) => invoke<void>("hub_unfollow_topic", { id }),
  hubCheckTopic: (id: string) => invoke<{ taken: number; waiting: number }>("hub_check_topic", { id }),
  hubTakeWaiting: (id: string, key: string) => invoke<void>("hub_take_waiting", { id, key }),
  hubDropWaiting: (id: string, key: string) => invoke<void>("hub_drop_waiting", { id, key }),
  /** Add-ons (prism-core `addons`). */
  addons: () => invoke<AddonInfo[]>("addons"),
  /** A clicked link to an add-on that wasn't shown yet. */
  addonLinkWaiting: () => invoke<string | null>("addon_link_waiting"),
  addonOfferLink: (url: string) => invoke<AddonOffer>("addon_offer_link", { url }),
  addonOfferFile: (path: string) => invoke<AddonOffer>("addon_offer_file", { path }),
  addonOfferFolder: (path: string) => invoke<AddonOffer>("addon_offer_folder", { path }),
  /** The community's list; `anew` asks for it even when the last one is from today. */
  addonList: (anew: boolean) => invoke<Community>("addon_list", { anew }),
  /** The same from the last good list, at once. */
  addonListKept: () => invoke<Community>("addon_list_kept"),
  addonOfferListed: (id: string) => invoke<AddonOffer>("addon_offer_listed", { id }),
  addonOfferUpdate: (id: string) => invoke<AddonOffer>("addon_offer_update", { id }),
  /** Looks at most once a day; `addons` tells what was found. */
  addonLookForUpdates: () => invoke<void>("addon_look_for_updates"),
  addonInstall: (draft: string) => invoke<AddonInfo>("addon_install", { draft }),
  addonSet: (id: string, on: boolean) => invoke<void>("addon_set", { id, on }),
  /** Only the settings named here change. */
  addonConfigure: (id: string, values: Record<string, string | boolean>) => invoke<void>("addon_configure", { id, values }),
  /** What is on a page of an add-on in this state. */
  addonScreen: (id: string, screen: string, state: PageState) => invoke<AddonPart[]>("addon_screen", { id, screen, state }),
  addonRemove: (id: string) => invoke<void>("addon_remove", { id }),
  addonLog: (id: string) => invoke<AddonLogLine[]>("addon_log", { id }),
  addonPackFolder: (folder: string, to: string) => invoke<void>("addon_pack_folder", { folder, to }),
  /** Packs an own source; returns the sites of its pictures that were added to its card. */
  addonPackSource: (source: string, card: { name: string; author: string; about: string }, sure: boolean, to: string) => invoke<string[]>("addon_pack_source", { source, card, sure, to }),
  phone: () => invoke<PhoneState>("phone"),
  setPhone: (setup: PhoneSetup) => invoke<PhoneState>("set_phone", { setup }),
  clearPhoneLinks: () => invoke<void>("clear_phone_links"),
  /** The page at this address as one file (`page-needs-browser`: only a browser shows it). */
  freezePage: (url: string) => invoke<DownloadItem>("freeze_page", { url }),
  follow: (request: { url: string; choice: unknown; saveDir?: string; latest: number }) => invoke<Follow>("follow", { request }),
  unfollow: (id: string) => invoke<void>("unfollow", { id }),
  pauseFollow: (id: string, paused: boolean) => invoke<void>("pause_follow", { id, paused }),
  /** Looks at a channel now; returns how many videos were new. */
  checkFollow: (id: string) => invoke<number>("check_follow", { id }),
  /** A video's subtitles on their own, as a small download (#435). */
  addSubtitles: (args: { url: string; fileName: string; referer?: string; saveDir?: string }) => invoke<number>("add_subtitles", { args }),
  /** Whether the video window's file is already in its folder (no folder: the category's). */
  videoFileExists: (saveDir: string | undefined, fileName: string, audio: boolean) =>
    invoke<boolean>("video_file_exists", { saveDir: saveDir || null, fileName, audio }),
  cancelVideo: (id: string) => invoke<void>("cancel_video", { id }),
  addStream: (stream: SniffedStream, pageUrl?: string, title?: string) =>
    invoke<DownloadItem>("add_stream", { args: { stream, pageUrl, title } }),

  inspectTorrent: (source: TorrentSource) => invoke<TorrentMeta>("inspect_torrent", { source }),
  readTorrentFile: (path: string) => invoke<TorrentSource>("read_torrent_file", { path }),
  torrentFiles: (id: string) => invoke<{ meta: TorrentMeta; selected: number[] }>("torrent_files", { id }),
  setTorrentFiles: (id: string, files: number[]) => invoke<void>("set_torrent_files", { id, files }),
  hfContext: () => invoke<HfContext>("hf_context"),
  /** Rejects with a code: `hf:notFound`, `hf:needsToken`, `hf:badToken`, `hf:gated`, `hf:rateLimited`, `hf:server`, `hf:network`. */
  hfRepo: (input: string) => invoke<HfRepo>("hf_repo", { input }),
  hfSearch: (query: string) => invoke<HfHit[]>("hf_search", { query }),
  hfPresent: (args: { kind: HfKind; id: string; sha: string; folder: string; files: HfFile[] }) => invoke<HfPresent>("hf_present", { args }),
  /** `mode` null: the "Hugging Face" queue, started. */
  hfAdd: (args: { kind: HfKind; id: string; sha: string; files: HfFile[]; folder: string; mode: StartMode | null }) => invoke<number>("hf_add", { args }),
  /** Tools: read files (ffmpeg is downloaded first if there's none; `toolsProgress` events). */
  mediaInspect: (paths: string[]) => invoke<MediaFile[]>("media_inspect", { paths }),
  /** Tools: the "Make smaller" estimate for each file (no work done). */
  mediaPlan: (files: MediaFile[], targetBytes: number) => invoke<ShrinkPlan[]>("media_plan", { files, targetBytes }),
  /** Tools: start jobs (one per file, or one ZIP); they report as `mediaJob` events. */
  mediaStart: (request: MediaRequest) => invoke<MediaJob[]>("media_start", { request }),
  mediaCancel: (id: string) => invoke<void>("media_cancel", { id }),
  mediaJobs: () => invoke<MediaJob[]>("media_jobs"),
  /** Removes finished jobs; returns the ones left. */
  mediaClear: () => invoke<MediaJob[]>("media_clear"),
  /** Opens (or brings forward) the Tools window for a tab, files and a size. */
  openTools: (request: ToolsRequest) => invoke<void>("open_tools", { request }),
  openSend: (paths: string[]) => invoke<void>("open_send", { paths }),
  announcementsFeed: () => invoke<unknown>("announcements_feed"),
  announcementsCheck: () => invoke<unknown>("announcements_check"),
  openFile: (path: string) => invoke<void>("open_file", { path }),
  revealPath: (path: string) => invoke<void>("reveal_path", { path }),
  addTorrent: (args: {
    source: TorrentSource;
    name: string;
    size?: number;
    onlyFiles?: number[] | null;
    saveDir?: string;
    category?: string;
    mode?: StartMode;
  }) => invoke<DownloadItem>("add_torrent", { args }),

  startItems: (ids: string[]) => invoke<void>("start_items", { ids }),
  pauseItems: (ids: string[]) => invoke<void>("pause_items", { ids }),
  pauseAll: () => invoke<void>("pause_all"),
  resumeAll: () => invoke<void>("resume_all"),
  deleteItems: (ids: string[], deleteFiles: boolean, permanent: boolean) =>
    invoke<void>("delete_items", { ids, deleteFiles, permanent }),
  restoreItems: (ids: string[]) => invoke<void>("restore_items", { ids }),
  emptyTrash: () => invoke<void>("empty_trash"),
  removeCompleted: () => invoke<void>("remove_completed"),
  /** Keep downloads in the list when Remove completed clears the others (#217). */
  setPinned: (ids: string[], pinned: boolean) => invoke<void>("set_pinned", { ids, pinned }),
  /** Finished downloads whose file is gone from its folder (#225). */
  missingFiles: () => invoke<string[]>("missing_files"),
  statistics: () => invoke<Statistics>("statistics"),
  clearStatistics: () => invoke<void>("clear_statistics"),
  redownload: (id: string) => invoke<void>("redownload", { id }),
  updateItem: (id: string, patch: ItemPatch) => invoke<DownloadItem>("update_item", { id, patch }),
  itemDetails: (id: string) => invoke<ItemDetails | null>("item_details", { id }),
  openItem: (id: string) => invoke<void>("open_item", { id }),
  revealItem: (id: string) => invoke<void>("reveal_item", { id }),
  startFileDrag: (id: string) => invoke<void>("start_file_drag", { id }),
  /** Same, for the finished files among `ids` (dragging out of the main list). */
  startFilesDrag: (ids: string[]) => invoke<void>("start_files_drag", { ids }),
  /** Shows a file selected in its folder. */
  openPath: (path: string) => invoke<void>("open_path", { path }),
  /** A newer Prism release, or null when up to date. */
  /** The page of ADM's releases, or null where this ADM has no updates. */
  updateSource: () => invoke<string | null>("update_source"),
  checkUpdate: () => invoke<UpdateInfo | null>("check_update"),
  /** Downloads, installs and restarts into the update (progress: `update-progress` events). */
  installUpdate: () => invoke<void>("install_update"),
  /** The folder to pick in the browser's "Load unpacked" dialog. */
  extensionFolder: (firefox: boolean) => invoke<string | null>("extension_folder", { firefox }),
  /** Starts (or focuses) the browser. It can't be sent to `chrome://extensions` directly. */
  openBrowser: (browser: string) => invoke<void>("open_browser", { browser }),
  /** Opens the browser's extensions page; false when only the browser could be opened. */
  openExtensionsPage: (browser: string) => invoke<boolean>("open_extensions_page", { browser }),
  /** From a `dragstart`: hands the unpacked extension to the system as the dragged thing. */
  startExtensionDrag: () => invoke<void>("start_extension_drag"),
  /** Prism's Chrome Web Store page in that browser (the default browser if it can't start). */
  openExtensionStore: (browser: string) => invoke<void>("open_extension_store", { browser }),
  /** Linux: a sound through the system's player (see NATIVE_SOUNDS). */
  /** Extract a finished archive (ZIP, 7z, RAR, tar…) into a folder beside it, which opens unless
   * `open` is false (#56, #339). `password` is tried instead of the saved ones and kept when
   * `remember` is set and it fits. */
  extractItem: (id: string, opts: { password?: string; remember?: boolean; open?: boolean } = {}) =>
    invoke<ExtractOutcome>("extract_item", { id, password: opts.password ?? null, remember: opts.remember ?? false, open: opts.open ?? true }),
  playSound: (kind: string, completeSound?: string) => invoke<void>("play_sound", { kind, completeSound: completeSound ?? null }),
  /** The bytes of a sound file chosen in Settings › Sounds (#67). */
  readSoundFile: (path: string) => invoke<ArrayBuffer>("read_sound_file", { path }),

  assignToQueue: (ids: string[], queueId: string | null) => invoke<void>("assign_to_queue", { ids, queueId }),
  /** Returns how many downloads moved and how many stayed. */
  moveToFolder: (ids: string[], dir: string) => invoke<[number, number]>("move_to_folder", { ids, dir }),
  moveInQueue: (ids: string[], delta: number) => invoke<void>("move_in_queue", { ids, delta }),
  upsertQueue: (queue: Queue) => invoke<Queue[]>("upsert_queue", { queue }),
  deleteQueue: (id: string) => invoke<Queue[]>("delete_queue", { id }),
  startQueue: (id: string) => invoke<void>("start_queue", { id }),
  stopQueue: (id: string) => invoke<void>("stop_queue", { id }),
  nextScheduleRuns: () => invoke<[string, string | null][]>("next_schedule_runs"),
  cancelPostAction: () => invoke<void>("cancel_post_action"),
  whenDone: () => invoke<PostAction>("when_done"),
  setWhenDone: (action: PostAction) => invoke<void>("set_when_done", { action }),
  upsertCategory: (category: Category) => invoke<Category[]>("upsert_category", { category }),
  deleteCategory: (id: string) => invoke<Category[]>("delete_category", { id }),

  grabberProjects: () => invoke<GrabberProject[]>("grabber_projects"),
  startGrabber: (projectId: string | null, name: string, config: GrabberConfig) =>
    invoke<GrabberProject>("start_grabber", { projectId, name, config }),
  stopGrabber: (projectId: string) => invoke<void>("stop_grabber", { projectId }),
  deleteGrabberProject: (projectId: string) => invoke<void>("delete_grabber_project", { projectId }),
  downloadGrabbed: (projectId: string, urls: string[], saveDir: string | null, keepStructure: boolean) =>
    invoke<number>("download_grabbed", { projectId, urls, saveDir, keepStructure }),

  exportList: (path: string) => invoke<void>("export_list", { path }),
  importList: (path: string) => invoke<number>("import_list", { path }),
  exportSettings: (path: string) => invoke<void>("export_settings", { path }),
  importSettings: (path: string) => invoke<Settings>("import_settings", { path }),
  exportDiagnostics: (path: string) => invoke<void>("export_diagnostics", { path }),

  toolStatus: () => invoke<ToolStatus>("tool_status"),
  ensureTools: () => invoke<ToolStatus>("ensure_tools"),
  updateYtdlp: () => invoke<unknown>("update_ytdlp"),
  integrationStatus: () => invoke<IntegrationStatus>("integration_status"),
  repairIntegration: () => invoke<IntegrationStatus>("repair_integration"),
  extensionDir: () => invoke<string | null>("extension_dir"),

  openDetails: (id: string) => invoke<void>("open_details", { id }),
  openWindow: (kind: string, id?: string) => invoke<void>("open_window", { kind, id }),
  /** The wheel, around the calling window (the drop zone). */
  openWheel: () => invoke<void>("open_wheel"),
  hideWheel: () => invoke<void>("hide_wheel"),
  toggleMini: () => invoke<boolean>("toggle_mini"),
  /** Closes the calling window for good (hidden first on macOS, #233). */
  disposeWindow: () => invoke<void>("dispose_window"),
  showMain: () => invoke<void>("show_main"),
  mainWindowStartsVisible: () => invoke<boolean>("main_window_starts_visible"),
  appRunId: () => invoke<number>("app_run_id"),
  /** Whether the OS puts a material (Mica / vibrancy) behind the window. */
  nativeMaterial: () => invoke<boolean>("native_material"),
  setUiLanguage: (language: string) => invoke<void>("set_ui_language", { language }),
  removeDeletedFiles: () => invoke<number>("remove_deleted_files"),
  removeOldFinished: () => invoke<number>("remove_old_finished"),
  setAutostart: (enabled: boolean) => invoke<boolean>("set_autostart", { enabled }),
  quit: () => invoke<void>("quit_app"),
  freeSpace: (path: string) => invoke<number | null>("free_space", { path }),
};

export interface ToolInfo {
  tool?: string;
  path?: string | null;
  version?: string | null;
  source: "managed" | "system" | "custom" | "missing" | string;
  message?: string | null;
}

export interface ToolStatus {
  ytDlp?: ToolInfo;
  ffmpeg?: ToolInfo;
  ffprobe?: ToolInfo;
  deno?: ToolInfo;
}

export interface BrowserIntegration {
  browser: string;
  /** Display name ("Microsoft Edge"); `browser` is the id. */
  name?: string;
  supported?: boolean;
  note?: string | null;
  installed: boolean;
  registered: boolean;
  manifestPath?: string | null;
  pointsToThisHost: boolean;
}

export interface UpdateInfo {
  version: string;
  current: string;
  notes?: string | null;
  /** false for deb/rpm/portable installs: point to the website instead. */
  canInstall: boolean;
}

export interface IntegrationStatus {
  hostPath?: string | null;
  hostExists?: boolean;
  extensionId?: string;
  firefoxExtensionId?: string;
  browsers: BrowserIntegration[];
  extensionConnected?: boolean;
  lastSeen?: number | null;
  /** Version the extension reported; older than `appVersion` = the browser runs old files. */
  extensionVersion?: string | null;
  /** How the browser installed it (`management.getSelf().installType`; extensions before 1.0.7 don't say). */
  extensionInstallType?: string | null;
  extensionOutdated?: boolean;
  appVersion?: string;
}

/** One entry of the quality picker (`prism_video::Choice`, camelCase). Echo it back unchanged in confirmVideo. */
export interface VideoChoice {
  id: string;
  kind: "video" | "audio";
  /** The sound's language, when another than the original was picked. */
  audioLang?: string;
  /** e.g. "2160p60 · HDR · AV1" */
  label: string;
  /** e.g. "MP4 · ~743 MB" */
  subLabel: string;
  height?: number | null;
  width?: number | null;
  fps?: number | null;
  hdr: boolean;
  dynamicRange?: string | null;
  vcodec?: string | null;
  acodec?: string | null;
  estSize?: number | null;
  videoFormatId?: string | null;
  audioFormatId?: string | null;
  formatId?: string | null;
  container: "mp4" | "mkv" | "webm";
  audioFormat?: "mp3" | "m4a" | "opus" | "flac" | "wav" | null;
  audioBitrateKbps?: number | null;
  accelerable: boolean;
}

export interface SubtitleTrack {
  lang?: string;
  name?: string | null;
  auto: boolean;
  [k: string]: unknown;
}

export interface VideoInfo {
  kind: "video";
  id: string;
  title: string;
  /** The languages of the sound when there are several, the original first (#476). */
  audioLanguages?: string[];
  uploader?: string | null;
  channel?: string | null;
  duration?: number | null;
  uploadDate?: string | null;
  description?: string | null;
  thumbnail?: string | null;
  webpageUrl?: string | null;
  extractor?: string | null;
  isLive: boolean;
  liveStatus?: string | null;
  chapters: VideoChapter[];
  /** Manual tracks first, then automatic captions (`auto: true`). */
  subtitles: SubtitleTrack[] | Record<string, unknown>;
  formats: unknown[];
  choices: VideoChoice[];
  hasDrm: boolean;
}

export interface PlaylistEntry {
  id: string;
  url: string;
  title?: string | null;
  duration?: number | null;
  thumbnail?: string | null;
  uploader?: string | null;
}

export interface PlaylistInfo {
  kind: "playlist";
  id?: string | null;
  title?: string | null;
  uploader?: string | null;
  webpageUrl?: string | null;
  extractor?: string | null;
  entries: PlaylistEntry[];
}

/** Raw `prism_video::Probe` (internally tagged by `kind`). */
export type VideoProbe = VideoInfo | PlaylistInfo | GalleryInfo;

export interface GalleryEntry {
  url: string;
  fileName: string;
  thumbnail?: string | null;
  video: boolean;
  width?: number | null;
  height?: number | null;
}

/** The pictures of a post, album, board or profile. */
export interface GalleryInfo {
  kind: "gallery";
  title?: string | null;
  uploader?: string | null;
  webpageUrl?: string | null;
  entries: GalleryEntry[];
  /** The page has more than these. */
  more: boolean;
}

export interface PicturesDecision {
  captureId: string;
  pageUrl: string;
  title: string;
  entries: Pick<GalleryEntry, "url" | "fileName" | "video">[];
  saveDir?: string;
  ownFolder: boolean;
  mode: StartMode;
}

/** The speech recognizer ("Search inside videos"). */
export interface SpeechStatus {
  ready: boolean;
  downloadBytes: number;
}
export interface SearchableFile {
  id: string;
  itemId?: string | null;
  path: string;
  title: string;
  language: string;
  duration: number;
  createdAt: number;
  missing: boolean;
}
export interface SpokenLine {
  start: number;
  end: number;
  text: string;
}
export interface SpokenHit extends SpokenLine {
  /** The file it's in. */
  id: string;
  n: number;
}

export type HubKind = "video" | "picture" | "audio" | "document" | "program";
/** The computers and phones programs are looked for. */
export type HubSystem = "mac" | "windows" | "linux" | "android";
export interface HubSource {
  id: string;
  name: string;
  home: string;
  /** The only sites it asks. */
  hosts: string[];
  kinds: HubKind[];
  /** What it has programs for. */
  systems: HubSystem[];
  on: boolean;
  /** Added by the user. */
  added: boolean;
  /** Its search with `{query}`, to open in the browser: the site lets no programs in. */
  browser?: string;
  /** Its results are read from web pages. */
  page?: boolean;
  /** Its results aren't where they were any more. */
  changed?: boolean;
  /** The add-on it is, by its id. */
  addon?: string;
}
/** What a licence allows; `null`: it doesn't say. */
export interface HubLicense {
  name: string;
  url: string;
  commercial: boolean | null;
  changes: boolean | null;
  credit: boolean | null;
}
/** A work a source found: `file` is the file itself, `files` the address of its list of files. */
export interface HubFound {
  source: string;
  /** What an add-on calls it. */
  id?: string;
  kind: HubKind;
  title: string;
  by: string;
  year: string;
  license: HubLicense | null;
  thumb: string;
  page: string;
  file: string;
  files: string;
  fileName: string;
  size?: number | null;
  seconds?: number | null;
  width?: number | null;
  height?: number | null;
  /** What it is, in a sentence. */
  note?: string;
  /** Of a program. */
  version?: string;
  system?: string;
  /** The files that came with it. */
  own?: HubFile[];
}
/** A new work of a followed topic that didn't download by itself. */
export interface HubTopicWaiting {
  key: string;
  why: "count" | "size" | "unknown" | "name" | "files" | "silent";
  found: HubFound;
}
export interface HubTopic {
  id: string;
  words: string;
  kind: HubKind;
  commercial: boolean;
  perDay: number;
  /** 0: any size. */
  maxBytes: number;
  paused: boolean;
  looking: boolean;
  checkedAt?: number | null;
  taken: number;
  lastTitle?: string | null;
  waiting: HubTopicWaiting[];
  /** `blind`: it can't tell what is new. */
  sources: { id: string; name: string; state: "new" | "on" | "blind" | "silent" }[];
}
/** A work opened: its files, and what its source only says now. */
export interface HubOpened {
  files: HubFile[];
  license: HubLicense | null;
  by: string;
  note: string;
  page: string;
}
export interface HubFile {
  name: string;
  url: string;
  size?: number | null;
  seconds?: number | null;
  height?: number | null;
  original: boolean;
  best: boolean;
  /** "sha256:…": the download is checked against it. */
  checksum?: string;
  /** What a program's file is for, if known. */
  system?: string;
  arch?: string;
  /** Its server only gives it to browsers. */
  browser?: boolean;
}
/** A source read from its text, before it is added. */
export interface HubOffered {
  source: HubSource;
  recipe: string;
}
export interface HubChoice {
  name: string;
  url: string;
}
export interface HubField {
  /** As a recipe writes it: `bibjson.author.0.name`. */
  path: string;
  example: string;
}
/** A list in a site's answer that may be its results. */
export interface HubListed {
  path: string;
  count: number;
  fields: HubField[];
}
/** An answer nobody described yet. */
export interface HubSample {
  id: string;
  name: string;
  home: string;
  host: string;
  url: string;
  lists: HubListed[];
}
/** A source learned from a site's pages: what it finds there. */
export interface HubLearned extends HubOffered {
  examples: string[];
  /** Whether the works that were looked at have files. */
  files: boolean;
  /** Only the list on one page. */
  local: boolean;
  /** It changes a source that is there already. */
  again: boolean;
}
/** What a pasted address or text turned out to be. */
export type HubChecked = { step: "lists"; offers: HubLearned[] } | ({ step: "ready" | "known" } & HubOffered) | { step: "choose"; choices: HubChoice[] } | ({ step: "map" } & HubSample);
export interface HubTried {
  found: HubFound[];
  /** Results in the answer, readable or not. */
  seen: number;
  /** Files of the first work that has any. */
  files: number;
  /** What the answer looks like, to choose again what is what. */
  lists: HubListed[];
}

/** Where an add-on came from. */
export interface PlayerInfo {
  /** Whether there is a player for this computer. */
  supported: boolean;
  installed: string | null;
  newest: string | null;
  /** What has to be downloaded. */
  bytes: number;
  onDisk: number;
  installing: boolean;
}
export type AddonOrigin = { from: "link"; url: string } | { from: "file" } | { from: "list" } | { from: "folder"; path: string };
export interface AddonInfo {
  id: string;
  name: string;
  version: string;
  author: string;
  home: string;
  license: string;
  /** What it does, by language. */
  about: Record<string, string>;
  /** The only sites it can ask. */
  hosts: string[];
  kinds: HubKind[];
  /** It has code of its own, not only a recipe. */
  coded: boolean;
  on: boolean;
  origin: AddonOrigin;
  icon: boolean;
  /** Its own pages. */
  screens: { id: string; title: Record<string, string> }[];
  settings: AddonSetting[];
  runs: boolean;
  /** Why it didn't work the last time, or nothing. */
  trouble: string;
  /** The newer version there is where it came from. */
  update: string | null;
  /** Why it was found to be harmful, by language; it stays off then. */
  blocked: Record<string, string> | null;
}
/** An add-on of the community's list. */
export interface ListedAddon {
  id: string;
  name: string;
  version: string;
  author: string;
  home: string;
  about: Record<string, string>;
  hosts: string[];
  kinds: HubKind[];
}
export interface Community {
  /** Whether there is a list at all. */
  there: boolean;
  addons: ListedAddon[];
  /** Why the newest list couldn't be had, or nothing; the last good one is shown then. */
  wrong: string;
}
/** An add-on that was read but not installed yet. */
export interface AddonOffer {
  draft: string;
  addon: AddonInfo;
  replaces: { name: string; author: string; version: string; origin: AddonOrigin; samePlace: boolean; newHosts: string[] } | null;
  /** Somebody of the community has looked at this very package. */
  lookedAt: boolean;
}
export interface AddonSetting {
  id: string;
  type: "text" | "choice" | "switch" | "secret";
  label: Record<string, string>;
  options?: string[];
  /** Of a secret only whether there is one. */
  value: string | boolean;
}
/** What a page of an add-on remembers; only the add-on knows what it means. */
export type PageState = Record<string, unknown>;
export type AddonItem = { is: "work"; work: HubFound } | { is: "way"; title: string; note: string; thumb: string; state: PageState };
export type AddonPart =
  | { type: "heading" | "text"; text: string }
  | { type: "search"; id: string; label: string; state: PageState }
  | { type: "choice"; id: string; label: string; options: { id: string; label: string }[]; state: PageState }
  | { type: "button"; label: string; state: PageState }
  | { type: "list" | "grid"; items: AddonItem[] }
  | { type: "link"; text: string; url: string };
export interface AddonLogLine {
  at: number;
  kind: "log" | "request" | "error";
  text: string;
}

/** A link sent from the phone. */
export interface PhoneLink {
  id: string;
  url: string;
  as: string;
  title?: string | null;
  at: number;
  state: "received" | "done" | "failed";
  error?: string | null;
  downloads: string[];
}

/** "From your phone" (prism-core `phone.rs`). */
export interface PhoneState {
  enabled: boolean;
  /** Whether the address of the phone's page is known. */
  ready: boolean;
  online: boolean;
  /** Own servers; "" = the ones the app came with. */
  relay: string;
  page: string;
  link?: string | null;
  qr?: { size: number; path: string } | null;
  links: PhoneLink[];
}

export interface PhoneSetup {
  enabled?: boolean;
  relay?: string;
  page?: string;
  newCode?: boolean;
}

export interface Follow {
  id: string;
  url: string;
  title: string;
  thumbnail?: string | null;
  choice: unknown;
  saveDir?: string | null;
  paused: boolean;
  addedAt: number;
  checkedAt?: number | null;
  lastNewAt?: number | null;
  taken: number;
  lastTitle?: string | null;
  error?: string | null;
}

/** Partial `prism_video::OutputOptions`; missing fields use the video settings. */
export interface VideoOutputOptions {
  container?: "mp4" | "mkv" | "webm";
  audioFormat?: "mp3" | "m4a" | "opus" | "flac" | "wav";
  embedSubtitles?: boolean;
  subLangs?: string[];
  autoSubtitles?: boolean;
  writeSubtitles?: boolean;
  subtitleFormat?: "srt" | "original";
  embedThumbnail?: boolean;
  writeThumbnail?: boolean;
  embedMetadata?: boolean;
  embedChapters?: boolean;
  sponsorblock?: { mode: "off" | "mark" | "remove"; categories: string[] };
}
