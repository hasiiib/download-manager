import type { Download, MediaJob } from "./api";
import { STATUS_LABEL, duration, eta, hostOf, isFailed, isUnfinished, percent, mediaPercent, pausedText, statusText } from "./format";

export interface Row {
  id: string;
  kind: "file" | "media";
  name: string;
  size: number;
  done: number;
  progress: number;
  speed: number;
  etaText: string;
  status: string;
  statusText: string;
  addedAt: number;
  completedAt: number;
  category: string;
  host: string;
  torrent: boolean;
  queue: number | null;
  error: string | null;
  file?: Download;
  media?: MediaJob;
}

export type View =
  | "all" | "unfinished" | "finished" | "failed" | "torrents" | `cat:${string}` | `queue:${string}`;

export type SortKey = "name" | "size" | "progress" | "speed" | "eta" | "status" | "added";

export function fileRow(item: Download): Row {
  const live = item.status === "active";
  return {
    id: item.gid,
    kind: "file",
    name: item.name || item.source,
    size: item.totalLength,
    done: item.completedLength,
    progress: percent(item),
    speed: live ? item.downloadSpeed : 0,
    etaText: eta(item),
    status: item.status,
    statusText: statusText(item),
    addedAt: item.addedAt,
    completedAt: item.completedAt,
    category: item.isTorrent ? item.category || "Torrents" : item.category || "Other",
    host: hostOf(item.source),
    torrent: item.isTorrent,
    queue: item.queuePosition,
    error: item.error,
    file: item,
  };
}

/** What a running video is doing right now. */
function mediaStatus(job: MediaJob): string {
  if (job.playlist && job.playlistIndex) return `Item ${job.playlistIndex}${job.playlistItems.length ? ` of ${job.playlistItems.length}` : ""}`;
  if (job.speedBps > 0) return STATUS_LABEL.downloading;
  if (job.downloadedBytes === 0) return "Starting";
  return mediaPercent(job) >= 99.5 ? "Processing" : STATUS_LABEL.downloading;
}

export function mediaRow(job: MediaJob): Row {
  const audio = /^(mp3|m4a|audio)$/.test(job.format);
  const running = job.status === "downloading";
  return {
    id: `m:${job.id}`,
    kind: "media",
    name: job.title || job.source,
    size: job.totalBytes,
    done: job.downloadedBytes,
    progress: mediaPercent(job),
    speed: running ? job.speedBps : 0,
    etaText: running && job.speedBps > 0 ? duration(job.etaSecs) : "",
    status: job.status,
    statusText: running ? mediaStatus(job) : job.status === "paused" ? pausedText(job) : STATUS_LABEL[job.status] ?? job.status,
    addedAt: job.addedAt,
    completedAt: job.completedAt,
    category: audio ? "Music" : "Videos",
    host: hostOf(job.source),
    torrent: false,
    queue: null,
    error: job.error,
    media: job,
  };
}

/** `membership` maps a download's gid to the id of the queue it belongs to. */
export function matchesView(row: Row, view: View, membership: Map<string, string>): boolean {
  switch (view) {
    case "all": return true;
    case "unfinished": return isUnfinished(row.status);
    case "finished": return row.status === "complete";
    case "failed": return isFailed(row.status);
    case "torrents": return row.torrent;
    default:
      if (view.startsWith("queue:")) return membership.get(row.id) === view.slice(6);
      return !row.torrent && row.category === view.slice(4);
  }
}

const STATUS_ORDER: Record<string, number> = {
  active: 0, downloading: 0, moving: 0, recovering: 1, waiting: 2, paused: 3, interrupted: 4, error: 5, removed: 6, cancelled: 6, complete: 7,
};

export function compareRows(a: Row, b: Row, key: SortKey): number {
  switch (key) {
    case "name": return a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" });
    case "size": return a.size - b.size;
    case "progress": return a.progress - b.progress;
    case "speed": return a.speed - b.speed;
    case "eta": return (a.etaText ? 0 : 1) - (b.etaText ? 0 : 1) || a.etaText.localeCompare(b.etaText, undefined, { numeric: true });
    case "status": return (STATUS_ORDER[a.status] ?? 9) - (STATUS_ORDER[b.status] ?? 9);
    case "added": return a.addedAt - b.addedAt;
  }
}

export function canPause(row: Row): boolean {
  return row.kind === "file" ? row.status === "active" || row.status === "waiting" : row.status === "downloading";
}

export function canResume(row: Row): boolean {
  return row.kind === "file"
    ? ["paused", "error", "removed", "interrupted"].includes(row.status)
    : ["paused", "error", "cancelled", "interrupted"].includes(row.status);
}

export function canStop(row: Row): boolean {
  return row.kind === "file" ? ["active", "waiting", "paused"].includes(row.status) : ["downloading", "paused"].includes(row.status);
}
