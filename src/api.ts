import { Channel, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type DownloadStatus = "active" | "waiting" | "paused" | "complete" | "error" | "removed" | "interrupted" | "recovering" | "moving";

export interface DownloadOptions {
  directory?: string;
  fileName?: string;
  category?: string;
  referer?: string;
  cookie?: string;
  userAgent?: string;
  headers?: string[];
  username?: string;
  password?: string;
  checksum?: string;
  connections?: number;
  speedLimitKib?: number;
  startPaused?: boolean;
  mirrors?: string[];
  description?: string;
  queue?: string;
  /** When the file already exists: "rename" keeps both, "overwrite" replaces it. */
  duplicate?: "rename" | "overwrite";
}

export interface Download {
  gid: string;
  source: string;
  isTorrent: boolean;
  name: string;
  status: DownloadStatus;
  completedLength: number;
  totalLength: number;
  downloadSpeed: number;
  uploadSpeed: number;
  path: string;
  outputDir: string;
  files: string[];
  error: string | null;
  addedAt: number;
  completedAt: number;
  category: string;
  connections: number;
  queuePosition: number | null;
  options: DownloadOptions;
  /** Private folder that holds the download until it finishes. Empty when it is written straight to outputDir. */
  tempDir: string;
  /** Paused because the internet went away. */
  offline: boolean;
  /** There is internet, but it is mobile data. */
  wantsWifi: boolean;
}

export interface Probe {
  finalUrl: string;
  fileName: string;
  size: number | null;
  mime: string;
  resumable: boolean | null;
  category: string;
  directory: string;
  fileExists: boolean;
  duplicate: Download | null;
  error: string | null;
}

export interface TorrentFile { index: number; path: string; length: number; completedLength: number; selected: boolean }

export interface DownloadDetails {
  live: boolean;
  item: Download;
  bitfield?: string;
  numPieces?: number;
  pieceLength?: number;
  connections?: number;
  numSeeders?: number;
  infoHash?: string;
  comment?: string;
  files?: TorrentFile[];
  uris?: string[];
  servers?: { uri: string; currentUri: string; downloadSpeed: number }[];
  peers?: { ip: string; port: string; downloadSpeed: number; uploadSpeed: number; seeder: boolean }[];
  trackers?: string[];
}

export interface MediaJob {
  id: string;
  source: string;
  title: string;
  status: "downloading" | "paused" | "complete" | "error" | "cancelled" | "interrupted";
  format: string;
  playlist: boolean;
  playlistItems: number[];
  error: string | null;
  progress: number | null;
  /** Bytes per second. */
  speedBps: number;
  etaSecs: number | null;
  currentItem: string;
  playlistIndex: number | null;
  overallProgress: number | null;
  outputDir: string;
  files: string[];
  subtitles: boolean;
  cookiesBrowser: string;
  downloadedBytes: number;
  totalBytes: number;
  addedAt: number;
  completedAt: number;
  /** Paused because the internet went away. */
  offline: boolean;
  /** There is internet, but it is mobile data. */
  wantsWifi: boolean;
}

export interface MediaTools { ytDlp: string | null; ffmpeg: string | null; managed: boolean; ffmpegHint: string; ffmpegInstallable: boolean }
export interface MediaFormat { id: string; extension: string; resolution: string; note: string; filesize: number | null; vcodec: string; acodec: string }
export interface MediaPreview { title: string; durationSeconds: number | null; uploader: string; thumbnail: string; webpageUrl: string; formats: MediaFormat[]; isPlaylist: boolean }
export interface PlaylistPreview { title: string; entries: { index: number; title: string; durationSeconds: number | null }[] }
export interface MediaRequest {
  source: string; title: string; format: string; playlist: boolean; playlistItems: number[];
  downloadDir: string | null; subtitles: boolean; cookiesBrowser: string;
}

export interface FeedSubscription { id: string; source: string; title: string; autoDownload: boolean; seenSources: string[]; lastCheckedUnix: number; error: string | null }
export interface FeedPreview { title: string; entries: { title: string; source: string; enclosure: boolean }[] }

export interface Queue {
  id: string;
  name: string;
  gids: string[];
  concurrent: number;
  scheduleEnabled: boolean;
  startAtUnix: number;
  stopAtUnix: number;
  repeatDays: number[];
  afterComplete: string;
  state: "idle" | "armed" | "running" | "power_pending";
  powerAtUnix: number;
  message: string;
}

export interface QueueUpdate {
  id: string; name: string; concurrent: number; scheduleEnabled: boolean;
  startAtUnix: number; stopAtUnix: number; repeatDays: number[]; afterComplete: string;
}

export interface UpdateInfo {
  available: boolean; current: string; version: string; notes: string; pageUrl: string;
  assetUrl: string; assetName: string; assetSize: number; publishedAt: string;
  /** The update can install when Namao quits, without asking for permission. */
  installsItself: boolean;
  /** SHA-256 of the installer as GitHub reports it. Empty when unknown. */
  sha256: string;
}

export interface GrabbedLink { url: string; name: string; extension: string; category: string; text: string }
export interface GrabResult { title: string; pagesScanned: number; links: GrabbedLink[] }

export interface ExternalRequest {
  kind: "download" | "media" | "links";
  url: string; referrer: string; cookies: string; userAgent: string; fileName: string; fileSize: number;
  mime: string; pageUrl: string; pageTitle: string; links: { url: string; text: string }[];
  /** Video quality picked on the page. Empty means ask. */
  format: string;
}

export interface Browser { id: string; name: string; kind: "chromium" | "firefox" }
/** The last time the browser extension talked to Namao. `lastSeen` is 0 when it never has. */
export interface ExtensionContact { version: string; browser: string; lastSeen: number }

export interface Settings {
  connections: number;
  minSplitSizeMib: number;
  concurrent: number;
  speedLimitKib: number;
  speedLimiterEnabled: boolean | null;
  seedMinutes: number;
  seedRatio: number;
  downloadDir: string;
  /** Where unfinished downloads are kept. Empty = next to the finished file. */
  tempDir: string;
  categoryExtensions: Record<string, string[]>;
  categoryDirectories: Record<string, string>;
  organizeByCategory: boolean;
  maxTries: number;
  retryWaitSecs: number;
  timeoutSecs: number;
  userAgent: string;
  proxy: { mode: "none" | "manual"; url: string; username: string; password: string; bypass: string };
  siteLogins: { host: string; username: string; password: string }[];
  clipboardMonitor: boolean;
  browserIntegration: boolean;
  captureExcludeHosts: string[];
  confirmBrowserDownloads: boolean;
  notifications: boolean;
  completionSound: boolean;
  closeToTray: boolean;
  duplicateAction: "rename" | "overwrite";
  scanProgram: string;
  scanArgs: string;
  checkUpdates: boolean;
  autoUpdate: boolean;
  showCompleteWindow: boolean;
  captureTypes: string[];
  captureAll: boolean;
  dropTarget: boolean;
}

export interface Stats { downloadSpeed: number; uploadSpeed: number; active: number }
export interface AppInfo { version: string; platform: string; dataDir: string; integrationPort: number }

export const api = {
  addDownload: (source: string, options?: DownloadOptions) => invoke<Download>("add_download", { source, options }),
  addMetadataBytes: (fileName: string, data: string, options?: DownloadOptions) => invoke<Download>("add_metadata_bytes", { fileName, data, options }),
  addBatch: (sources: string[], options?: DownloadOptions) => invoke<{ added: number; errors: string[] }>("add_batch", { sources, options }),
  probeUrl: (url: string, options?: DownloadOptions) => invoke<Probe>("probe_url", { url, options }),
  listDownloads: () => invoke<Download[]>("list_downloads"),
  control: (gids: string[], action: "pause" | "resume" | "cancel") => invoke<number>("control_downloads", { gids, action }),
  controlAll: (action: "pause" | "resume") => invoke<number>("control_all_downloads", { action }),
  retry: (gid: string) => invoke<Download>("retry_download", { gid }),
  moveQueued: (gid: string, direction: "top" | "bottom" | "up" | "down") => invoke<void>("move_queued_download", { gid, direction, position: null }),
  setSpeedLimit: (gid: string, kib: number) => invoke<void>("set_download_speed_limit", { gid, kib }),
  changeUrl: (gid: string, url: string) => invoke<void>("change_download_url", { gid, url }),
  details: (gid: string) => invoke<DownloadDetails>("get_download_details", { gid }),
  torrentFiles: (gid: string) => invoke<TorrentFile[]>("get_torrent_files", { gid }),
  selectTorrentFiles: (gid: string, indexes: number[]) => invoke<void>("select_torrent_files", { gid, indexes }),
  open: (gid: string) => invoke<void>("open_download", { gid }),
  openFolder: (gid: string) => invoke<void>("open_download_folder", { gid }),
  revealPath: (path: string) => invoke<void>("open_path_in_folder", { path }),
  remove: (gids: string[], deleteFiles: boolean) => invoke<number>("remove_downloads", { gids, deleteFiles }),
  clearFinished: (deleteFiles: boolean) => invoke<number>("clear_finished_downloads", { deleteFiles }),
  hash: (gid: string, algorithm: string) => invoke<string>("compute_file_hash", { gid, algorithm }),
  exportLinks: (path: string, gids: string[]) => invoke<number>("export_links", { path, gids }),
  readLinkFile: (path: string) => invoke<string[]>("read_link_file", { path }),

  mediaTools: () => invoke<MediaTools>("media_tools_status"),
  installMediaTools: () => invoke<string>("install_media_tools"),
  previewMedia: (source: string, cookiesBrowser: string) => invoke<MediaPreview>("preview_media", { source, cookiesBrowser }),
  inspectPlaylist: (source: string, cookiesBrowser: string) => invoke<PlaylistPreview>("inspect_playlist", { source, cookiesBrowser }),
  startMedia: (request: MediaRequest) => invoke<MediaJob>("start_media_download", { request }),
  controlMedia: (id: string, action: "pause" | "resume" | "cancel" | "retry") => invoke<void>("control_media", { id, action }),
  removeMedia: (ids: string[], deleteFiles: boolean) => invoke<number>("remove_media_jobs", { ids, deleteFiles }),
  clearFinishedMedia: (deleteFiles: boolean) => invoke<number>("clear_finished_media", { deleteFiles }),
  listMedia: () => invoke<MediaJob[]>("list_media_jobs"),
  openMedia: (id: string, folder: boolean) => invoke<void>("open_media", { id, folder }),

  inspectFeed: (source: string) => invoke<FeedPreview>("inspect_feed", { source }),
  listFeeds: () => invoke<FeedSubscription[]>("list_feed_subscriptions"),
  subscribeFeed: (source: string) => invoke<FeedSubscription>("subscribe_feed", { source }),
  setFeedAuto: (id: string, enabled: boolean) => invoke<void>("set_feed_auto_download", { id, enabled }),
  removeFeed: (id: string) => invoke<void>("remove_feed_subscription", { id }),

  listQueues: () => invoke<Queue[]>("list_queues"),
  createQueue: (name: string) => invoke<Queue>("create_queue", { name }),
  updateQueue: (request: QueueUpdate) => invoke<Queue>("update_queue", { request }),
  deleteQueue: (id: string) => invoke<void>("delete_queue", { id }),
  addToQueue: (id: string, gids: string[]) => invoke<Queue[]>("add_to_queue", { id, gids }),
  removeFromQueue: (gids: string[]) => invoke<Queue[]>("remove_from_queue", { gids }),
  moveInQueue: (id: string, gid: string, direction: "top" | "bottom" | "up" | "down") => invoke<Queue[]>("move_in_queue", { id, gid, direction }),
  startQueue: (id: string) => invoke<Queue[]>("start_queue", { id }),
  stopQueue: (id: string) => invoke<Queue[]>("stop_queue", { id }),

  checkForUpdate: () => invoke<UpdateInfo>("check_for_update"),
  /** Fetch the new version and get it ready. Reports `update-progress` in percent. */
  downloadUpdate: (info: UpdateInfo) => invoke<void>("download_update", { url: info.assetUrl, name: info.assetName, version: info.version, sha256: info.sha256 }),
  /** Install the prepared update, quit and open the new version. */
  applyUpdate: () => invoke<void>("apply_update"),
  takePrompts: () => invoke<ExternalRequest[]>("take_prompt_requests"),
  submitLinks: (links: string[]) => invoke<number>("submit_links", { links }),
  showMain: () => invoke<void>("show_main"),
  setDropBox: (visible: boolean) => invoke<void>("set_drop_box", { visible }),

  grabLinks: (url: string, depth: number, sameSite: boolean) => invoke<GrabResult>("grab_links", { url, depth, sameSite }),

  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  setSpeedLimiter: (enabled: boolean, kib?: number) => invoke<Settings>("set_speed_limiter", { enabled, kib: kib ?? null }),
  checkEngine: () => invoke<string>("check_engine"),
  appInfo: () => invoke<AppInfo>("app_info"),
  takeExternal: () => invoke<ExternalRequest[]>("take_external_requests"),
  extensionStatus: () => invoke<ExtensionContact>("extension_status"),
  prepareExtension: (kind: Browser["kind"]) => invoke<string>("prepare_extension", { kind }),
  /** Path of the add-on signed by Mozilla, or null when this build has none. */
  prepareFirefoxAddon: () => invoke<string | null>("prepare_firefox_addon"),
  openFirefoxAddon: () => invoke<void>("open_firefox_addon"),
  installedBrowsers: () => invoke<Browser[]>("installed_browsers"),
  /** Open the browser's extensions page and the helper window to drag the extension from. */
  startExtensionSetup: (id: string) => invoke<void>("start_extension_setup", { id }),
  /** Drag a file or folder out of Namao into another app. Call it from a dragstart event. */
  dragOut: (path: string, image: string) => invoke<void>("plugin:drag|start_drag", { item: [path], image, options: { mode: "copy" }, onEvent: new Channel() }),
  openExtensionsPage: (id: string) => invoke<void>("open_extensions_page", { id }),
};

export function on<T>(event: string, handler: (payload: T) => void): () => void {
  let unlisten: UnlistenFn | undefined;
  let disposed = false;
  listen<T>(event, (e) => handler(e.payload)).then((fn) => { if (disposed) fn(); else unlisten = fn; });
  return () => { disposed = true; unlisten?.(); };
}

export function errorText(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  try { return JSON.stringify(error); } catch { return String(error); }
}
