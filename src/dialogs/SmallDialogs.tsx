import { Loader2, Rss, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { api, errorText, type FeedPreview, type FeedSubscription, type TorrentFile } from "../api";
import { bytes, shortDate } from "../format";
import { Field, Modal, Toggle } from "../ui";

export function DeleteDialog({ count, anyFinished, onClose, onConfirm }: {
  count: number; anyFinished: boolean; onClose: () => void; onConfirm: (deleteFiles: boolean) => Promise<void>;
}) {
  const [deleteFiles, setDeleteFiles] = useState(false);
  const [busy, setBusy] = useState(false);
  return (
    <Modal title={count === 1 ? "Delete this download?" : `Delete ${count} downloads?`} onClose={onClose} width={460} footer={<>
      <button onClick={onClose}>Cancel</button>
      <button className={deleteFiles ? "danger" : "primary"} disabled={busy}
        onClick={async () => { setBusy(true); try { await onConfirm(deleteFiles); onClose(); } finally { setBusy(false); } }}>
        {deleteFiles ? "Delete from list and disk" : "Remove from list"}
      </button>
    </>}>
      <div className="stack">
        <p>Running downloads are stopped first.</p>
        <Toggle checked={deleteFiles} onChange={setDeleteFiles}
          label="Also delete the files from disk"
          hint={anyFinished ? "Finished files are moved out of your folders permanently." : "Removes the partly downloaded data."} />
      </div>
    </Modal>
  );
}

export function TorrentFilesDialog({ gid, onClose, onToast }: { gid: string; onClose: () => void; onToast: (text: string, tone?: "ok" | "error") => void }) {
  const [files, setFiles] = useState<TorrentFile[] | null>(null);
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let cancelled = false;
    let timer = 0;
    const load = () => api.torrentFiles(gid).then((list) => {
      if (cancelled) return;
      setFiles(list); setError("");
      setPicked(new Set(list.filter((file) => file.selected).map((file) => file.index)));
    }).catch((err) => {
      if (cancelled) return;
      setError(errorText(err));
      timer = window.setTimeout(load, 2000);
    });
    void load();
    return () => { cancelled = true; window.clearTimeout(timer); };
  }, [gid]);

  const total = (files ?? []).filter((file) => picked.has(file.index)).reduce((sum, file) => sum + file.length, 0);

  const apply = async () => {
    if (!picked.size) { setError("Choose at least one file"); return; }
    setBusy(true);
    try { await api.selectTorrentFiles(gid, [...picked].sort((a, b) => a - b)); onToast("File choice saved"); onClose(); }
    catch (err) { setError(errorText(err)); } finally { setBusy(false); }
  };

  return (
    <Modal title="Choose files to download" onClose={onClose} width={640} className="tall" footer={<>
      <span className="muted num">{picked.size} files, {bytes(total, "0 B")}</span>
      <span className="spacer" />
      <button onClick={onClose}>Cancel</button>
      <button className="primary" onClick={apply} disabled={busy || !files}>Download selected</button>
    </>}>
      {!files ? (
        <p className="muted"><Loader2 size={14} className="spin" /> {error || "Getting the file list…"}</p>
      ) : (
        <div className="pick-list">
          <div className="list-actions">
            <button onClick={() => setPicked(new Set(files.map((file) => file.index)))}>Select all</button>
            <button onClick={() => setPicked(new Set())}>Clear</button>
          </div>
          <ul>
            {files.map((file) => (
              <li key={file.index}>
                <label>
                  <input type="checkbox" checked={picked.has(file.index)} onChange={(event) => {
                    const next = new Set(picked);
                    if (event.target.checked) next.add(file.index); else next.delete(file.index);
                    setPicked(next);
                  }} />
                  <span className="truncate" title={file.path}>{file.path}</span>
                  <span className="num muted">{bytes(file.length)}</span>
                </label>
              </li>
            ))}
          </ul>
          {error && <p className="form-error">{error}</p>}
        </div>
      )}
    </Modal>
  );
}

export function FeedsDialog({ onClose, onToast, onDownload }: {
  onClose: () => void; onToast: (text: string, tone?: "ok" | "error") => void; onDownload: (url: string) => void;
}) {
  const [feeds, setFeeds] = useState<FeedSubscription[]>([]);
  const [url, setUrl] = useState("");
  const [preview, setPreview] = useState<FeedPreview | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const refresh = () => api.listFeeds().then(setFeeds).catch((err) => setError(errorText(err)));
  useEffect(() => { void refresh(); }, []);

  const inspect = async () => {
    setBusy(true); setError(""); setPreview(null);
    try { setPreview(await api.inspectFeed(url.trim())); } catch (err) { setError(errorText(err)); } finally { setBusy(false); }
  };

  const subscribe = async () => {
    setBusy(true); setError("");
    try {
      const feed = await api.subscribeFeed(url.trim());
      onToast(`Following ${feed.title || feed.source}`);
      setUrl(""); setPreview(null);
      await refresh();
    } catch (err) { setError(errorText(err)); } finally { setBusy(false); }
  };

  return (
    <Modal title="RSS feeds" onClose={onClose} width={680} className="tall" footer={<><span className="spacer" /><button onClick={onClose}>Done</button></>}>
      <div className="stack">
        <p className="muted">Follow a podcast or release feed. Namao checks it every few minutes and can download new files on its own.</p>
        <Field label="Feed address">
          <div className="input-with-button">
            <input data-autofocus value={url} onChange={(event) => setUrl(event.target.value)} placeholder="https://example.com/feed.xml" spellCheck={false}
              onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); void inspect(); } }} />
            <button onClick={inspect} disabled={busy || !/^https?:\/\//i.test(url.trim())}>{busy ? <Loader2 size={15} className="spin" /> : null}Preview</button>
            <button className="primary" onClick={subscribe} disabled={busy || !/^https?:\/\//i.test(url.trim())}><Rss size={14} />Follow</button>
          </div>
        </Field>
        {error && <p className="form-error">{error}</p>}
        {preview && (
          <div className="pick-list">
            <div className="list-actions"><strong>{preview.title}</strong><span className="muted">{preview.entries.length} items</span></div>
            <ul>
              {preview.entries.slice(0, 50).map((entry) => (
                <li key={entry.source}>
                  <span className="truncate" title={entry.source}>{entry.title || entry.source}</span>
                  <button className="mini-text" onClick={() => onDownload(entry.source)}>Download</button>
                </li>
              ))}
            </ul>
          </div>
        )}
        <h4 className="section-title">Following</h4>
        {feeds.length === 0 ? <p className="muted">No feeds yet.</p> : (
          <ul className="feed-list">
            {feeds.map((feed) => (
              <li key={feed.id}>
                <div>
                  <strong className="truncate">{feed.title || feed.source}</strong>
                  <span className={feed.error ? "error-text" : "muted"}>
                    {feed.error ?? (feed.lastCheckedUnix ? `Checked ${shortDate(feed.lastCheckedUnix)}` : "Not checked yet")}
                  </span>
                </div>
                <Toggle checked={feed.autoDownload} label="Download new items"
                  onChange={(value) => api.setFeedAuto(feed.id, value).then(refresh).catch((err) => onToast(errorText(err), "error"))} />
                <button className="icon-button" aria-label="Stop following" title="Stop following"
                  onClick={() => api.removeFeed(feed.id).then(refresh).catch((err) => onToast(errorText(err), "error"))}><Trash2 size={14} /></button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </Modal>
  );
}
