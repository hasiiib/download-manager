import { open } from "@tauri-apps/plugin-dialog";
import { AlertTriangle, CheckCircle2, ChevronDown, FolderOpen, Globe2, Loader2, Magnet, RotateCcw } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, errorText, type Download, type DownloadOptions, type MediaJob, type Probe, type Queue, type Settings } from "../api";
import { bytes, extractLinks, isVideoPage, shortDate } from "../format";
import { Field, FileIcon, Modal, Segmented } from "../ui";
import { useVideo, VideoOptions, VideoPanel } from "./video";

export interface AddInitial {
  url?: string;
  referrer?: string;
  cookies?: string;
  userAgent?: string;
  fileName?: string;
  fileSize?: number;
  fromBrowser?: boolean;
  /** The address is a page with a video on it. */
  video?: boolean;
}

const CHECKSUMS = [
  { value: "sha-256", label: "SHA-256" }, { value: "sha-1", label: "SHA-1" }, { value: "md5", label: "MD5" }, { value: "sha-512", label: "SHA-512" },
];

function hostOf(url: string): string {
  try { return new URL(url).hostname; } catch { return ""; }
}

/** "/Users/ana/Downloads/Programs" → "~/Downloads/Programs" (home is read from the download folder). */
function shortPath(path: string, downloadDir: string): string {
  const home = /^(\/Users\/[^/]+|\/home\/[^/]+|[A-Za-z]:\\Users\\[^\\]+)/.exec(downloadDir)?.[1];
  return home && path.startsWith(home) ? `~${path.slice(home.length)}` : path;
}

function probeable(url: string): boolean {
  return /^(https?|ftp):\/\/\S+$/i.test(url.trim());
}

export function AddDialog({ initial, settings, categories, queues, onClose, onAdded, onVideo, onGrab, onBatch, onToast, onSettings }: {
  initial?: AddInitial;
  settings: Settings;
  categories: string[];
  queues: Queue[];
  onClose: () => void;
  onAdded: (download: Download, openWhenDone: boolean) => void;
  onVideo: (job: MediaJob) => void;
  /** List the files on a web page. */
  onGrab: (url: string) => void;
  onSettings: (settings: Settings) => void;
  onBatch: (links: string[]) => void;
  onToast: (text: string, tone?: "ok" | "error") => void;
}) {
  const [url, setUrl] = useState(initial?.url ?? "");
  const [probe, setProbe] = useState<Probe | null>(null);
  const [probing, setProbing] = useState(false);
  const [fileName, setFileName] = useState(initial?.fileName ?? "");
  const [nameEdited, setNameEdited] = useState(Boolean(initial?.fileName));
  const [category, setCategory] = useState("");
  const [directory, setDirectory] = useState("");
  const [advanced, setAdvanced] = useState(false);
  const [connections, setConnections] = useState(Math.min(16, settings.connections));
  const [limit, setLimit] = useState("");
  const [checksumType, setChecksumType] = useState("sha-256");
  const [checksum, setChecksum] = useState("");
  const [onDuplicate, setOnDuplicate] = useState<"rename" | "overwrite">(settings.duplicateAction);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [referer, setReferer] = useState(initial?.referrer ?? "");
  const [cookie, setCookie] = useState(initial?.cookies ?? "");
  const [userAgent, setUserAgent] = useState(initial?.userAgent ?? "");
  const [headers, setHeaders] = useState("");
  const [mirrors, setMirrors] = useState("");
  const [description, setDescription] = useState("");
  const [queueId, setQueueId] = useState(() => {
    const last = localStorage.getItem("namao-last-queue") ?? "main";
    return queues.some((queue) => queue.id === last) ? last : "main";
  });
  const [remember, setRemember] = useState(false);
  const [openWhenDone, setOpenWhenDone] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const probeSeq = useRef(0);

  const links = useMemo(() => extractLinks(url), [url]);
  const trimmed = url.trim();
  const isMagnet = trimmed.startsWith("magnet:");
  const isLocal = /\.(torrent|metalink|meta4)$/i.test(trimmed) && !/^[a-z]+:\/\//i.test(trimmed);
  const multiple = links.length > 1;

  // Video sites are read as videos straight away. Any other link that turns out
  // to be a web page is searched for a video too.
  const [asFile, setAsFile] = useState("");
  const site = /^https?:\/\/\S+$/i.test(trimmed) && !multiple && asFile !== trimmed
    && (isVideoPage(trimmed) || (Boolean(initial?.video) && trimmed === initial?.url));
  const page = !site && !multiple && asFile !== trimmed && !probing && !probe?.error && /^(text\/html|application\/xhtml)/i.test(probe?.mime ?? "");
  const video = useVideo(trimmed, site || page);
  const isVideo = site || (page && video.phase === "ready");

  useEffect(() => {
    if (!probeable(trimmed) || multiple || site) { setProbe(null); setProbing(false); return; }
    const seq = ++probeSeq.current;
    setProbing(true);
    const timer = window.setTimeout(() => {
      api.probeUrl(trimmed, { referer, cookie, userAgent, username, password })
        .then((result) => {
          if (seq !== probeSeq.current) return;
          setProbe(result);
          if (!nameEdited && result.fileName) setFileName(result.fileName);
        })
        .catch((err) => { if (seq === probeSeq.current) setProbe({ error: errorText(err) } as Probe); })
        .finally(() => { if (seq === probeSeq.current) setProbing(false); });
    }, 450);
    return () => window.clearTimeout(timer);
    // Credentials are only re-probed on URL change to avoid a request per keystroke in those fields.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [trimmed, multiple, site]);

  const effectiveCategory = category || probe?.category || "";
  /** The link or its file name is already in the list, or the file is in the folder. */
  const duplicate = !isVideo && Boolean(probe && (probe.duplicate || probe.fileExists));
  const placeholderDir = probe?.directory || (settings.organizeByCategory ? "Sorted into a folder by category" : settings.downloadDir);
  const size = probe?.size ?? (initial?.fileSize || null);

  const chooseFolder = async () => {
    const picked = await open({ directory: true, defaultPath: directory || probe?.directory || settings.downloadDir });
    if (typeof picked === "string") setDirectory(picked);
  };

  const chooseTorrent = async () => {
    const picked = await open({ multiple: false, filters: [{ name: "Torrent or Metalink", extensions: ["torrent", "metalink", "meta4"] }] });
    if (typeof picked === "string") { setUrl(picked); setNameEdited(false); setFileName(""); }
  };

  const submit = async (startPaused: boolean) => {
    if (multiple) { onBatch(links); return; }
    if (!trimmed) { setError("Paste a link to download"); return; }
    if (busy) return;
    if (isVideo) {
      if (!video.canStart) return;
      setBusy(true); setError("");
      try {
        const job = await api.startMedia(video.request(directory.trim() || null));
        onVideo(job);
        onToast(`Downloading ${job.title || "video"}`);
        onClose();
      } catch (err) { setError(errorText(err)); } finally { setBusy(false); }
      return;
    }
    const options: DownloadOptions = {
      directory: directory.trim(),
      fileName: nameEdited ? fileName.trim() : "",
      category,
      referer: referer.trim(),
      cookie: cookie.trim(),
      userAgent: userAgent.trim(),
      headers: headers.split("\n").map((line) => line.trim()).filter(Boolean),
      username: username.trim(),
      password,
      checksum: checksum.trim() ? `${checksumType}=${checksum.trim().toLowerCase()}` : "",
      connections,
      speedLimitKib: Number(limit) > 0 ? Math.round(Number(limit)) : 0,
      startPaused,
      mirrors: mirrors.split("\n").map((line) => line.trim()).filter(Boolean),
      description: description.trim(),
      queue: startPaused ? queueId : "",
      duplicate: duplicate ? onDuplicate : undefined,
    };
    setBusy(true); setError("");
    try {
      // Replace: the earlier download goes first, with its file.
      if (duplicate && onDuplicate === "overwrite" && probe?.duplicate) await api.remove([probe.duplicate.gid], true);
      const added = await api.addDownload(trimmed, options);
      const folder = directory.trim();
      const rememberFor = category || probe?.category || "";
      if (remember && folder && rememberFor) {
        const next = { ...settings, categoryDirectories: { ...settings.categoryDirectories, [rememberFor]: folder } };
        await api.saveSettings(next).then(() => onSettings(next)).catch(() => {});
      }
      if (startPaused) localStorage.setItem("namao-last-queue", queueId);
      onAdded(added, openWhenDone);
      const queueName = queues.find((queue) => queue.id === queueId)?.name ?? "the queue";
      onToast(startPaused ? `Added ${added.name} to ${queueName}` : `Downloading ${added.name}`);
      onClose();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };

  const folderShown = shortPath(directory.trim() || probe?.directory || (settings.organizeByCategory ? "" : settings.downloadDir), settings.downloadDir);
  const folderLine = !multiple && (
    <span className="save-to">
      <FolderOpen size={13} />
      <span className="truncate" title={directory.trim() || probe?.directory || settings.downloadDir}>{folderShown || "Sorted into a folder by category"}</span>
      <button type="button" className="mini-text" onClick={chooseFolder}>Change</button>
    </span>
  );

  const preview = isMagnet || isLocal ? (
    <div className="probe-card">
      <span className="file-icon cat-torrent"><Magnet size={22} /></span>
      <div><strong>{isMagnet ? "Magnet link" : trimmed.split(/[\\/]/).pop()}</strong><span>Files are listed once the torrent's details arrive.</span>{folderLine}</div>
    </div>
  ) : probe && !probe.error && !isVideo && !page ? (
    <div className="probe-card">
      <FileIcon category={effectiveCategory} size={22} />
      <div>
        <strong className="truncate" title={fileName || probe.fileName}>{fileName || probe.fileName || "Unnamed file"}</strong>
        <span>
          {size ? bytes(size) : "Size unknown"}
          {hostOf(probe.finalUrl || trimmed) && <span className="from-host">{hostOf(probe.finalUrl || trimmed)}</span>}
          {probe.resumable === true && <em className="good"><CheckCircle2 size={12} />Can resume</em>}
          {probe.resumable === false && <em className="warn"><AlertTriangle size={12} />Can't resume if interrupted</em>}
        </span>
        {folderLine}
      </div>
    </div>
  ) : probing && !site ? (
    <div className="probe-card loading"><Loader2 className="spin" size={18} /><div><strong>Checking the link…</strong><span>{hostOf(trimmed)}</span></div></div>
  ) : probe?.error && initial?.fromBrowser ? (
    <div className="probe-card">
      <FileIcon category={effectiveCategory} size={22} />
      <div><strong className="truncate" title={trimmed}>{fileName || trimmed.split(/[?#]/)[0].split("/").pop() || trimmed}</strong><span>{hostOf(trimmed)}</span></div>
    </div>
  ) : null;

  // From the browser the address is known, so it moves into More options.
  const showAddress = !initial?.fromBrowser || !trimmed;
  const addressField = (
    <Field label="Address" hint={multiple ? `${links.length} links found. They'll open in Batch download.` : trimmed ? undefined : "A file, a video from YouTube and 1,000 other sites, a magnet link or a torrent"}>
      <div className="input-with-state">
        <input data-autofocus={showAddress ? true : undefined} value={url} onChange={(event) => setUrl(event.target.value)} spellCheck={false}
          placeholder="Paste a link" autoComplete="off" />
        {(probing || video.phase === "checking") && <Loader2 className="spin" size={16} aria-label="Checking the link" />}
      </div>
    </Field>
  );

  return (
    <Modal title={initial?.fromBrowser ? "Download from your browser" : "Add a download"} onClose={onClose} width={520} className="add-dialog"
      footer={<>
        {!multiple && !trimmed && <button className="ghost" onClick={chooseTorrent}>Open torrent file…</button>}
        {!multiple && trimmed && (
          <button type="button" className={`ghost disclosure${advanced ? " open" : ""}`} onClick={() => setAdvanced(!advanced)} aria-expanded={advanced}>
            <ChevronDown size={15} />More options
          </button>
        )}
        <span className="spacer" />
        {!multiple && !isVideo && (
          <div className="split-button">
            <button onClick={() => submit(true)} disabled={busy || !trimmed} data-tip="Adds it to a queue without starting it">Later</button>
            <select value={queueId} onChange={(event) => setQueueId(event.target.value)} aria-label="Queue for Download later" disabled={busy}>
              {queues.map((queue) => <option key={queue.id} value={queue.id}>{queue.name}</option>)}
            </select>
          </div>
        )}
        <button className="primary" data-autofocus={showAddress ? undefined : true} onClick={() => submit(false)} disabled={busy || !trimmed || (isVideo && !video.canStart)}>
          {multiple ? `Add ${links.length} links` : busy ? "Adding…" : isVideo ? video.startLabel : page ? "Download the page" : "Download"}
        </button>
      </>}>
      <form className="stack compact" onSubmit={(event) => { event.preventDefault(); void submit(false); }}>
        {showAddress && addressField}

        {preview}
        {(site || page) && <VideoPanel video={video} known={site} onAsFile={() => setAsFile(trimmed)} />}
        {page && video.phase === "failed" && (
          <p className="form-note"><Globe2 size={14} /><span>This link opens a web page and no video was found on it.</span>
            <button type="button" className="mini-text" onClick={() => onGrab(trimmed)}>List its files</button></p>
        )}
        {probe?.error && <p className="form-note warn"><AlertTriangle size={14} />{probe.error}. You can still try the download.</p>}
        {duplicate && probe && (
          <div className="duplicate-card">
            <p>
              <RotateCcw size={14} />
              <span>{probe.duplicate
                ? <>You downloaded <strong>{probe.duplicate.name}</strong> before, on {shortDate(probe.duplicate.addedAt)}{probe.duplicate.status === "complete" ? "." : ", and it hasn't finished."}</>
                : <>A file named <strong>{probe.fileName}</strong> is already in this folder.</>}</span>
            </p>
            <Segmented label="What to do with the earlier file" value={onDuplicate} onChange={setOnDuplicate} options={[
              { value: "rename", label: "Keep both" },
              { value: "overwrite", label: "Replace" },
            ]} />
            <small className="muted">{onDuplicate === "rename"
              ? "The earlier file stays. The new one gets a number added to its name."
              : probe.duplicate
                ? "The earlier download and its file are deleted, and this one is saved in its place."
                : "The file in the folder is replaced by this download."}</small>
          </div>
        )}

        {advanced && !multiple && (
          <div className="grid-2 advanced">
            {!showAddress && <div className="wide">{addressField}</div>}
            {isVideo && (
              <Field label="Folder" wide>
                <div className="input-with-button">
                  <input value={directory} onChange={(event) => setDirectory(event.target.value)} placeholder="Your Videos or Music folder" spellCheck={false} />
                  <button type="button" onClick={chooseFolder}><FolderOpen size={15} />Browse</button>
                </div>
              </Field>
            )}
            {isVideo && <div className="wide"><VideoOptions video={video} /></div>}
            {!isVideo && <>
              <Field label="Save as">
                <input value={fileName} onChange={(event) => { setFileName(event.target.value); setNameEdited(true); }}
                  placeholder={isMagnet ? "Named by the torrent" : "Detected automatically"} spellCheck={false} />
              </Field>
              <Field label="Category">
                <select value={category} onChange={(event) => setCategory(event.target.value)}>
                  <option value="">{probe?.category ? `Automatic (${probe.category})` : "Automatic"}</option>
                  {categories.map((name) => <option key={name} value={name}>{name}</option>)}
                </select>
              </Field>
              <Field label="Folder" wide>
                <div className="input-with-button">
                  <input value={directory} onChange={(event) => setDirectory(event.target.value)} placeholder={placeholderDir} spellCheck={false} />
                  <button type="button" onClick={chooseFolder}><FolderOpen size={15} />Browse</button>
                </div>
              </Field>
              <div className="check-row wide">
                {directory.trim() && effectiveCategory && (
                  <label className="inline-toggle"><input type="checkbox" checked={remember} onChange={(event) => setRemember(event.target.checked)} />
                    Always save {effectiveCategory} here</label>
                )}
                <label className="inline-toggle"><input type="checkbox" checked={openWhenDone} onChange={(event) => setOpenWhenDone(event.target.checked)} />
                  Open the file when it finishes</label>
              </div>
              <Field label={`Connections: ${connections}`} hint="More connections are usually faster. Some servers allow only a few.">
                <input type="range" min={1} max={16} value={connections} onChange={(event) => setConnections(Number(event.target.value))} />
              </Field>
              <Field label="Speed limit (KB/s)" hint="Leave empty for no limit">
                <input type="number" min={0} value={limit} onChange={(event) => setLimit(event.target.value)} placeholder="No limit" />
              </Field>
              <Field label="Checksum" wide hint="Namao checks the file when it finishes and marks it failed if it doesn't match.">
                <div className="input-with-button">
                  <select value={checksumType} onChange={(event) => setChecksumType(event.target.value)} aria-label="Checksum type">
                    {CHECKSUMS.map((item) => <option key={item.value} value={item.value}>{item.label}</option>)}
                  </select>
                  <input value={checksum} onChange={(event) => setChecksum(event.target.value)} placeholder="Expected value (optional)" spellCheck={false} />
                </div>
              </Field>
              <Field label="Username"><input value={username} onChange={(event) => setUsername(event.target.value)} autoComplete="off" /></Field>
              <Field label="Password"><input type="password" value={password} onChange={(event) => setPassword(event.target.value)} autoComplete="off" /></Field>
              <Field label="Referrer page"><input value={referer} onChange={(event) => setReferer(event.target.value)} spellCheck={false} /></Field>
              <Field label="User agent"><input value={userAgent} onChange={(event) => setUserAgent(event.target.value)} placeholder="Browser default" spellCheck={false} /></Field>
              <Field label="Cookies" wide><input value={cookie} onChange={(event) => setCookie(event.target.value)} placeholder="name=value; other=value" spellCheck={false} /></Field>
              <Field label="Extra headers" hint="One per line, like Authorization: Bearer …"><textarea rows={2} value={headers} onChange={(event) => setHeaders(event.target.value)} spellCheck={false} /></Field>
              <Field label="Mirrors" hint="Other addresses for the same file, one per line"><textarea rows={2} value={mirrors} onChange={(event) => setMirrors(event.target.value)} spellCheck={false} /></Field>
              <Field label="Note" wide><input value={description} onChange={(event) => setDescription(event.target.value)} placeholder="Optional description" /></Field>
            </>}
          </div>
        )}
        {error && <p className="form-error">{error}</p>}
        <button type="submit" hidden aria-hidden="true" tabIndex={-1} />
      </form>
    </Modal>
  );
}
