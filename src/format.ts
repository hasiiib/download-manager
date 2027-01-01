import type { Download, MediaJob } from "./api";

const UNITS = ["B", "KB", "MB", "GB", "TB"];

export function bytes(value: number | null | undefined, empty = "—"): string {
  if (value == null || !Number.isFinite(value) || value <= 0) return value === 0 ? "0 B" : empty;
  let index = 0;
  let amount = value;
  while (amount >= 1024 && index < UNITS.length - 1) { amount /= 1024; index += 1; }
  const digits = index === 0 ? 0 : amount >= 100 ? 0 : amount >= 10 ? 1 : 2;
  return `${amount.toFixed(digits)} ${UNITS[index]}`;
}

export function speed(value: number): string {
  return value > 0 ? `${bytes(value)}/s` : "";
}

export function duration(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return "";
  const s = Math.round(seconds);
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ${String(s % 60).padStart(2, "0")}s`;
  const h = Math.floor(m / 60);
  if (h < 48) return `${h}h ${String(m % 60).padStart(2, "0")}m`;
  return `${Math.floor(h / 24)}d ${h % 24}h`;
}

export function eta(item: Download): string {
  if (item.status !== "active" || item.downloadSpeed <= 0 || item.totalLength <= 0) return "";
  return duration((item.totalLength - item.completedLength) / item.downloadSpeed);
}

export function percent(item: Download): number {
  if (item.status === "complete") return 100;
  if (item.totalLength <= 0) return 0;
  return Math.min(100, (item.completedLength / item.totalLength) * 100);
}

export function mediaPercent(job: MediaJob): number {
  if (job.status === "complete") return 100;
  return Math.max(0, Math.min(100, job.overallProgress ?? job.progress ?? 0));
}

const dateFormat = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
const fullFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

export function shortDate(unix: number): string {
  if (!unix) return "";
  const date = new Date(unix * 1000);
  const today = new Date();
  if (date.toDateString() === today.toDateString()) {
    return date.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  }
  return dateFormat.format(date);
}

export function fullDate(unix: number): string {
  return unix ? fullFormat.format(new Date(unix * 1000)) : "";
}

export const STATUS_LABEL: Record<string, string> = {
  active: "Downloading",
  waiting: "Queued",
  paused: "Paused",
  complete: "Complete",
  error: "Failed",
  removed: "Stopped",
  interrupted: "Interrupted",
  recovering: "Reconnecting",
  moving: "Moving to folder",
  downloading: "Downloading",
  cancelled: "Stopped",
};

/** Why a download is paused when Namao paused it by itself. */
export function pausedText(item: { offline: boolean; wantsWifi: boolean }): string {
  if (!item.offline) return STATUS_LABEL.paused;
  return item.wantsWifi ? "Waiting for Wi-Fi" : "No internet";
}

export function statusText(item: Download): string {
  if (item.status === "paused") return pausedText(item);
  if (item.status === "active" && item.totalLength === 0 && item.isTorrent) return "Getting metadata";
  if (item.status === "active" && item.completedLength >= item.totalLength && item.totalLength > 0 && item.isTorrent) return "Seeding";
  return STATUS_LABEL[item.status] ?? item.status;
}

export function hostOf(source: string): string {
  if (source.startsWith("magnet:")) return "Magnet link";
  try { return new URL(source).hostname.replace(/^www\./, ""); } catch { return ""; }
}

const VIDEO_HOSTS = /(^|\.)(youtube\.com|youtu\.be|vimeo\.com|dailymotion\.com|twitch\.tv|tiktok\.com|facebook\.com|fb\.watch|instagram\.com|x\.com|twitter\.com|soundcloud\.com|bilibili\.com)$/i;

/** Sites whose pages are videos rather than files. */
export function isVideoPage(url: string): boolean {
  try { return VIDEO_HOSTS.test(new URL(url).hostname); } catch { return false; }
}

export function isUnfinished(status: string): boolean {
  return status === "active" || status === "waiting" || status === "paused" || status === "interrupted" || status === "recovering" || status === "moving" || status === "downloading";
}

export function isFailed(status: string): boolean {
  return status === "error" || status === "removed" || status === "cancelled";
}

/** Expand `file[001-120].jpg` and `img[a-f].png` into individual links (IDM-style batch). */
export function expandPattern(pattern: string, step = 1): string[] {
  const match = pattern.match(/\[([^\]]+)-([^\]]+)\]/);
  if (!match || match.index == null) return [pattern];
  const [whole, from, to] = match;
  const head = pattern.slice(0, match.index);
  const tail = pattern.slice(match.index + whole.length);
  const values: string[] = [];
  const stride = Math.max(1, Math.floor(step));
  if (/^\d+$/.test(from) && /^\d+$/.test(to)) {
    const width = from.length === to.length && from.startsWith("0") ? from.length : 0;
    const a = Number(from), b = Number(to);
    const dir = a <= b ? 1 : -1;
    for (let n = a; dir > 0 ? n <= b : n >= b; n += dir * stride) {
      values.push(width ? String(n).padStart(width, "0") : String(n));
      if (values.length > 1000) break;
    }
  } else if (/^[a-zA-Z]$/.test(from) && /^[a-zA-Z]$/.test(to)) {
    const a = from.charCodeAt(0), b = to.charCodeAt(0);
    const dir = a <= b ? 1 : -1;
    for (let n = a; dir > 0 ? n <= b : n >= b; n += dir * stride) values.push(String.fromCharCode(n));
  } else {
    return [pattern];
  }
  return values.flatMap((value) => expandPattern(head + value + tail, step)).slice(0, 1000);
}

export function extractLinks(text: string): string[] {
  const found = text.match(/(?:https?|ftp|sftp):\/\/[^\s"'<>]+|magnet:\?[^\s"'<>]+/gi) ?? [];
  return [...new Set(found.map((link) => link.replace(/[),.;]+$/, "")))];
}

export function looksLikeDownloadLink(text: string): boolean {
  const value = text.trim();
  if (value.length > 4096 || /\s/.test(value)) return false;
  if (value.startsWith("magnet:?")) return true;
  const extension = linkExtension(value);
  return /[a-z]/.test(extension) && !WEB_PAGES.has(extension);
}

const WEB_PAGES = new Set(["html", "htm", "xhtml", "shtml", "php", "asp", "aspx", "jsp", "cfm", "cgi"]);

/** "https://a.org/b/setup.EXE?x=1" → "exe"; empty when the address doesn't end in a file name. */
function linkExtension(link: string): string {
  if (!/^(https?|ftp):\/\//i.test(link)) return "";
  try { return /[^/]\.([a-z0-9]{2,8})$/i.exec(new URL(link).pathname)?.[1].toLowerCase() ?? ""; } catch { return ""; }
}

/** Often copied to read or share, so these never start by themselves. */
const NOT_STARTED = new Set(["md", "ts", "sh", "txt", "csv", "tex", "ps", "key", "bat", "cmd", "ps1"]);

/** A copied link that is certainly a file to download: a magnet link or one of the known file types, except pictures. */
export function isFileLink(text: string, types: Record<string, string[]>): boolean {
  const value = text.trim();
  if (value.startsWith("magnet:?")) return true;
  const extension = linkExtension(value);
  if (!extension || NOT_STARTED.has(extension)) return false;
  return extension === "torrent" || Object.entries(types).some(([name, list]) => name !== "Images" && list.includes(extension));
}
