import { Copy, ExternalLink, FolderOpen, Gauge, Hash, Link2, ListTree, RefreshCw, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { api, errorText, type DownloadDetails } from "../api";
import { bytes, fullDate, speed as formatSpeed } from "../format";
import type { Row } from "../rows";
import { Current, FileIcon, Segmented } from "../ui";

type Tab = "overview" | "files" | "connections" | "tools";

export interface DetailsProps {
  row: Row;
  history: number[];
  onClose: () => void;
  onToast: (text: string, tone?: "ok" | "error") => void;
  onPrompt: (kind: "url" | "limit", row: Row) => void;
  onChooseFiles: (gid: string) => void;
}

function cssVar(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

function SegmentMap({ bitfield, pieces, complete }: { bitfield: string; pieces: number; complete: boolean }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    const ratio = window.devicePixelRatio || 1;
    const width = canvas.clientWidth, height = canvas.clientHeight;
    canvas.width = width * ratio; canvas.height = height * ratio;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.scale(ratio, ratio);
    ctx.clearRect(0, 0, width, height);
    const cell = 7, gap = 2, stride = cell + gap;
    const cols = Math.max(1, Math.floor((width + gap) / stride));
    const rows = Math.max(1, Math.floor((height + gap) / stride));
    const capacity = cols * rows;
    const total = Math.max(1, pieces || 1);
    const cells = Math.min(capacity, total);
    const have = (index: number) => {
      if (complete) return true;
      const nibble = parseInt(bitfield[index >> 2] ?? "0", 16);
      return ((nibble >> (3 - (index & 3))) & 1) === 1;
    };
    const filled = cssVar(complete ? "--done" : "--flow"), empty = cssVar("--track"), part = cssVar("--flow-dim");
    for (let c = 0; c < cells; c += 1) {
      const from = Math.floor((c * total) / cells), to = Math.max(from + 1, Math.floor(((c + 1) * total) / cells));
      let got = 0;
      for (let p = from; p < to; p += 1) if (have(p)) got += 1;
      const share = got / (to - from);
      ctx.fillStyle = share >= 1 ? filled : share > 0 ? part : empty;
      const x = (c % cols) * stride, y = Math.floor(c / cols) * stride;
      ctx.fillRect(x, y, cell, cell);
    }
  }, [bitfield, pieces, complete]);
  return <canvas ref={ref} className="segment-map" aria-label="Downloaded pieces" />;
}

function Sparkline({ values }: { values: number[] }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const peak = Math.max(1, ...values);
  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    const ratio = window.devicePixelRatio || 1;
    const width = canvas.clientWidth, height = canvas.clientHeight;
    canvas.width = width * ratio; canvas.height = height * ratio;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.scale(ratio, ratio);
    ctx.clearRect(0, 0, width, height);
    if (values.length < 2) return;
    const step = width / (60 - 1);
    const offset = width - (values.length - 1) * step;
    const point = (value: number, index: number) => [offset + index * step, height - 2 - (value / peak) * (height - 20)] as const;
    ctx.beginPath();
    values.forEach((value, index) => { const [x, y] = point(value, index); if (index) ctx.lineTo(x, y); else ctx.moveTo(x, y); });
    ctx.strokeStyle = cssVar("--flow");
    ctx.lineWidth = 1.5;
    ctx.lineJoin = "round";
    ctx.stroke();
    ctx.lineTo(width, height); ctx.lineTo(offset, height); ctx.closePath();
    const gradient = ctx.createLinearGradient(0, 0, 0, height);
    gradient.addColorStop(0, cssVar("--flow-dim")); gradient.addColorStop(1, "transparent");
    ctx.fillStyle = gradient;
    ctx.fill();
  }, [values, peak]);
  return (
    <div className="sparkline">
      <canvas ref={ref} aria-hidden="true" />
      <span className="num">peak {formatSpeed(peak) || "0 B/s"}</span>
    </div>
  );
}

function Stat({ label, children }: { label: string; children: React.ReactNode }) {
  return <div className="stat"><dt>{label}</dt><dd>{children}</dd></div>;
}

export function Details({ row, history, onClose, onToast, onPrompt, onChooseFiles }: DetailsProps) {
  const [tab, setTab] = useState<Tab>("overview");
  const [details, setDetails] = useState<DownloadDetails | null>(null);
  const [hash, setHash] = useState<{ algorithm: string; value: string; busy: boolean; compare: string }>({ algorithm: "sha256", value: "", busy: false, compare: "" });
  const file = row.file;
  const live = row.status === "active" || row.status === "waiting" || row.status === "paused";

  useEffect(() => { setDetails(null); setHash((h) => ({ ...h, value: "", compare: "" })); }, [row.id]);

  useEffect(() => {
    if (!file) return;
    let cancelled = false;
    const load = () => api.details(file.gid).then((value) => { if (!cancelled) setDetails(value); }).catch(() => {});
    void load();
    if (row.status !== "active") return () => { cancelled = true; };
    const timer = window.setInterval(load, 1500);
    return () => { cancelled = true; window.clearInterval(timer); };
  }, [file?.gid, row.status]);

  const files = details?.files ?? [];
  const hasFiles = files.length > 1 || row.torrent;
  const connections = details?.peers?.length ? details.peers : details?.servers ?? [];
  const tabs = useMemo(() => {
    const list: { value: Tab; label: string }[] = [{ value: "overview", label: "Overview" }];
    if (file && hasFiles) list.push({ value: "files", label: `Files${files.length ? ` (${files.length})` : ""}` });
    if (file) list.push({ value: "connections", label: "Connections" }, { value: "tools", label: "Tools" });
    return list;
  }, [file, hasFiles, files.length]);
  const activeTab = tabs.some((item) => item.value === tab) ? tab : "overview";

  const copy = async (text: string) => { await writeText(text); onToast("Copied to the clipboard"); };
  const run = (promise: Promise<unknown>, ok?: string) => promise.then(() => ok && onToast(ok)).catch((error) => onToast(errorText(error), "error"));

  const computeHash = async () => {
    if (!file) return;
    setHash((h) => ({ ...h, busy: true, value: "" }));
    try {
      const value = await api.hash(file.gid, hash.algorithm);
      setHash((h) => ({ ...h, value, busy: false }));
    } catch (error) {
      setHash((h) => ({ ...h, busy: false }));
      onToast(errorText(error), "error");
    }
  };

  const source = file?.source ?? row.media?.source ?? "";
  const savedTo = (file?.tempDir ? "" : file?.path) || file?.outputDir || row.media?.outputDir || "";
  const hashMatch = hash.value && hash.compare.trim() ? hash.value.toLowerCase() === hash.compare.trim().toLowerCase() : null;

  return (
    <section className="details" aria-label="Download details">
      <header className="details-head">
        <FileIcon category={row.category} torrent={row.torrent} size={18} />
        <h2 title={row.name}>{row.name}</h2>
        <span className={`pill st-${row.status}`}>{row.statusText}</span>
        <Segmented label="Detail view" value={activeTab} options={tabs} onChange={setTab} />
        <button className="icon-button" onClick={onClose} aria-label="Close details" title="Close details (I)"><X size={16} /></button>
      </header>

      {activeTab === "overview" && (
        <div className="details-body overview">
          <div className="flow-column">
            {details?.live && (details.numPieces ?? 0) > 0
              ? <SegmentMap bitfield={details.bitfield ?? ""} pieces={details.numPieces ?? 0} complete={row.status === "complete"} />
              : <Current value={row.progress} state={row.status === "complete" ? "done" : row.speed > 0 ? "flow" : "still"} />}
            <div className="flow-figures">
              <span className="num big">{row.status === "complete" ? bytes(row.size || row.done) : `${row.progress.toFixed(1)}%`}</span>
              <span className="num">{row.status === "complete" ? "downloaded" : `${bytes(row.done, "0 B")} of ${bytes(row.size, "unknown size")}`}</span>
            </div>
            {(row.status === "active" || row.status === "downloading") && <Sparkline values={history} />}
          </div>
          <dl className="stats">
            <Stat label="Speed">{formatSpeed(row.speed) || "—"}{file && file.uploadSpeed > 0 ? `, up ${formatSpeed(file.uploadSpeed)}` : ""}</Stat>
            <Stat label="Time left">{row.etaText || "—"}</Stat>
            {file && <Stat label="Connections">{details?.connections ?? file.connections ?? 0}{details?.numSeeders ? `, ${details.numSeeders} seeders` : ""}</Stat>}
            {row.media && <Stat label="Format">{row.media.format}{row.media.subtitles ? ", subtitles" : ""}</Stat>}
            <Stat label="Added">{fullDate(row.addedAt) || "—"}</Stat>
            {row.completedAt > 0 && <Stat label="Finished">{fullDate(row.completedAt)}</Stat>}
            <Stat label="Address">
              <span className="truncate" title={source}>{source}</span>
              <button className="mini" onClick={() => copy(source)} title="Copy address"><Copy size={13} /></button>
            </Stat>
            {savedTo && (
              <Stat label="Saved to">
                <span className="truncate" title={savedTo}>{savedTo}</span>
                <button className="mini" title="Show in folder"
                  onClick={() => run(file ? api.openFolder(file.gid) : api.openMedia(row.media!.id, true))}><FolderOpen size={13} /></button>
              </Stat>
            )}
            {row.error && <Stat label="Problem"><span className="error-text">{row.error}</span></Stat>}
            {details?.infoHash && <Stat label="Info hash"><span className="truncate mono-ish">{details.infoHash}</span></Stat>}
          </dl>
        </div>
      )}

      {activeTab === "files" && (
        <div className="details-body list-body">
          <div className="list-actions">
            <span>{files.filter((item) => item.selected).length} of {files.length} files selected</span>
            {file && live && <button onClick={() => onChooseFiles(file.gid)}><ListTree size={14} />Choose files</button>}
          </div>
          <ul className="file-list">
            {files.map((item) => (
              <li key={item.index} className={item.selected ? "" : "skipped"}>
                <span className="truncate" title={item.path}>{item.path.split(/[\\/]/).pop() || item.path}</span>
                <Current value={item.length ? (item.completedLength / item.length) * 100 : 0} state={item.completedLength >= item.length && item.length ? "done" : "still"} />
                <span className="num">{bytes(item.length)}</span>
              </li>
            ))}
            {!files.length && <li className="muted">The file list appears once the download starts.</li>}
          </ul>
        </div>
      )}

      {activeTab === "connections" && (
        <div className="details-body list-body">
          <ul className="file-list">
            {connections.map((entry, index) => "ip" in entry ? (
              <li key={`${entry.ip}:${entry.port}`}>
                <span className="truncate">{entry.ip}:{entry.port}{entry.seeder ? " (seeder)" : ""}</span>
                <span className="num">down {formatSpeed(entry.downloadSpeed) || "0 B/s"}</span>
                <span className="num">up {formatSpeed(entry.uploadSpeed) || "0 B/s"}</span>
              </li>
            ) : (
              <li key={`${entry.currentUri}-${index}`}>
                <span className="truncate" title={entry.currentUri}>Connection {index + 1}: {entry.currentUri}</span>
                <span className="num">{formatSpeed(entry.downloadSpeed) || "0 B/s"}</span>
              </li>
            ))}
            {!connections.length && <li className="muted">{row.status === "active" ? "Opening connections…" : "Connections are shown while the download is running."}</li>}
          </ul>
          {details?.trackers && details.trackers.length > 0 && (
            <p className="muted small">{details.trackers.length} trackers</p>
          )}
        </div>
      )}

      {activeTab === "tools" && file && (
        <div className="details-body tools-body">
          <div className="tool-card">
            <h4><Gauge size={14} />Speed limit for this download</h4>
            <p>{file.options.speedLimitKib ? `Limited to ${bytes(file.options.speedLimitKib * 1024)}/s` : "No limit beyond the global one."}</p>
            <button onClick={() => onPrompt("limit", row)} disabled={!live}>Change limit</button>
          </div>
          <div className="tool-card">
            <h4><Link2 size={14} />Download address</h4>
            <p>If the link has expired, paste a fresh one. The download continues from where it stopped.</p>
            <button onClick={() => onPrompt("url", row)} disabled={file.isTorrent || row.status === "complete"}><RefreshCw size={14} />Refresh address</button>
          </div>
          <div className="tool-card wide">
            <h4><Hash size={14} />Verify the file</h4>
            <div className="hash-row">
              <select value={hash.algorithm} onChange={(event) => setHash((h) => ({ ...h, algorithm: event.target.value, value: "" }))} aria-label="Checksum type">
                <option value="md5">MD5</option><option value="sha1">SHA-1</option><option value="sha256">SHA-256</option><option value="sha512">SHA-512</option>
              </select>
              <button onClick={computeHash} disabled={hash.busy || row.status !== "complete"}>{hash.busy ? "Calculating…" : "Calculate"}</button>
              <input placeholder="Paste the expected checksum to compare" value={hash.compare}
                onChange={(event) => setHash((h) => ({ ...h, compare: event.target.value }))} spellCheck={false} />
            </div>
            {hash.value && (
              <p className={`hash-value${hashMatch === true ? " match" : hashMatch === false ? " mismatch" : ""}`}>
                <span className="truncate">{hash.value}</span>
                <button className="mini" onClick={() => copy(hash.value)} title="Copy checksum"><Copy size={13} /></button>
                {hashMatch === true && <strong>Matches</strong>}
                {hashMatch === false && <strong>Does not match</strong>}
              </p>
            )}
            {row.status !== "complete" && <p className="muted small">Available when the download has finished.</p>}
          </div>
          <div className="tool-card">
            <h4><ExternalLink size={14} />Open</h4>
            <div className="button-row">
              <button onClick={() => run(api.open(file.gid))} disabled={row.status !== "complete"}>Open file</button>
              <button onClick={() => run(api.openFolder(file.gid))}>Show in folder</button>
            </div>
          </div>
        </div>
      )}
    </section>
  );
}
