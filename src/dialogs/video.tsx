import { AlertTriangle, Film, Loader2, Music2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, errorText, type MediaFormat, type MediaPreview, type MediaRequest, type MediaTools, type PlaylistPreview } from "../api";
import { bytes, duration } from "../format";
import { Field, Toggle } from "../ui";

const HEIGHTS = [2160, 1440, 1080, 720, 480, 360];
const HEIGHT_NAMES: Record<number, string> = { 2160: "4K" };
const QUALITY_KEY = "namao-video-quality";

const BROWSERS = [
  { value: "", label: "Don't sign in" }, { value: "chrome", label: "Chrome" }, { value: "edge", label: "Edge" },
  { value: "firefox", label: "Firefox" }, { value: "safari", label: "Safari" }, { value: "brave", label: "Brave" },
  { value: "vivaldi", label: "Vivaldi" }, { value: "opera", label: "Opera" }, { value: "chromium", label: "Chromium" },
];

const hasVideo = (item: MediaFormat) => item.vcodec !== "none" && item.resolution !== "audio only";
const hasAudio = (item: MediaFormat) => item.acodec !== "none";

/** "1920x1080" and the upright "1080x1920" are both 1080p. */
function heightOf(item: MediaFormat): number {
  const sides = item.resolution.match(/\d+/g)?.map(Number) ?? [];
  return hasVideo(item) && sides.length ? Math.min(...sides) : 0;
}

interface Choice { value: string; label: string; size: number; audio?: boolean }

/** The qualities this video really has, with their approximate size. */
function choicesFor(preview: MediaPreview | null): Choice[] {
  const formats = preview?.formats ?? [];
  const top = Math.max(0, ...formats.map(heightOf));
  const audioOnly = formats.filter((item) => !hasVideo(item) && hasAudio(item));
  const audio = audioOnly.find((item) => item.extension === "m4a") ?? audioOnly[0];
  const sizeAt = (limit: number) => {
    const height = Math.max(0, ...formats.map(heightOf).filter((value) => value <= limit));
    const same = formats.filter((item) => height && heightOf(item) === height);
    // The download prefers H.264, so its size is the closest guess.
    const pick = same.find((item) => /^(avc|h264)/i.test(item.vcodec) && item.filesize) ?? same.find((item) => item.filesize);
    return pick?.filesize ? pick.filesize + (hasAudio(pick) ? 0 : audio?.filesize ?? 0) : 0;
  };
  // Skip steps the site doesn't have: 480p would only be the 360p file again.
  const offers = (height: number) => formats.some((item) => heightOf(item) <= height && heightOf(item) > (HEIGHTS[HEIGHTS.indexOf(height) + 1] ?? 0));
  const list: Choice[] = [];
  if (!formats.length || top || !audioOnly.length) {
    list.push({ value: "best", label: top ? `Best, ${HEIGHT_NAMES[top] ?? `${top}p`}` : "Best", size: top ? sizeAt(top) : 0 });
    for (const height of HEIGHTS) {
      if (top ? height < top && offers(height) : !formats.length) list.push({ value: `${height}p`, label: HEIGHT_NAMES[height] ?? `${height}p`, size: top ? sizeAt(height) : 0 });
    }
  }
  list.push({ value: "mp3", label: "MP3", size: 0, audio: true }, { value: "m4a", label: "M4A", size: audio?.filesize ?? 0, audio: true });
  return list;
}

export type Video = ReturnType<typeof useVideo>;

/** Reads a video page while `active` and keeps what the person picked. */
export function useVideo(source: string, active: boolean) {
  const [tools, setTools] = useState<MediaTools | null>(null);
  const [installing, setInstalling] = useState(false);
  const [preview, setPreview] = useState<MediaPreview | null>(null);
  const [playlist, setPlaylist] = useState<PlaylistPreview | null>(null);
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [checked, setChecked] = useState("");
  const [error, setError] = useState("");
  const [installError, setInstallError] = useState("");
  const [wanted, setWanted] = useState(() => localStorage.getItem(QUALITY_KEY) ?? "best");
  const [exact, setExact] = useState("");
  const [subtitles, setSubtitles] = useState(false);
  const [browser, setBrowser] = useState("");
  const [listed, setListed] = useState("");
  const seq = useRef(0);
  const ready = Boolean(tools?.ytDlp);
  // A video opened from a playlist can switch to the whole playlist.
  const target = listed && listed.startsWith(`${source}\n`) ? listed.slice(source.length + 1) : source;
  const key = active ? `${target}\n${browser}` : "";

  useEffect(() => {
    if (active && !tools) api.mediaTools().then(setTools).catch((err) => setError(errorText(err)));
  }, [active, tools]);

  useEffect(() => {
    const run = ++seq.current;
    setPreview(null); setPlaylist(null); setExact(""); setError(""); setChecked("");
    if (!key || !ready) return;
    const timer = window.setTimeout(async () => {
      try {
        const result = await api.previewMedia(target, browser);
        const list = result.isPlaylist ? await api.inspectPlaylist(target, browser) : null;
        if (run !== seq.current) return;
        setPreview(result); setPlaylist(list);
        setPicked(new Set(list?.entries.map((entry) => entry.index)));
      } catch (err) {
        if (run === seq.current) setError(errorText(err));
      } finally {
        if (run === seq.current) setChecked(key);
      }
    }, 300);
    return () => window.clearTimeout(timer);
    // `key` stands for target and browser.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, ready]);

  const phase = !active ? "idle" : tools && !tools.ytDlp ? "setup"
    : error ? "failed" : checked === key && preview ? "ready" : "checking";

  const install = async () => {
    setInstalling(true); setInstallError("");
    try { await api.installMediaTools(); setTools(await api.mediaTools()); }
    catch (err) { setInstallError(errorText(err)); } finally { setInstalling(false); }
  };

  const choices = choicesFor(playlist ? null : preview);
  const format = exact || (choices.some((item) => item.value === wanted) ? wanted : choices[0].value);
  const choose = (value: string) => { setExact(""); setWanted(value); localStorage.setItem(QUALITY_KEY, value); };

  const request = (downloadDir: string | null): MediaRequest => {
    const items = playlist ? [...picked].sort((a, b) => a - b) : [];
    return {
      source: target, title: playlist?.title || preview?.title || "", format, playlist: Boolean(playlist),
      playlistItems: playlist && items.length === playlist.entries.length ? [] : items,
      downloadDir, subtitles, cookiesBrowser: browser,
    };
  };

  return {
    phase, error, tools, installing, installError, install, preview, playlist, picked, setPicked, choices, format, choose, exact, setExact,
    subtitles, setSubtitles, browser, setBrowser, request, target,
    showPlaylist: (address: string) => setListed(`${source}\n${address}`),
    canStart: phase === "ready" && (!playlist || picked.size > 0),
    startLabel: playlist ? `Download ${picked.size} video${picked.size === 1 ? "" : "s"}` : "Start download",
  };
}

/** The playlist a YouTube video was opened from. Endless mixes don't count. */
function playlistOf(address: string): string {
  try {
    const url = new URL(address);
    const list = url.searchParams.get("list") ?? "";
    if (!/(^|\.)(youtube\.com|youtu\.be)$/i.test(url.hostname) || url.pathname === "/playlist" || !/^(PL|UU|OL|FL)/.test(list)) return "";
    return `https://www.youtube.com/playlist?list=${encodeURIComponent(list)}`;
  } catch { return ""; }
}

function CookieSelect({ video }: { video: Video }) {
  return (
    <select value={video.browser} onChange={(event) => video.setBrowser(event.target.value)} aria-label="Sign in with cookies from">
      {BROWSERS.map((item) => <option key={item.value} value={item.value}>{item.label}</option>)}
    </select>
  );
}

/** What was found on the page and the quality to download. `known` is false for
    pages that might not have a video at all. */
export function VideoPanel({ video, known, onAsFile }: { video: Video; known: boolean; onAsFile: () => void }) {
  const { phase, tools, preview, playlist, picked, setPicked } = video;

  if (phase === "setup" || video.installing) {
    return (
      <div className="setup-card">
        <div>
          <strong>One-time setup for videos</strong>
          <p>{known ? "Videos need" : "This link opens a web page. To find a video on it, Namao needs"} the free yt-dlp tool{tools?.ffmpegInstallable && !tools.ffmpeg ? " and FFmpeg (about 130 MB)" : " (about 35 MB)"}. Namao gets it from the official release and verifies it.</p>
          {video.installError && <p className="form-error">{video.installError}</p>}
        </div>
        <button type="button" className="primary" onClick={video.install} disabled={video.installing}>
          {video.installing ? <><Loader2 size={15} className="spin" />Installing…</> : "Install now"}
        </button>
      </div>
    );
  }

  if (phase === "checking") {
    return (
      <div className="media-card loading" role="status">
        <span className="thumb" />
        <div><strong>{known ? "Reading the video…" : "Looking for a video on this page…"}</strong><span>This takes a few seconds.</span></div>
      </div>
    );
  }

  if (phase === "failed") {
    if (!known) return null;
    return (
      <div className="video-problem">
        <p className="form-note warn"><AlertTriangle size={14} /><span>{video.error}</span></p>
        <div className="video-retry">
          <label><span>If the video needs an account, sign in with cookies from</span><CookieSelect video={video} /></label>
          <button type="button" className="ghost" onClick={onAsFile}>It's a file, not a video</button>
        </div>
      </div>
    );
  }

  if (!preview) return null;
  const wholePlaylist = playlist ? "" : playlistOf(video.target);
  return (
    <>
      <div className="media-card">
        {preview.thumbnail ? <img className="thumb" src={preview.thumbnail} alt="" referrerPolicy="no-referrer" /> : <span className="thumb"><Film size={22} /></span>}
        <div>
          <strong title={preview.title}>{playlist?.title || preview.title}</strong>
          <span>{[preview.uploader, playlist ? `${playlist.entries.length} videos` : duration(preview.durationSeconds)].filter(Boolean).join(", ")}</span>
          {wholePlaylist && <button type="button" className="link" onClick={() => video.showPlaylist(wholePlaylist)}>Choose from the whole playlist</button>}
        </div>
      </div>

      {playlist && (
        <div className="pick-list">
          <div className="list-actions">
            <span>{picked.size} of {playlist.entries.length} selected</span>
            <button type="button" onClick={() => setPicked(new Set(playlist.entries.map((entry) => entry.index)))}>Select all</button>
            <button type="button" onClick={() => setPicked(new Set())}>Clear</button>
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

      <div className="quality" role="radiogroup" aria-label="Quality">
        {video.choices.map((item) => (
          <button key={item.value} type="button" role="radio" aria-checked={video.format === item.value}
            className={video.format === item.value ? "on" : ""} onClick={() => video.choose(item.value)}>
            <strong>{item.audio && <Music2 size={12} />}{item.label}</strong>
            <small>{item.size > 0 ? `about ${bytes(item.size)}` : item.audio ? "Audio only" : item.value === "best" ? "Highest quality" : "Video"}</small>
          </button>
        ))}
      </div>

      {tools && !tools.ffmpeg && (
        <p className="form-note warn"><AlertTriangle size={14} />
          <span>Without FFmpeg, videos are limited to the lower quality a site offers as one file, and MP3 isn't possible. {video.installError || tools.ffmpegHint}</span>
          {tools.ffmpegInstallable && <button type="button" className="mini-text" onClick={video.install}>Install FFmpeg</button>}
        </p>
      )}
    </>
  );
}

export function VideoOptions({ video }: { video: Video }) {
  const formats = video.playlist ? [] : (video.preview?.formats ?? []).filter((item) => hasVideo(item) || hasAudio(item)).slice(0, 40);
  return (
    <div className="stack advanced">
      <div className="grid-2">
        <Field label="Sign in with cookies from" hint="For private, members-only or age-restricted videos."><CookieSelect video={video} /></Field>
        {formats.length > 0 && (
          <Field label="Exact format">
            <select value={video.exact} onChange={(event) => video.setExact(event.target.value)}>
              <option value="">Use the quality above</option>
              {formats.map((item) => (
                <option key={item.id} value={`${hasVideo(item) && !hasAudio(item) ? "idv" : "id"}:${item.id}`}>
                  {[item.resolution, item.extension, item.note, item.filesize ? bytes(item.filesize) : "", !hasVideo(item) ? "audio" : !hasAudio(item) ? "with best audio" : ""].filter(Boolean).join(", ")}
                </option>
              ))}
            </select>
          </Field>
        )}
      </div>
      <Toggle checked={video.subtitles} onChange={video.setSubtitles} label="Download subtitles" hint="Saved next to the video, and inside it when possible." />
    </div>
  );
}
