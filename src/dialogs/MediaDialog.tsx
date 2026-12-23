import { open } from "@tauri-apps/plugin-dialog";
import { AlertTriangle, Download as DownloadIcon, FolderOpen, Loader2, Search } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, errorText, type MediaPreview, type MediaTools, type PlaylistPreview, type Settings } from "../api";
import { bytes, duration } from "../format";
import { Field, Modal, Toggle } from "../ui";

const PRESETS = [
  { value: "best", label: "Best available" },
  { value: "2160p", label: "4K (2160p)" },
  { value: "1440p", label: "1440p" },
  { value: "1080p", label: "Full HD (1080p)" },
  { value: "720p", label: "HD (720p)" },
  { value: "480p", label: "480p" },
  { value: "360p", label: "360p, smallest" },
  { value: "mp4", label: "MP4 for any player" },
  { value: "mp3", label: "Audio only, MP3" },
  { value: "m4a", label: "Audio only, M4A" },
];

const BROWSERS = [
  { value: "", label: "Don't use browser cookies" }, { value: "chrome", label: "Chrome" }, { value: "edge", label: "Edge" },
  { value: "firefox", label: "Firefox" }, { value: "safari", label: "Safari" }, { value: "brave", label: "Brave" },
  { value: "chromium", label: "Chromium" }, { value: "opera", label: "Opera" },
];

export function MediaDialog({ initialUrl, settings, onClose, onStarted, onToast }: {
  initialUrl?: string;
  settings: Settings;
  onClose: () => void;
  onStarted: () => void;
  onToast: (text: string, tone?: "ok" | "error") => void;
}) {
  const [tools, setTools] = useState<MediaTools | null>(null);
  const [installing, setInstalling] = useState(false);
  const [url, setUrl] = useState(initialUrl ?? "");
  const [preview, setPreview] = useState<MediaPreview | null>(null);
  const [playlist, setPlaylist] = useState<PlaylistPreview | null>(null);
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [checking, setChecking] = useState(false);
  const [format, setFormat] = useState("best");
  const [subtitles, setSubtitles] = useState(false);
  const [browser, setBrowser] = useState("");
  const [directory, setDirectory] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const checked = useRef("");

  useEffect(() => { api.mediaTools().then(setTools).catch((err) => setError(errorText(err))); }, []);

  const check = async (target = url.trim()) => {
    if (!/^https?:\/\//i.test(target) || !tools?.ytDlp) return;
    checked.current = target;
    setChecking(true); setError(""); setPreview(null); setPlaylist(null);
    try {
      const result = await api.previewMedia(target);
      if (checked.current !== target) return;
      setPreview(result);
      if (result.isPlaylist) {
        const list = await api.inspectPlaylist(target);
        if (checked.current !== target) return;
        setPlaylist(list);
        setPicked(new Set(list.entries.map((entry) => entry.index)));
        if (format.startsWith("id:") || format.startsWith("idv:")) setFormat("best");
      }
    } catch (err) {
      if (checked.current === target) setError(errorText(err));
    } finally {
      if (checked.current === target) setChecking(false);
    }
  };

  useEffect(() => {
    if (tools?.ytDlp && initialUrl) void check(initialUrl);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tools?.ytDlp]);

  const install = async () => {
    setInstalling(true); setError("");
    try {
      const version = await api.installMediaTools();
      onToast(`Video downloader ready (version ${version})`);
      setTools(await api.mediaTools());
    } catch (err) { setError(errorText(err)); } finally { setInstalling(false); }
  };

  const chooseFolder = async () => {
    const value = await open({ directory: true, defaultPath: directory || settings.downloadDir });
    if (typeof value === "string") setDirectory(value);
  };

  const start = async () => {
    const source = url.trim();
    if (!source) return;
    const items = playlist ? [...picked].sort((a, b) => a - b) : [];
    if (playlist && !items.length) { setError("Select at least one video from the playlist"); return; }
    setBusy(true); setError("");
    try {
      await api.startMedia({
        source, title: preview?.title ?? "", format, playlist: Boolean(playlist),
        playlistItems: playlist && items.length === playlist.entries.length ? [] : items,
        downloadDir: directory.trim() || null, subtitles, cookiesBrowser: browser,
      });
      onToast(`Downloading ${preview?.title || "video"}`);
      onStarted();
      onClose();
    } catch (err) { setError(errorText(err)); } finally { setBusy(false); }
  };

  const formats = (preview?.formats ?? []).filter((item) => item.vcodec !== "none" || item.acodec !== "none").slice(-40).reverse();
  const missing = tools && !tools.ytDlp;

  return (
    <Modal title="Download a video" onClose={onClose} width={680} footer={<>
      <span className="spacer" />
      <button onClick={onClose}>Cancel</button>
      <button className="primary" onClick={start} disabled={busy || Boolean(missing) || !url.trim()}>
        <DownloadIcon size={15} />{playlist ? `Download ${picked.size} video${picked.size === 1 ? "" : "s"}` : "Download"}
      </button>
    </>}>
      <div className="stack">
        {missing && (
          <div className="setup-card">
            <div>
              <strong>One-time setup</strong>
              <p>Downloading from YouTube and other video sites needs the free yt-dlp tool (about 35 MB). Namao downloads it from its official release page and checks it.</p>
            </div>
            <button className="primary" onClick={install} disabled={installing}>
              {installing ? <><Loader2 size={15} className="spin" />Installing…</> : "Install now"}
            </button>
          </div>
        )}
        {tools?.ytDlp && !tools.ffmpeg && (
          <p className="form-note warn"><AlertTriangle size={14} />FFmpeg isn't installed, so high-quality video and MP3 conversion may fall back to lower quality. {tools.ffmpegHint}</p>
        )}
        <Field label="Video or playlist address" hint="YouTube, Vimeo, Facebook, X, TikTok, Instagram, SoundCloud and over 1,000 other sites.">
          <div className="input-with-button">
            <input data-autofocus value={url} spellCheck={false} placeholder="https://www.youtube.com/watch?v=…"
              onChange={(event) => setUrl(event.target.value)}
              onPaste={(event) => { const text = event.clipboardData.getData("text").trim(); if (text) window.setTimeout(() => check(text), 0); }}
              onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); void check(); } }} />
            <button type="button" onClick={() => check()} disabled={checking || !tools?.ytDlp}>
              {checking ? <Loader2 size={15} className="spin" /> : <Search size={15} />}Check
            </button>
          </div>
        </Field>

        {preview && (
          <div className="media-card">
            {preview.thumbnail && <img src={preview.thumbnail} alt="" referrerPolicy="no-referrer" />}
            <div>
              <strong>{preview.title}</strong>
              <span>{[preview.uploader, duration(preview.durationSeconds)].filter(Boolean).join(", ")}</span>
              {playlist && <span>{playlist.entries.length} videos in this playlist</span>}
            </div>
          </div>
        )}

        {playlist && (
          <div className="pick-list">
            <div className="list-actions">
              <span>{picked.size} of {playlist.entries.length} selected</span>
              <button onClick={() => setPicked(new Set(playlist.entries.map((entry) => entry.index)))}>Select all</button>
              <button onClick={() => setPicked(new Set())}>Clear</button>
            </div>
            <ul>
              {playlist.entries.map((entry) => (
                <li key={entry.index}>
                  <label>
                    <input type="checkbox" checked={picked.has(entry.index)} onChange={(event) => {
                      const next = new Set(picked);
                      if (event.target.checked) next.add(entry.index); else next.delete(entry.index);
                      setPicked(next);
                    }} />
                    <span className="num muted">{entry.index}</span>
                    <span className="truncate">{entry.title}</span>
                    <span className="num muted">{duration(entry.durationSeconds)}</span>
                  </label>
                </li>
              ))}
            </ul>
          </div>
        )}

        <div className="grid-2">
          <Field label="Quality">
            <select value={format} onChange={(event) => setFormat(event.target.value)}>
              {PRESETS.map((item) => <option key={item.value} value={item.value}>{item.label}</option>)}
              {!playlist && formats.length > 0 && (
                <optgroup label="Exact format">
                  {formats.map((item) => (
                    <option key={item.id} value={`${item.vcodec !== "none" && item.acodec === "none" ? "idv" : "id"}:${item.id}`}>
                      {[item.resolution, item.extension, item.note, item.filesize ? bytes(item.filesize) : "", item.vcodec === "none" ? "audio" : item.acodec === "none" ? "with best audio" : ""].filter(Boolean).join(", ")}
                    </option>
                  ))}
                </optgroup>
              )}
            </select>
          </Field>
          <Field label="Sign in with cookies from" hint="For private, members-only or age-restricted videos.">
            <select value={browser} onChange={(event) => setBrowser(event.target.value)}>
              {BROWSERS.map((item) => <option key={item.value} value={item.value}>{item.label}</option>)}
            </select>
          </Field>
          <Field label="Folder" wide>
            <div className="input-with-button">
              <input value={directory} onChange={(event) => setDirectory(event.target.value)} placeholder="Videos folder for the category" spellCheck={false} />
              <button type="button" onClick={chooseFolder}><FolderOpen size={15} />Browse</button>
            </div>
          </Field>
        </div>
        <Toggle checked={subtitles} onChange={setSubtitles} label="Download subtitles" hint="Saves available subtitles next to the video and embeds them when possible." />
        {error && <p className="form-error">{error}</p>}
      </div>
    </Modal>
  );
}
