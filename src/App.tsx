import { getCurrentWindow } from "@tauri-apps/api/window";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { save } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  ArrowDownToLine, ArrowUpToLine, ChevronDown, ChevronUp, ClipboardPaste, Copy, ExternalLink, FileDown, FolderOpen, Gauge,
  Info, Link2, ListMinus, ListPlus, ListTree, Pause, Play, Puzzle, RotateCcw, Square, Trash2, X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState, type DragEvent, type MouseEvent } from "react";
import {
  api, errorText, on, type Download, type ExtensionContact, type ExternalRequest, type MediaJob, type Queue, type Settings, type Stats, type UpdateInfo,
} from "./api";
import { CompleteCards, type CompleteCard } from "./components/CompleteCards";
import { ContextMenu, type MenuEntry } from "./components/ContextMenu";
import { Details } from "./components/Details";
import { DownloadTable } from "./components/DownloadTable";
import { Sidebar } from "./components/Sidebar";
import { SpeedRiver } from "./components/SpeedRiver";
import { StatusBar } from "./components/StatusBar";
import { Toolbar } from "./components/Toolbar";
import { AddDialog, type AddInitial } from "./dialogs/AddDialog";
import { ShortcutsDialog, UpdateDialog, WelcomeDialog, type UpdatePhase } from "./dialogs/AppDialogs";
import { BatchDialog } from "./dialogs/BatchDialog";
import { GrabberDialog } from "./dialogs/GrabberDialog";
import { ExtensionDialog } from "./dialogs/ExtensionDialog";
import { SchedulerDialog } from "./dialogs/SchedulerDialog";
import { SettingsDialog, type SettingsTab, type Theme } from "./dialogs/SettingsDialog";
import { DeleteDialog, FeedsDialog, TorrentFilesDialog } from "./dialogs/SmallDialogs";
import { bytes, extractLinks, isFileLink, isVideoPage, looksLikeDownloadLink, percent, speed } from "./format";
import { canPause, canResume, canStop, compareRows, fileRow, matchesView, mediaRow, type Row, type SortKey, type View } from "./rows";
import { Empty, Prompt } from "./ui";

type Dialog =
  | { kind: "add"; initial?: AddInitial }
  | { kind: "batch"; links?: string[] }
  | { kind: "grabber"; url?: string; links?: { url: string; text: string }[]; title?: string }
  | { kind: "scheduler"; queueId?: string }
  | { kind: "settings"; tab?: SettingsTab }
  | { kind: "new-queue"; gids?: string[] }
  | { kind: "welcome" }
  | { kind: "extension" }
  | { kind: "speed-limit" }
  | { kind: "shortcuts" }
  | { kind: "feeds" }
  | { kind: "torrent"; gid: string }
  | { kind: "delete"; ids: string[] }
  | { kind: "prompt"; mode: "url" | "limit"; row: Row };

interface Toast { id: number; text: string; tone: "ok" | "error"; action?: { label: string; run: () => void } }

const isMac = navigator.platform.toLowerCase().includes("mac");
const MOD = isMac ? "⌘" : "Ctrl+";
const UPDATE_INTERVAL = 12 * 3600 * 1000;
const OPEN_WHEN_DONE = "namao-open-when-done";
const EXTENSION_TIP = "namao-extension-tip";

function updateGid(update: { phase: UpdatePhase } | null): string | null {
  return update && "gid" in update.phase ? update.phase.gid : null;
}

function readIds(key: string): string[] {
  try { const value = JSON.parse(localStorage.getItem(key) ?? "[]"); return Array.isArray(value) ? value.filter((v) => typeof v === "string") : []; }
  catch { return []; }
}

/** Open this download's file when it finishes (shared with the new download window). */
export function rememberOpenWhenDone(gid: string) {
  localStorage.setItem(OPEN_WHEN_DONE, JSON.stringify([...readIds(OPEN_WHEN_DONE).slice(-200), gid]));
}

/** Quick choices in the speed limit menu, in KB/s. */
const LIMITS = [512, 1024, 2048, 5120, 10240];

function storedTheme(): Theme {
  const value = localStorage.getItem("namao-theme");
  return value === "light" || value === "dark" ? value : "system";
}

export function applyTheme(theme: Theme) {
  const dark = theme === "dark" || (theme === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.dataset.theme = dark ? "dark" : "light";
}

let audioContext: AudioContext | null = null;
function chime() {
  try {
    audioContext ??= new AudioContext();
    const ctx = audioContext;
    const now = ctx.currentTime;
    [659.25, 987.77].forEach((frequency, index) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = "sine";
      osc.frequency.value = frequency;
      const start = now + index * 0.12;
      gain.gain.setValueAtTime(0.0001, start);
      gain.gain.exponentialRampToValueAtTime(0.18, start + 0.02);
      gain.gain.exponentialRampToValueAtTime(0.0001, start + 0.5);
      osc.connect(gain).connect(ctx.destination);
      osc.start(start);
      osc.stop(start + 0.55);
    });
  } catch { /* audio is optional */ }
}

function toBase64(buffer: ArrayBuffer): string {
  const bytesArray = new Uint8Array(buffer);
  let binary = "";
  for (let i = 0; i < bytesArray.length; i += 0x8000) binary += String.fromCharCode(...bytesArray.subarray(i, i + 0x8000));
  return btoa(binary);
}

function typingTarget(target: EventTarget | null): boolean {
  const node = target as HTMLElement | null;
  return Boolean(node && (node.tagName === "INPUT" || node.tagName === "TEXTAREA" || node.tagName === "SELECT" || node.isContentEditable));
}

export default function App() {
  const [downloads, setDownloads] = useState<Download[]>([]);
  const [media, setMedia] = useState<MediaJob[]>([]);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [stats, setStats] = useState<Stats>({ downloadSpeed: 0, uploadSpeed: 0, active: 0 });
  const [engine, setEngine] = useState<{ ok: boolean; message?: string }>({ ok: true });
  const [queues, setQueues] = useState<Queue[]>([]);
  const [update, setUpdate] = useState<{ info: UpdateInfo; phase: UpdatePhase; open: boolean } | null>(null);
  const [cards, setCards] = useState<CompleteCard[]>([]);
  const [view, setView] = useState<View>("all");
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<{ key: SortKey; dir: 1 | -1 }>({ key: "added", dir: -1 });
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [focusId, setFocusId] = useState<string | null>(null);
  const [detailsOpen, setDetailsOpen] = useState(() => localStorage.getItem("namao-details") !== "closed");
  const [narrowNav, setNarrowNav] = useState(() => localStorage.getItem("namao-nav") === "icons");
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [limitMenu, setLimitMenu] = useState<{ x: number; y: number } | null>(null);
  const [extension, setExtension] = useState<ExtensionContact | null>(null);
  const [tipHidden, setTipHidden] = useState(() => localStorage.getItem(EXTENSION_TIP) === "hidden");
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [theme, setTheme] = useState<Theme>(storedTheme);
  const [clipOffer, setClipOffer] = useState<string | null>(null);
  /** The add box is open, so a copied link is probably about to be pasted there. */
  const addingRef = useRef(false);
  addingRef.current = dialog?.kind === "add" || dialog?.kind === "batch";
  const [dropActive, setDropActive] = useState(false);
  const [external, setExternal] = useState<ExternalRequest[]>([]);
  const [loadError, setLoadError] = useState("");

  const settingsRef = useRef<Settings | null>(null);
  const anchorRef = useRef<string | null>(null);
  const historyRef = useRef(new Map<string, number[]>());
  const searchRef = useRef<HTMLInputElement>(null);
  const toastSeq = useRef(0);
  const dragDepth = useRef(0);
  settingsRef.current = settings;
  const updateRef = useRef(update);
  updateRef.current = update;
  const downloadsRef = useRef(downloads);
  downloadsRef.current = downloads;
  const sourcesRef = useRef(new Set<string>());
  sourcesRef.current = new Set([...downloads.map((item) => item.source), ...media.map((job) => job.source)]);

  const toast = useCallback((text: string, tone: "ok" | "error" = "ok", action?: Toast["action"]) => {
    const id = ++toastSeq.current;
    setToasts((list) => [...list.slice(-3), { id, text, tone, action }]);
    window.setTimeout(() => setToasts((list) => list.filter((item) => item.id !== id)), tone === "error" ? 7000 : 4500);
  }, []);

  const fail = useCallback((error: unknown) => toast(errorText(error), "error"), [toast]);

  // ---------------------------------------------------------------- theme
  useEffect(() => {
    applyTheme(theme);
    localStorage.setItem("namao-theme", theme);
    if (theme !== "system") return;
    const query = window.matchMedia("(prefers-color-scheme: dark)");
    const listener = () => applyTheme("system");
    query.addEventListener("change", listener);
    return () => query.removeEventListener("change", listener);
  }, [theme]);

  useEffect(() => { localStorage.setItem("namao-details", detailsOpen ? "open" : "closed"); }, [detailsOpen]);
  useEffect(() => { localStorage.setItem("namao-nav", narrowNav ? "icons" : "full"); }, [narrowNav]);

  // ---------------------------------------------------------------- data + events
  const pullExternal = useCallback(() => {
    api.takeExternal().then((list) => { if (list.length) setExternal((queue) => [...queue, ...list]); }).catch(() => {});
  }, []);

  /** Keep a minute of speeds for each running download, for the chart in its details. */
  const recordSpeeds = useCallback((kind: Row["kind"], running: { id: string; speed: number }[]) => {
    const history = historyRef.current;
    const live = new Set(running.map((item) => item.id));
    for (const { id, speed: value } of running) history.set(id, [...(history.get(id) ?? []).slice(-59), value]);
    for (const id of history.keys()) if (id.startsWith("m:") === (kind === "media") && !live.has(id)) history.delete(id);
  }, []);

  useEffect(() => {
    Promise.all([api.listDownloads(), api.listMedia(), api.getSettings(), api.listQueues()])
      .then(([list, jobs, prefs, lists]) => {
        setDownloads(list); setMedia(jobs); setSettings(prefs); setQueues(lists);
        if (!localStorage.getItem("namao-welcomed") && list.length === 0) setDialog({ kind: "welcome" });
        api.extensionStatus().then(setExtension).catch(() => {});
      })
      .catch((error) => setLoadError(errorText(error)));
    pullExternal();
    const offs = [
      on<Download[]>("downloads-changed", (list) => {
        recordSpeeds("file", list.filter((item) => item.status === "active").map((item) => ({ id: item.gid, speed: item.downloadSpeed })));
        setDownloads(list);
      }),
      on<MediaJob[]>("media-changed", (jobs) => {
        recordSpeeds("media", jobs.filter((job) => job.status === "downloading").map((job) => ({ id: `m:${job.id}`, speed: job.speedBps })));
        setMedia(jobs);
      }),
      on<ExtensionContact>("extension-seen", setExtension),
      on<Stats>("stats", setStats),
      on<{ ok: boolean; message?: string }>("engine-status", setEngine),
      on<Settings>("settings-changed", setSettings),
      // From the new download window: things that need the main window.
      on<string>("open-grabber", (url) => setDialog({ kind: "grabber", url })),
      on<string[]>("open-batch", (links) => setDialog({ kind: "batch", links })),
      on<null>("external-request", pullExternal),
      on<null>("open-add-dialog", () => setDialog((current) => current ?? { kind: "add" })),
      on<Queue[]>("queues-changed", setQueues),
      on<null>("check-updates", () => { void checkUpdates("manual").catch(() => {}); }),
      on<Partial<Download> & { mediaId?: string }>("download-finished", (item) => {
        const gid = item.gid;
        if (gid && gid === updateGid(updateRef.current)) return;
        if (settingsRef.current?.completionSound) chime();
        if (gid && readIds(OPEN_WHEN_DONE).includes(gid)) {
          localStorage.setItem(OPEN_WHEN_DONE, JSON.stringify(readIds(OPEN_WHEN_DONE).filter((id) => id !== gid)));
          api.open(gid).catch(fail);
          return;
        }
        const target = gid ?? item.mediaId;
        if (target && settingsRef.current?.showCompleteWindow !== false) {
          const card: CompleteCard = {
            id: `${target}:${Date.now()}`, kind: gid ? "file" : "media", target, name: item.name ?? "Download",
            size: item.totalLength ?? 0, category: item.category ?? "", torrent: Boolean(item.isTorrent), folder: item.outputDir ?? "",
          };
          setCards((list) => [...list.slice(-2), card]);
        } else {
          toast(`Finished: ${item.name ?? "download"}`, "ok", gid ? { label: "Show", run: () => { api.openFolder(gid).catch(fail); } } : undefined);
        }
      }),
      on<Download>("download-failed", (item) => {
        if (item.gid === updateGid(updateRef.current)) return;
        toast(`${item.name}: ${item.error ?? "download failed"}`, "error");
      }),
    ];
    return () => { offs.forEach((off) => off()); };
    // checkUpdates is stable; it reads current state through refs.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pullExternal, recordSpeeds, toast, fail]);

  // ---------------------------------------------------------------- updates
  /** Fetch the installer. `show` opens the update window to follow it. */
  const downloadUpdate = useCallback(async (info?: UpdateInfo, show = true) => {
    const target = info ?? updateRef.current?.info;
    if (!target) return;
    if (!target.assetUrl) {
      openUrl(target.pageUrl).catch(fail);
      setUpdate(null);
      return;
    }
    try {
      // Earlier copies of the installer share its name. Always fetch it fresh
      // over them, and let the engine check it against GitHub's checksum.
      const earlier = downloadsRef.current.filter((item) => item.source === target.assetUrl && item.status !== "active").map((item) => item.gid);
      if (earlier.length) await api.remove(earlier, false).catch(() => 0);
      const item = await api.addDownload(target.assetUrl, {
        fileName: target.assetName, category: "Programs", duplicate: "overwrite",
        checksum: target.sha256 ? `sha-256=${target.sha256}` : "",
      });
      setUpdate({ info: target, phase: { kind: "downloading", gid: item.gid, progress: 0 }, open: show });
    } catch (error) {
      setUpdate({ info: target, phase: { kind: "failed", message: errorText(error) }, open: show });
    }
  }, [fail]);

  /**
   * "auto": the regular check in the background. "manual": from the tray menu,
   * answers in a window. "inline": from Settings, which shows the answer itself.
   * Resolves with what GitHub has; rejects when it can't be reached.
   */
  const checkUpdates = useCallback(async (mode: "auto" | "manual" | "inline"): Promise<UpdateInfo> => {
    const current = updateRef.current;
    if (current && (current.phase.kind === "downloading" || current.phase.kind === "preparing" || current.phase.kind === "ready")) {
      if (mode === "manual") setUpdate({ ...current, open: true });
      return current.info;
    }
    let info: UpdateInfo;
    try {
      info = await api.checkForUpdate();
    } catch (error) {
      if (mode === "manual") toast(`Couldn't check for updates: ${errorText(error)}`, "error");
      throw error;
    }
    localStorage.setItem("namao-update-checked", String(Date.now()));
    if (!info.available) {
      if (mode === "manual") toast(`You have the latest version (Namao ${info.current})`);
      if (current?.phase.kind === "offer") setUpdate(null);
      return info;
    }
    if (mode === "auto") {
      if (localStorage.getItem("namao-skip-version") === info.version) return info;
      if (settingsRef.current?.autoUpdate && info.assetUrl) { await downloadUpdate(info, false); return info; }
    }
    setUpdate({ info, phase: { kind: "offer" }, open: mode !== "inline" });
    return info;
  }, [toast, downloadUpdate]);

  useEffect(() => {
    if (!settings?.checkUpdates) return;
    const run = () => { checkUpdates("auto").catch(() => {}); };
    const first = window.setTimeout(run, 3500);
    const timer = window.setInterval(run, UPDATE_INTERVAL);
    return () => { window.clearTimeout(first); window.clearInterval(timer); };
  }, [settings?.checkUpdates, checkUpdates]);

  // Follow the installer download, then get it ready to install.
  useEffect(() => {
    if (update?.phase.kind !== "downloading") return;
    const gid = update.phase.gid;
    const item = downloads.find((entry) => entry.gid === gid);
    if (!item) return;
    if (item.status === "complete") {
      const show = update.open;
      setUpdate({ ...update, phase: { kind: "preparing", gid } });
      api.prepareUpdate(gid)
        // Ready: offer the restart now, whether it was downloaded automatically or not.
        .then(() => setUpdate((current) => current && { ...current, phase: { kind: "ready", gid }, open: true }))
        .catch((error) => setUpdate((current) => current && { ...current, phase: { kind: "failed", message: errorText(error) }, open: show || true }));
      return;
    }
    if (item.status === "error" || item.status === "removed") {
      setUpdate({ ...update, phase: { kind: "failed", message: item.error ?? "The download stopped" }, open: true });
      return;
    }
    const progress = percent(item);
    if (Math.floor(progress) !== Math.floor(update.phase.progress)) setUpdate({ ...update, phase: { kind: "downloading", gid, progress } });
  }, [downloads, update]);

  /** Restart into the prepared update; if that fails, say so in the update window. */
  const restartToUpdate = useCallback(() => {
    api.applyUpdate().catch((error) => {
      setUpdate((current) => current && { ...current, phase: { kind: "failed", message: errorText(error) }, open: true });
    });
  }, []);

  const ask = useCallback((next: Dialog) => {
    setDialog((current) => current ?? next);
    api.showMain().catch(() => {});
  }, []);

  // Requests from the browser extension. Those with nothing left to ask start
  // right away; the others open a window one at a time. With "Always ask"
  // turned off nothing opens: files go to their folder, videos in the best quality.
  useEffect(() => {
    if (!settings || !external.length) return;
    const asks = settings.confirmBrowserDownloads;
    const barePage = (item: ExternalRequest) => item.kind === "download" && !item.referrer && !item.fileName && isVideoPage(item.url);
    const quiet = (item: ExternalRequest) => item.kind === "links" ? false
      : item.kind === "media" ? Boolean(item.format) || !asks
      : item.kind === "download" && !asks;
    const index = external.findIndex((item) => quiet(item) || !dialog);
    if (index < 0) return;
    const next = external[index];
    // More may have arrived since this render, so only take this one out.
    setExternal((queue) => queue.filter((item) => item !== next));
    const video: Dialog = { kind: "add", initial: { url: next.url, video: true, fromBrowser: true } };
    if (next.kind === "media" || (next.kind === "download" && !asks && barePage(next))) {
      if (!quiet(next)) { ask(video); return; }
      api.startMedia({
        source: next.url, title: next.pageTitle, format: next.format || "best", playlist: false, playlistItems: [],
        downloadDir: null, subtitles: false, cookiesBrowser: "",
      }).then((job) => toast(`Downloading ${job.title || "video"}`)).catch((error) => asks ? ask(video) : fail(error));
      return;
    }
    if (next.kind === "links") { ask({ kind: "grabber", links: next.links, title: next.pageTitle || next.pageUrl, url: next.pageUrl }); return; }
    if (!quiet(next)) {
      ask({ kind: "add", initial: {
        url: next.url, referrer: next.referrer, cookies: next.cookies, userAgent: next.userAgent,
        fileName: next.fileName, fileSize: next.fileSize, fromBrowser: true,
      } });
      return;
    }
    api.addDownload(next.url, { referer: next.referrer, cookie: next.cookies, userAgent: next.userAgent, fileName: next.fileName })
      .then((item) => toast(`Downloading ${item.name}`))
      .catch(fail);
  }, [dialog, external, settings, toast, fail, ask]);

  // ---------------------------------------------------------------- clipboard watcher
  useEffect(() => {
    if (!settings?.clipboardMonitor) { setClipOffer(null); return; }
    let last: string | null = null;
    let stopped = false;
    const check = async () => {
      let text = "";
      try { text = (await readText())?.trim() ?? ""; }
      // Nothing copied yet, or a picture: the next link is new.
      catch { if (!stopped) last ??= ""; return; }
      if (stopped) return;
      if (last === null) { last = text; return; }
      if (text === last) return;
      last = text;
      if (!looksLikeDownloadLink(text) && !isVideoPage(text)) return;
      if (sourcesRef.current.has(text)) return;
      // The "new download" window asks about it above all other windows. With
      // asking turned off files start right away, and anything less certain,
      // like a video page, is only offered inside the main window.
      const direct = settings.confirmBrowserDownloads || isFileLink(text, settings.categoryExtensions);
      if (!direct || addingRef.current) { setClipOffer(text); return; }
      setClipOffer(null);
      api.submitLinks([text]).catch(() => setClipOffer(text));
    };
    void check();
    const timer = window.setInterval(check, 1500);
    return () => { stopped = true; window.clearInterval(timer); };
  }, [settings?.clipboardMonitor, settings?.confirmBrowserDownloads, settings?.categoryExtensions]);

  // ---------------------------------------------------------------- rows
  const allRows = useMemo(() => [...downloads.map(fileRow), ...media.map(mediaRow)], [downloads, media]);
  const rowById = useMemo(() => new Map(allRows.map((row) => [row.id, row])), [allRows]);

  const membership = useMemo(() => new Map(queues.flatMap((queue) => queue.gids.map((gid) => [gid, queue.id] as const))), [queues]);
  const viewQueue = view.startsWith("queue:") ? queues.find((queue) => queue.id === view.slice(6)) ?? null : null;
  const queueOrder = useMemo(() => viewQueue ? new Map(viewQueue.gids.map((gid, index) => [gid, index])) : null, [viewQueue]);

  // A queue that was deleted leaves its view.
  useEffect(() => { if (view.startsWith("queue:") && queues.length && !viewQueue) setView("all"); }, [view, queues, viewQueue]);

  const rows = useMemo(() => {
    const needle = search.trim().toLowerCase();
    const list = allRows.filter((row) => matchesView(row, view, membership)
      && (!needle || row.name.toLowerCase().includes(needle) || row.host.toLowerCase().includes(needle)
        || (row.file?.source ?? row.media?.source ?? "").toLowerCase().includes(needle)));
    if (queueOrder) return list.sort((a, b) => (queueOrder.get(a.id) ?? 1e9) - (queueOrder.get(b.id) ?? 1e9));
    return list.sort((a, b) => compareRows(a, b, sort.key) * sort.dir || (b.addedAt - a.addedAt));
  }, [allRows, view, search, sort, membership, queueOrder]);

  const categories = useMemo(() => Object.keys(settings?.categoryExtensions ?? {}), [settings]);

  const counts = useMemo(() => {
    const result: Record<string, number> = {};
    const views: View[] = ["all", "unfinished", "finished", "failed", "torrents", ...categories.map((name) => `cat:${name}` as View)];
    for (const key of views) result[key] = 0;
    for (const row of allRows) for (const key of views) if (matchesView(row, key, membership)) result[key] += 1;
    for (const queue of queues) result[`queue:${queue.id}`] = queue.gids.length;
    return result;
  }, [allRows, categories, membership, queues]);

  const remaining = useMemo(() => allRows.reduce((sum, row) =>
    row.status === "active" || row.status === "downloading" ? sum + Math.max(0, row.size - row.done) : sum, 0), [allRows]);

  // Keep the selection to rows that still exist.
  useEffect(() => {
    setSelected((current) => {
      const next = new Set([...current].filter((id) => rowById.has(id)));
      return next.size === current.size ? current : next;
    });
  }, [rowById]);

  const selectedRows = useMemo(() => [...selected].map((id) => rowById.get(id)).filter(Boolean) as Row[], [selected, rowById]);
  const focusRow = (focusId && selected.has(focusId) ? rowById.get(focusId) : undefined) ?? selectedRows[0];

  // Read through refs so the handler stays the same and rows don't redraw every second.
  const rowsRef = useRef(rows);
  rowsRef.current = rows;
  const selectedRef = useRef(selected);
  selectedRef.current = selected;
  const select = useCallback((row: Row, event: MouseEvent) => {
    const rows = rowsRef.current;
    const selected = selectedRef.current;
    const toggle = isMac ? event.metaKey : event.ctrlKey;
    if (event.shiftKey && anchorRef.current) {
      const ids = rows.map((item) => item.id);
      const a = ids.indexOf(anchorRef.current), b = ids.indexOf(row.id);
      if (a >= 0 && b >= 0) {
        const range = ids.slice(Math.min(a, b), Math.max(a, b) + 1);
        setSelected(new Set(toggle ? [...selected, ...range] : range));
        setFocusId(row.id);
        return;
      }
    }
    anchorRef.current = row.id;
    setFocusId(row.id);
    if (toggle) {
      const next = new Set(selected);
      if (next.has(row.id)) next.delete(row.id); else next.add(row.id);
      setSelected(next);
    } else if (!(selected.has(row.id) && event.button === 2)) {
      setSelected(new Set([row.id]));
    }
  }, []);

  const showMenu = useCallback((_: Row, x: number, y: number) => setMenu({ x, y }), []);

  // ---------------------------------------------------------------- actions
  const act = useCallback(async (action: "pause" | "resume" | "cancel", targets: Row[]) => {
    const check = action === "pause" ? canPause : action === "resume" ? canResume : canStop;
    const eligible = targets.filter(check);
    const gids = eligible.filter((row) => row.kind === "file").map((row) => row.id);
    const jobs = eligible.filter((row) => row.kind === "media").map((row) => row.media!.id);
    try {
      if (gids.length) await api.control(gids, action);
      for (const id of jobs) await api.controlMedia(id, action);
    } catch (error) { fail(error); }
  }, [fail]);

  const removeRows = useCallback(async (ids: string[], deleteFiles: boolean) => {
    const gids = ids.filter((id) => !id.startsWith("m:"));
    const jobs = ids.filter((id) => id.startsWith("m:")).map((id) => id.slice(2));
    try {
      let removed = 0;
      if (gids.length) removed += await api.remove(gids, deleteFiles);
      if (jobs.length) { removed += await api.removeMedia(jobs, deleteFiles); setMedia(await api.listMedia()); }
      setSelected(new Set());
      toast(`${deleteFiles ? "Deleted" : "Removed"} ${removed} download${removed === 1 ? "" : "s"}`);
    } catch (error) { fail(error); }
  }, [toast, fail]);

  const openRow = useCallback((row: Row) => {
    if (row.status !== "complete") { setFocusId(row.id); setDetailsOpen(true); return; }
    (row.kind === "file" ? api.open(row.id) : api.openMedia(row.media!.id, false)).catch(fail);
  }, [fail]);

  const openFolder = useCallback((row: Row) => {
    (row.kind === "file" ? api.openFolder(row.id) : api.openMedia(row.media!.id, true)).catch(fail);
  }, [fail]);

  const clearFinished = useCallback(async () => {
    try {
      const count = await api.clearFinished(false) + await api.clearFinishedMedia(false);
      setMedia(await api.listMedia());
      toast(count ? `Cleared ${count} finished download${count === 1 ? "" : "s"}` : "Nothing to clear");
    } catch (error) { fail(error); }
  }, [toast, fail]);

  /** 0 turns the limit off. */
  const limitSpeed = useCallback(async (kib: number) => {
    try {
      const next = await api.setSpeedLimiter(kib > 0, kib > 0 ? kib : undefined);
      setSettings(next);
      toast(next.speedLimiterEnabled ? `Speed limited to ${bytes(next.speedLimitKib * 1024)}/s` : "Speed limit off");
    } catch (error) { fail(error); }
  }, [toast, fail]);

  const handleLinks = useCallback((links: string[]) => {
    if (!links.length) return;
    setDialog(links.length > 1 ? { kind: "batch", links } : { kind: "add", initial: { url: links[0] } });
  }, []);

  const pasteLinks = useCallback(async () => {
    try {
      const text = (await readText()) ?? "";
      const links = extractLinks(text);
      if (links.length) handleLinks(links); else setDialog({ kind: "add" });
    } catch { setDialog({ kind: "add" }); }
  }, [handleLinks]);

  const copyAddresses = useCallback(async (targets: Row[]) => {
    const text = targets.map((row) => row.file?.source ?? row.media?.source ?? "").filter(Boolean).join("\n");
    await writeText(text);
    toast(targets.length === 1 ? "Address copied" : `${targets.length} addresses copied`);
  }, [toast]);

  const exportLinks = useCallback(async (targets: Row[]) => {
    const path = await save({ defaultPath: "namao-links.txt", filters: [{ name: "Text", extensions: ["txt"] }] });
    if (!path) return;
    try {
      const count = await api.exportLinks(path, targets.filter((row) => row.kind === "file").map((row) => row.id));
      toast(`Saved ${count} link${count === 1 ? "" : "s"}`);
    } catch (error) { fail(error); }
  }, [toast, fail]);

  const askDelete = useCallback((targets: Row[]) => {
    if (targets.length) setDialog({ kind: "delete", ids: targets.map((row) => row.id) });
  }, []);

  const toolbarQueue = viewQueue ?? queues.find((queue) => queue.id === "main") ?? queues[0];
  const queueRunning = Boolean(toolbarQueue && (toolbarQueue.state === "running" || toolbarQueue.state === "power_pending"));

  const startQueue = useCallback(async (queue: Queue | undefined) => {
    if (!queue) return;
    if (!queue.gids.length) { setDialog({ kind: "scheduler", queueId: queue.id }); toast(`${queue.name} is empty. Add downloads to it first.`); return; }
    try { setQueues(await api.startQueue(queue.id)); toast(`Started ${queue.name}`); } catch (error) { fail(error); }
  }, [toast, fail]);

  const stopQueue = useCallback(async (queue: Queue | undefined) => {
    if (!queue) return;
    try { setQueues(await api.stopQueue(queue.id)); toast(`Stopped ${queue.name}`); } catch (error) { fail(error); }
  }, [toast, fail]);

  const addToQueue = useCallback(async (queue: Queue, targets: Row[]) => {
    const gids = targets.filter((row) => row.kind === "file" && row.status !== "complete").map((row) => row.id);
    if (!gids.length) return;
    try {
      setQueues(await api.addToQueue(queue.id, gids));
      toast(gids.length === 1 ? `Added to ${queue.name}` : `Added ${gids.length} downloads to ${queue.name}`);
    } catch (error) { fail(error); }
  }, [toast, fail]);

  // ---------------------------------------------------------------- keyboard
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (dialog || menu || limitMenu) return;
      const mod = isMac ? event.metaKey : event.ctrlKey;
      const key = event.key.toLowerCase();
      if (mod && key === "n") { event.preventDefault(); setDialog({ kind: "add" }); return; }
      if (mod && key === ",") { event.preventDefault(); setDialog({ kind: "settings" }); return; }
      if (mod && key === "j") { event.preventDefault(); setDialog({ kind: "scheduler", queueId: viewQueue?.id }); return; }
      if (mod && key === "f") { event.preventDefault(); searchRef.current?.focus(); searchRef.current?.select(); return; }
      if (mod && key === "b") { event.preventDefault(); setNarrowNav((value) => !value); return; }
      if (typingTarget(event.target)) {
        if (event.key === "Escape" && event.target === searchRef.current) { setSearch(""); searchRef.current?.blur(); }
        return;
      }
      if (event.key === "?") { event.preventDefault(); setDialog({ kind: "shortcuts" }); return; }
      if (mod && key === "v") { event.preventDefault(); void pasteLinks(); return; }
      if (mod && key === "a") { event.preventDefault(); setSelected(new Set(rows.map((row) => row.id))); return; }
      if (event.key === "Delete" || (isMac && event.key === "Backspace" && event.metaKey)) { event.preventDefault(); askDelete(selectedRows); return; }
      if (event.key === "Escape") { setSelected(new Set()); return; }
      if (event.key === "Enter" && focusRow) { event.preventDefault(); openRow(focusRow); return; }
      if (key === "i" && !mod) { setDetailsOpen((value) => !value); return; }
      if (event.key === " " && selectedRows.length) {
        event.preventDefault();
        if (selectedRows.some(canPause)) void act("pause", selectedRows); else void act("resume", selectedRows);
        return;
      }
      if ((event.key === "ArrowDown" || event.key === "ArrowUp") && rows.length) {
        event.preventDefault();
        const index = focusRow ? rows.findIndex((row) => row.id === focusRow.id) : -1;
        const next = rows[Math.max(0, Math.min(rows.length - 1, index + (event.key === "ArrowDown" ? 1 : -1)))];
        if (!next) return;
        if (event.shiftKey) setSelected(new Set([...selected, next.id])); else { setSelected(new Set([next.id])); anchorRef.current = next.id; }
        setFocusId(next.id);
        document.querySelector(`[data-row-id="${CSS.escape(next.id)}"]`)?.scrollIntoView({ block: "nearest" });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [dialog, menu, limitMenu, rows, selected, selectedRows, focusRow, pasteLinks, askDelete, openRow, act, viewQueue]);

  // ---------------------------------------------------------------- window title
  useEffect(() => {
    const title = stats.active ? `Namao – ${stats.active} downloading at ${speed(stats.downloadSpeed) || "0 B/s"}` : "Namao";
    getCurrentWindow().setTitle(title).catch(() => {});
  }, [stats.active, stats.downloadSpeed]);

  // ---------------------------------------------------------------- drag and drop
  const onDragEnter = (event: DragEvent) => { event.preventDefault(); dragDepth.current += 1; setDropActive(true); };
  const onDragLeave = (event: DragEvent) => { event.preventDefault(); dragDepth.current = Math.max(0, dragDepth.current - 1); if (!dragDepth.current) setDropActive(false); };
  const onDrop = async (event: DragEvent) => {
    event.preventDefault();
    dragDepth.current = 0;
    setDropActive(false);
    const files = [...event.dataTransfer.files];
    if (files.length) {
      const textLinks: string[] = [];
      for (const file of files) {
        try {
          if (/\.(torrent|metalink|meta4)$/i.test(file.name)) {
            if (file.size > 32 * 1024 * 1024) { toast(`${file.name} is too large`, "error"); continue; }
            const item = await api.addMetadataBytes(file.name, toBase64(await file.arrayBuffer()));
            toast(`Added ${item.name}`);
          } else if (/\.(txt|lst|csv|html?)$/i.test(file.name) && file.size < 8 * 1024 * 1024) {
            textLinks.push(...extractLinks(await file.text()));
          } else {
            toast(`${file.name}: drop a .torrent, .metalink or a text file with links`, "error");
          }
        } catch (error) { fail(error); }
      }
      if (textLinks.length) handleLinks([...new Set(textLinks)]);
      return;
    }
    const text = event.dataTransfer.getData("text/uri-list") || event.dataTransfer.getData("text/plain");
    const links = extractLinks(text);
    if (links.length) handleLinks(links); else toast("No link found in what you dropped", "error");
  };

  // ---------------------------------------------------------------- context menu
  const menuItems = useMemo((): MenuEntry[] => {
    const target = focusRow;
    if (!target) return [];
    const many = selectedRows.length > 1;
    const files = selectedRows.filter((row) => row.kind === "file");
    const memberOf = viewQueue && viewQueue.gids.includes(target.id) ? viewQueue : null;
    const queueable = !memberOf && target.kind === "file" && target.status === "waiting" && !many;
    const liveFile = target.kind === "file" && ["active", "waiting", "paused"].includes(target.status);
    const entries: MenuEntry[] = [
      { label: "Open", icon: <ExternalLink size={14} />, onSelect: () => openRow(target), disabled: target.status !== "complete" || many, shortcut: "↵" },
      { label: "Show in folder", icon: <FolderOpen size={14} />, onSelect: () => openFolder(target), disabled: many },
      "separator",
      { label: "Resume", icon: <Play size={14} />, onSelect: () => act("resume", selectedRows), disabled: !selectedRows.some(canResume) },
      { label: "Pause", icon: <Pause size={14} />, onSelect: () => act("pause", selectedRows), disabled: !selectedRows.some(canPause) },
      { label: "Stop", icon: <Square size={13} />, onSelect: () => act("cancel", selectedRows), disabled: !selectedRows.some(canStop) },
      {
        label: "Download again", icon: <RotateCcw size={14} />, disabled: many || target.kind !== "file" || !["complete", "error", "removed", "interrupted"].includes(target.status),
        onSelect: () => api.retry(target.id).then((item) => toast(`Downloading ${item.name} again`)).catch(fail),
      },
    ];
    if (memberOf && !many) {
      const move = (direction: "top" | "up" | "down" | "bottom") => api.moveInQueue(memberOf.id, target.id, direction).then(setQueues).catch(fail);
      entries.push("separator",
        { label: "Move to top of queue", icon: <ArrowUpToLine size={14} />, onSelect: () => move("top") },
        { label: "Move up", icon: <ChevronUp size={14} />, onSelect: () => move("up") },
        { label: "Move down", icon: <ChevronDown size={14} />, onSelect: () => move("down") },
        { label: "Move to end of queue", icon: <ArrowDownToLine size={14} />, onSelect: () => move("bottom") });
    }
    if (queueable) {
      entries.push("separator",
        { label: "Move to top of queue", icon: <ArrowUpToLine size={14} />, onSelect: () => api.moveQueued(target.id, "top").catch(fail) },
        { label: "Move up", icon: <ChevronUp size={14} />, onSelect: () => api.moveQueued(target.id, "up").catch(fail) },
        { label: "Move down", icon: <ChevronDown size={14} />, onSelect: () => api.moveQueued(target.id, "down").catch(fail) },
        { label: "Move to end of queue", icon: <ArrowDownToLine size={14} />, onSelect: () => api.moveQueued(target.id, "bottom").catch(fail) });
    }
    const queueTargets = files.filter((row) => row.status !== "complete");
    if (queueTargets.length) {
      entries.push("separator");
      for (const queue of queues.slice(0, 6)) {
        if (queueTargets.every((row) => membership.get(row.id) === queue.id)) continue;
        entries.push({ label: `Add to ${queue.name}`, icon: <ListPlus size={14} />, onSelect: () => addToQueue(queue, queueTargets) });
      }
      entries.push({ label: "Add to a new queue…", icon: <ListPlus size={14} />, onSelect: () => setDialog({ kind: "new-queue", gids: queueTargets.map((row) => row.id) }) });
      const inQueue = files.filter((row) => membership.has(row.id));
      if (inQueue.length) {
        entries.push({
          label: "Remove from queue", icon: <ListMinus size={14} />,
          onSelect: () => api.removeFromQueue(inQueue.map((row) => row.id)).then(setQueues).catch(fail),
        });
      }
    }
    entries.push("separator",
      { label: many ? "Copy addresses" : "Copy address", icon: <Copy size={14} />, onSelect: () => copyAddresses(selectedRows) });
    if (target.kind === "file" && !many) {
      entries.push(
        { label: "Refresh address…", icon: <Link2 size={14} />, onSelect: () => setDialog({ kind: "prompt", mode: "url", row: target }), disabled: target.torrent || target.status === "complete" },
        { label: "Speed limit…", icon: <Gauge size={14} />, onSelect: () => setDialog({ kind: "prompt", mode: "limit", row: target }), disabled: !liveFile },
      );
      if (target.torrent) entries.push({ label: "Choose files…", icon: <ListTree size={14} />, onSelect: () => setDialog({ kind: "torrent", gid: target.id }), disabled: !liveFile });
    }
    if (files.length) entries.push({ label: "Export links…", icon: <FileDown size={14} />, onSelect: () => exportLinks(files) });
    entries.push(
      { label: "Details", icon: <Info size={14} />, onSelect: () => setDetailsOpen(true), shortcut: "I" },
      "separator",
      { label: many ? `Delete ${selectedRows.length} downloads…` : "Delete…", icon: <Trash2 size={14} />, danger: true, onSelect: () => askDelete(selectedRows), shortcut: isMac ? "⌘⌫" : "Del" },
    );
    return entries;
  }, [focusRow, selectedRows, openRow, openFolder, act, toast, fail, copyAddresses, exportLinks, askDelete, viewQueue, queues, membership, addToQueue]);

  // ---------------------------------------------------------------- render
  if (!settings) {
    return (
      <div className="boot">
        {loadError ? <><h1>Namao couldn't start</h1><p>{loadError}</p></> : <div className="boot-flow" aria-label="Loading" />}
      </div>
    );
  }

  const limiterOn = Boolean(settings.speedLimiterEnabled);
  const openLimiter = (event: MouseEvent) => {
    const box = event.currentTarget.getBoundingClientRect();
    setLimitMenu({ x: box.left, y: box.bottom + 4 });
  };
  const limitItems: MenuEntry[] = [
    { label: "No limit", checked: !limiterOn, onSelect: () => limitSpeed(0) },
    "separator",
    ...[...new Set([...LIMITS, settings.speedLimitKib])].sort((a, b) => a - b).map((kib): MenuEntry => (
      { label: `${bytes(kib * 1024)}/s`, checked: limiterOn && settings.speedLimitKib === kib, onSelect: () => limitSpeed(kib) }
    )),
    "separator",
    { label: "Other speed…", icon: <Gauge size={14} />, onSelect: () => setDialog({ kind: "speed-limit" }) },
  ];
  const limitText = `${bytes(settings.speedLimitKib * 1024)}/s`;
  const hasFinished = allRows.some((row) => row.status === "complete");
  const viewName = view === "all" ? "" : view;
  const updateBadge = update && !update.open ? update : null;

  const empty = search ? (
    <Empty icon={<X size={22} />} title={`Nothing matches "${search}"`}><button onClick={() => setSearch("")}>Clear search</button></Empty>
  ) : allRows.length === 0 ? (
    <Empty icon={<ClipboardPaste size={24} />} title="Add your first download">
      <p>Paste a link with {MOD}V or drop it here. Files, torrents and video pages all work.</p>
      <div className="button-row">
        <button className="primary" onClick={() => setDialog({ kind: "add" })}>Add URL</button>
        {extension?.lastSeen === 0 && <button onClick={() => setDialog({ kind: "extension" })}><Puzzle size={15} />Add to your browser</button>}
      </div>
    </Empty>
  ) : viewQueue ? (
    <Empty icon={<ListPlus size={22} />} title={`${viewQueue.name} is empty`}>
      <p>Choose "Download later" when you add a link, or right-click downloads and add them to this queue.</p>
      <div className="button-row"><button onClick={() => setDialog({ kind: "scheduler", queueId: viewQueue.id })}>Open scheduler</button></div>
    </Empty>
  ) : (
    <Empty icon={<ClipboardPaste size={22} />} title={viewName === "failed" ? "No failed downloads" : "Nothing here yet"} />
  );

  return (
    <div className={`app${detailsOpen && focusRow ? " with-details" : ""}${narrowNav ? " nav-narrow" : ""}`}
      onDragEnter={onDragEnter} onDragOver={(event) => event.preventDefault()} onDragLeave={onDragLeave} onDrop={onDrop}>
      <Sidebar view={view} counts={counts} categories={categories} queues={queues}
        onView={(next) => { setView(next); setSelected(new Set()); }}
        onTool={(tool) => setDialog(tool === "scheduler" ? { kind: "scheduler", queueId: viewQueue?.id } : { kind: tool })}
        onNewQueue={() => setDialog({ kind: "new-queue" })} narrow={narrowNav} onNarrow={setNarrowNav} />
      <main className="main">
        <Toolbar
          canResume={selectedRows.some(canResume)} canPause={selectedRows.some(canPause)} canStop={selectedRows.some(canStop)}
          canDelete={selectedRows.length > 0} hasFinished={hasFinished}
          queueName={toolbarQueue?.name ?? "queue"} queueRunning={queueRunning}
          search={search} searchRef={searchRef} onSearch={setSearch}
          onAdd={() => setDialog({ kind: "add" })}
          onResume={() => act("resume", selectedRows)} onPause={() => act("pause", selectedRows)} onStop={() => act("cancel", selectedRows)}
          onDelete={() => askDelete(selectedRows)} onClearFinished={clearFinished}
          onStartAll={() => api.controlAll("resume").then((n) => toast(n ? `Resumed ${n}` : "Nothing to resume")).catch(fail)}
          onPauseAll={() => api.controlAll("pause").then((n) => toast(n ? `Paused ${n}` : "Nothing is running")).catch(fail)}
          onStartQueue={() => startQueue(toolbarQueue)} onStopQueue={() => stopQueue(toolbarQueue)}
          onScheduler={() => setDialog({ kind: "scheduler", queueId: viewQueue?.id })}
          onGrabber={() => setDialog({ kind: "grabber" })} onSettings={() => setDialog({ kind: "settings" })} />

        <SpeedRiver stats={stats} remaining={remaining} limiter={limiterOn ? limitText : null} onLimiter={openLimiter} />

        {!engine.ok && (
          <div className="banner error">
            <span>The download engine stopped{engine.message ? `: ${engine.message}` : ""}. Namao restarts it automatically.</span>
            <button onClick={() => api.checkEngine().then((v) => toast(v)).catch(fail)}>Check now</button>
          </div>
        )}
        {updateBadge && (
          <div className="banner accent">
            <span className="truncate">{updateBadge.phase.kind === "ready" ? `Namao ${updateBadge.info.version} is ready. It installs when you quit Namao, or restart now.` : updateBadge.phase.kind === "preparing" ? `Getting Namao ${updateBadge.info.version} ready…` : updateBadge.phase.kind === "downloading" ? `Downloading Namao ${updateBadge.info.version}…` : `Namao ${updateBadge.info.version} is available`}</span>
            {updateBadge.phase.kind === "ready"
              ? <button className="primary" onClick={restartToUpdate}>Restart now</button>
              : <button className="primary" onClick={() => setUpdate({ ...updateBadge, open: true })}>Details</button>}
            {updateBadge.phase.kind === "offer" && <button className="icon-button" aria-label="Dismiss" onClick={() => setUpdate(null)}><X size={15} /></button>}
          </div>
        )}
        {extension?.lastSeen === 0 && !tipHidden && allRows.length > 0 && settings.browserIntegration && (
          <div className="banner accent">
            <Puzzle size={15} />
            <span className="truncate">Get a download button on videos and send browser downloads here.</span>
            <button className="primary" onClick={() => setDialog({ kind: "extension" })}>Add to your browser</button>
            <button className="icon-button" aria-label="Dismiss" onClick={() => { localStorage.setItem(EXTENSION_TIP, "hidden"); setTipHidden(true); }}><X size={15} /></button>
          </div>
        )}
        {clipOffer && (
          <div className="banner">
            <ClipboardPaste size={15} />
            <span className="truncate">Copied: <strong>{clipOffer}</strong></span>
            <button className="primary" onClick={() => { handleLinks([clipOffer]); setClipOffer(null); }}>Download</button>
            <button className="icon-button" aria-label="Dismiss" onClick={() => setClipOffer(null)}><X size={15} /></button>
          </div>
        )}

        <DownloadTable rows={rows} selected={selected} sort={sort} queueOrder={queueOrder}
          onSort={(key) => setSort((current) => current.key === key ? { key, dir: current.dir === 1 ? -1 : 1 } : { key, dir: key === "name" ? 1 : -1 })}
          onSelect={select} onOpen={openRow} onMenu={showMenu} empty={empty} />

        {detailsOpen && focusRow && (
          <Details row={focusRow} history={[...(historyRef.current.get(focusRow.id) ?? [])]} onClose={() => setDetailsOpen(false)} onToast={toast}
            onPrompt={(mode, row) => setDialog({ kind: "prompt", mode, row })} onChooseFiles={(gid) => setDialog({ kind: "torrent", gid })} />
        )}

        <StatusBar stats={stats} engine={engine} limiter={limiterOn ? limitText : null} queues={queues} clipboard={settings.clipboardMonitor}
          shown={rows.length} total={allRows.length} onLimiter={openLimiter} onQueue={(id) => setDialog({ kind: "scheduler", queueId: id })}
          onEngine={() => api.checkEngine().then((v) => toast(v)).catch(fail)} />
      </main>

      {menu && focusRow && <ContextMenu x={menu.x} y={menu.y} items={menuItems} onClose={() => setMenu(null)} />}
      {limitMenu && <ContextMenu x={limitMenu.x} y={limitMenu.y} items={limitItems} onClose={() => setLimitMenu(null)} />}

      {dialog?.kind === "add" && (
        <AddDialog initial={dialog.initial} settings={settings} categories={categories} queues={queues} onClose={() => setDialog(null)} onToast={toast}
          onSettings={setSettings}
          onAdded={(item, openWhenDone) => {
            setSelected(new Set([item.gid])); setFocusId(item.gid);
            if (openWhenDone) rememberOpenWhenDone(item.gid);
            api.listQueues().then(setQueues).catch(() => {});
          }}
          onVideo={(job) => {
            setSelected(new Set([`m:${job.id}`])); setFocusId(`m:${job.id}`);
            api.listMedia().then(setMedia).catch(() => {});
          }}
          onGrab={(url) => setDialog({ kind: "grabber", url })}
          onBatch={(links) => setDialog({ kind: "batch", links })} />
      )}
      {dialog?.kind === "batch" && <BatchDialog initial={dialog.links} settings={settings} categories={categories} onClose={() => setDialog(null)} onToast={toast} />}
      {dialog?.kind === "grabber" && (
        <GrabberDialog initialUrl={dialog.url} initialLinks={dialog.links} initialTitle={dialog.title} settings={settings} onClose={() => setDialog(null)} onToast={toast} />
      )}
      {dialog?.kind === "scheduler" && queues.length > 0 && (
        <SchedulerDialog queues={queues} downloads={downloads} initialId={dialog.queueId} onClose={() => setDialog(null)} onQueues={setQueues} onToast={toast} />
      )}
      {dialog?.kind === "new-queue" && (
        <Prompt title="New queue" label="Name" confirm="Create queue" placeholder="Night downloads"
          hint="Each queue has its own schedule, order and number of downloads at the same time."
          onClose={() => setDialog(null)} onSubmit={async (value) => {
            const created = await api.createQueue(value);
            let lists = await api.listQueues();
            if (dialog.gids?.length) lists = await api.addToQueue(created.id, dialog.gids);
            setQueues(lists);
            setView(`queue:${created.id}`);
            toast(`Created ${created.name}`);
          }} />
      )}
      {dialog?.kind === "settings" && (
        <SettingsDialog initial={settings} initialTab={dialog.tab} theme={theme} onTheme={setTheme} onClose={() => setDialog(null)} onSaved={setSettings} onToast={toast}
          update={update} onCheckUpdates={() => checkUpdates("inline")} onDownloadUpdate={() => { void downloadUpdate(undefined, false); }}
          onInstallUpdate={restartToUpdate} />
      )}
      {dialog?.kind === "welcome" && (
        <WelcomeDialog settings={settings} theme={theme} onTheme={setTheme} onToast={toast}
          onDone={(next) => { setSettings(next); localStorage.setItem("namao-welcomed", "1"); setDialog(next.browserIntegration && !extension?.lastSeen ? { kind: "extension" } : null); }} />
      )}
      {dialog?.kind === "extension" && <ExtensionDialog onClose={() => setDialog(null)} onToast={toast} />}
      {dialog?.kind === "speed-limit" && (
        <Prompt title="Speed limit" label="Maximum speed for all downloads together (KB/s)" type="number" confirm="Set limit"
          initial={String(settings.speedLimitKib || "")} hint="1024 KB/s is 1 MB/s. 0 turns the limit off."
          onClose={() => setDialog(null)} onSubmit={(value) => limitSpeed(Math.max(0, Math.round(Number(value) || 0)))} />
      )}
      {dialog?.kind === "shortcuts" && <ShortcutsDialog onClose={() => setDialog(null)} />}
      {update?.open && !dialog && (
        <UpdateDialog info={update.info} phase={update.phase}
          onNow={() => { void downloadUpdate(); }}
          onLater={() => setUpdate(null)}
          onSkip={() => { localStorage.setItem("namao-skip-version", update.info.version); setUpdate(null); }}
          onInstall={restartToUpdate}
          onClose={() => setUpdate({ ...update, open: false })} />
      )}
      {dialog?.kind === "feeds" && <FeedsDialog onClose={() => setDialog(null)} onToast={toast} onDownload={(url) => setDialog({ kind: "add", initial: { url } })} />}
      {dialog?.kind === "torrent" && <TorrentFilesDialog gid={dialog.gid} onClose={() => setDialog(null)} onToast={toast} />}
      {dialog?.kind === "delete" && (
        <DeleteDialog count={dialog.ids.length} anyFinished={dialog.ids.some((id) => rowById.get(id)?.status === "complete")}
          onClose={() => setDialog(null)} onConfirm={(deleteFiles) => removeRows(dialog.ids, deleteFiles)} />
      )}
      {dialog?.kind === "prompt" && dialog.mode === "url" && (
        <Prompt title="Refresh download address" label="New address" confirm="Use this address" placeholder="https://…"
          hint="Paste a fresh link to the same file, for example after the old one expired."
          onClose={() => setDialog(null)} onSubmit={async (value) => { await api.changeUrl(dialog.row.id, value); toast("Address updated"); }} />
      )}
      {dialog?.kind === "prompt" && dialog.mode === "limit" && (
        <Prompt title="Speed limit for this download" label="Maximum speed (KB/s)" type="number" confirm="Set limit" placeholder="0 for no limit"
          initial={String(dialog.row.file?.options.speedLimitKib || "")} hint="0 removes the limit for this download."
          onClose={() => setDialog(null)} onSubmit={async (value) => { await api.setSpeedLimit(dialog.row.id, Math.max(0, Math.round(Number(value) || 0))); toast("Speed limit updated"); }} />
      )}

      {dropActive && (
        <div className="drop-zone" aria-hidden="true">
          <div><ClipboardPaste size={28} /><strong>Drop to download</strong><span>Links, .torrent, .metalink or a text file of links</span></div>
        </div>
      )}

      <CompleteCards cards={cards}
        onOpen={(card) => (card.kind === "file" ? api.open(card.target) : api.openMedia(card.target, false)).catch(fail)}
        onFolder={(card) => (card.kind === "file" ? api.openFolder(card.target) : api.openMedia(card.target, true)).catch(fail)}
        onDismiss={(id) => setCards((list) => list.filter((card) => card.id !== id))} />

      <div className="toasts" role="status" aria-live="polite">
        {toasts.map((item) => (
          <div key={item.id} className={`toast ${item.tone}`}>
            <span>{item.text}</span>
            {item.action && <button onClick={() => { item.action?.run(); setToasts((list) => list.filter((t) => t.id !== item.id)); }}>{item.action.label}</button>}
            <button className="icon-button" aria-label="Dismiss" onClick={() => setToasts((list) => list.filter((t) => t.id !== item.id))}><X size={13} /></button>
          </div>
        ))}
      </div>
    </div>
  );
}
