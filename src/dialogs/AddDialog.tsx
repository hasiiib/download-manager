import { open } from "@tauri-apps/plugin-dialog";
import { AlertTriangle, CheckCircle2, ChevronDown, FolderOpen, Loader2, Magnet, RotateCcw } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, errorText, type Download, type DownloadOptions, type Probe, type Queue, type Settings } from "../api";
import { bytes, extractLinks, shortDate } from "../format";
import { Field, FileIcon, Modal } from "../ui";

export interface AddInitial {
  url?: string;
  referrer?: string;
  cookies?: string;
  userAgent?: string;
  fileName?: string;
  fileSize?: number;
  fromBrowser?: boolean;
}

const CHECKSUMS = [
  { value: "sha-256", label: "SHA-256" }, { value: "sha-1", label: "SHA-1" }, { value: "md5", label: "MD5" }, { value: "sha-512", label: "SHA-512" },
];

function probeable(url: string): boolean {
  return /^(https?|ftp):\/\/\S+$/i.test(url.trim());
}

export function AddDialog({ initial, settings, categories, queues, onClose, onAdded, onBatch, onToast, onSettings }: {
  initial?: AddInitial;
  settings: Settings;
  categories: string[];
  queues: Queue[];
  onClose: () => void;
  onAdded: (download: Download, openWhenDone: boolean) => void;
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

  useEffect(() => {
    if (!probeable(trimmed) || multiple) { setProbe(null); setProbing(false); return; }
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
  }, [trimmed, multiple]);

  const effectiveCategory = category || probe?.category || "";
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
    };
    setBusy(true); setError("");
    try {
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

  const preview = isMagnet || isLocal ? (
    <div className="probe-card">
      <span className="file-icon cat-torrent"><Magnet size={22} /></span>
      <div><strong>{isMagnet ? "Magnet link" : trimmed.split(/[\\/]/).pop()}</strong><span>Files are listed once the torrent's details arrive.</span></div>
    </div>
  ) : probe && !probe.error ? (
    <div className="probe-card">
      <FileIcon category={effectiveCategory} size={22} />
      <div>
        <strong className="truncate" title={probe.fileName}>{probe.fileName || "Unnamed file"}</strong>
        <span>
          {size ? bytes(size) : "Size unknown"}
          {probe.resumable === true && <em className="good"><CheckCircle2 size={12} />Can resume</em>}
          {probe.resumable === false && <em className="warn"><AlertTriangle size={12} />Can't resume if interrupted</em>}
        </span>
      </div>
    </div>
  ) : null;

  return (
    <Modal title={initial?.fromBrowser ? "Download from your browser" : "Add a download"} onClose={onClose} width={620}
      footer={<>
        {!multiple && !isMagnet && !isLocal && <button className="ghost" onClick={chooseTorrent}>Open torrent file…</button>}
        <span className="spacer" />
        {!multiple && (
          <div className="split-button">
            <button onClick={() => submit(true)} disabled={busy || !trimmed} data-tip="Adds it to a queue without starting it">Download later</button>
            <select value={queueId} onChange={(event) => setQueueId(event.target.value)} aria-label="Queue for Download later" disabled={busy}>
              {queues.map((queue) => <option key={queue.id} value={queue.id}>{queue.name}</option>)}
            </select>
          </div>
        )}
        <button className="primary" onClick={() => submit(false)} disabled={busy || !trimmed}>
          {multiple ? `Add ${links.length} links` : busy ? "Adding…" : "Start download"}
        </button>
      </>}>
      <form className="stack" onSubmit={(event) => { event.preventDefault(); void submit(false); }}>
        <Field label="Address" hint={multiple ? `${links.length} links found. They'll open in Batch download.` : "Web, FTP or magnet link, or a .torrent file"}>
          <div className="input-with-state">
            <input data-autofocus value={url} onChange={(event) => setUrl(event.target.value)} spellCheck={false}
              placeholder="https://example.com/file.zip" autoComplete="off" />
            {probing && <Loader2 className="spin" size={16} aria-label="Checking the link" />}
          </div>
        </Field>

        {preview}
        {probe?.error && <p className="form-note warn"><AlertTriangle size={14} />{probe.error}. You can still try the download.</p>}
        {probe?.duplicate && (
          <p className="form-note warn">
            <RotateCcw size={14} />
            You already added this link on {shortDate(probe.duplicate.addedAt)}
            {probe.duplicate.status === "complete" ? " and it finished." : "."} Adding it again saves a second copy.
          </p>
        )}
        {probe?.fileExists && !probe.duplicate && (
          <p className="form-note"><AlertTriangle size={14} />A file with this name is already in the folder.
            {settings.duplicateAction === "rename" ? " The new one gets a number added to its name." : " It will be replaced."}</p>
        )}

        {!multiple && (
          <div className="grid-2">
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
          </div>
        )}

        {!multiple && (
          <button type="button" className={`disclosure${advanced ? " open" : ""}`} onClick={() => setAdvanced(!advanced)} aria-expanded={advanced}>
            <ChevronDown size={15} />More options
          </button>
        )}
        {advanced && !multiple && (
          <div className="grid-2 advanced">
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
          </div>
        )}
        {error && <p className="form-error">{error}</p>}
      </form>
    </Modal>
  );
}
