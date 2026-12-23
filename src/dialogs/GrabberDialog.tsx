import { open } from "@tauri-apps/plugin-dialog";
import { FolderOpen, Loader2, Search } from "lucide-react";
import { useMemo, useState } from "react";
import { api, errorText, type GrabbedLink, type Settings } from "../api";
import { Field, FileIcon, Modal, Toggle } from "../ui";

const PAGE_EXTENSIONS = new Set(["", "html", "htm", "xhtml", "php", "asp", "aspx", "jsp", "cgi", "shtml"]);

function markPages(link: GrabbedLink): GrabbedLink {
  return PAGE_EXTENSIONS.has(link.extension.toLowerCase()) ? { ...link, category: "Pages" } : link;
}

function categorize(url: string, settings: Settings): GrabbedLink {
  let name = url;
  try { name = decodeURIComponent(new URL(url).pathname.split("/").filter(Boolean).pop() ?? url); } catch { /* keep the raw url */ }
  const extension = (name.match(/\.([a-z0-9]{1,8})$/i)?.[1] ?? "").toLowerCase();
  const category = Object.entries(settings.categoryExtensions).find(([, list]) => list.includes(extension))?.[0] ?? (extension ? "Other" : "Pages");
  return markPages({ url, name, extension, category, text: "" });
}

export function GrabberDialog({ initialUrl, initialLinks, initialTitle, settings, onClose, onToast }: {
  initialUrl?: string;
  initialLinks?: { url: string; text: string }[];
  initialTitle?: string;
  settings: Settings;
  onClose: () => void;
  onToast: (text: string, tone?: "ok" | "error") => void;
}) {
  const [url, setUrl] = useState(initialUrl ?? "");
  const [depth, setDepth] = useState(0);
  const [sameSite, setSameSite] = useState(true);
  const [links, setLinks] = useState<GrabbedLink[]>(() =>
    (initialLinks ?? []).map((link) => ({ ...categorize(link.url, settings), text: link.text })));
  const [title, setTitle] = useState(initialTitle ?? "");
  const [scanned, setScanned] = useState(0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [filter, setFilter] = useState("files");
  const [query, setQuery] = useState("");
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [directory, setDirectory] = useState("");

  const grab = async () => {
    setBusy(true); setError("");
    try {
      const result = await api.grabLinks(url.trim(), depth, sameSite);
      setLinks(result.links.map(markPages));
      setTitle(result.title);
      setScanned(result.pagesScanned);
      setPicked(new Set());
    } catch (err) { setError(errorText(err)); } finally { setBusy(false); }
  };

  const groups = useMemo(() => {
    const counts = new Map<string, number>();
    for (const link of links) counts.set(link.category, (counts.get(link.category) ?? 0) + 1);
    return [...counts.entries()].sort((a, b) => b[1] - a[1]);
  }, [links]);

  const visible = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return links.filter((link) => {
      if (filter === "files" && link.category === "Pages") return false;
      if (filter !== "files" && filter !== "all" && link.category !== filter) return false;
      return !needle || link.url.toLowerCase().includes(needle) || link.text.toLowerCase().includes(needle);
    });
  }, [links, filter, query]);

  const allPicked = visible.length > 0 && visible.every((link) => picked.has(link.url));

  const download = async () => {
    const sources = links.filter((link) => picked.has(link.url)).map((link) => link.url);
    if (!sources.length) return;
    setBusy(true);
    try {
      const result = await api.addBatch(sources.slice(0, 1000), { directory });
      onToast(`Added ${result.added} download${result.added === 1 ? "" : "s"}${result.errors.length ? `, ${result.errors.length} skipped` : ""}`,
        result.errors.length && !result.added ? "error" : "ok");
      onClose();
    } catch (err) { setError(errorText(err)); } finally { setBusy(false); }
  };

  return (
    <Modal title={title ? `Links on ${title}` : "Site grabber"} onClose={onClose} width={760} className="tall" footer={<>
      <div className="input-with-button footer-folder">
        <input value={directory} onChange={(event) => setDirectory(event.target.value)} placeholder="Sorted by category" aria-label="Folder" spellCheck={false} />
        <button type="button" onClick={async () => { const value = await open({ directory: true, defaultPath: settings.downloadDir }); if (typeof value === "string") setDirectory(value); }}>
          <FolderOpen size={15} />
        </button>
      </div>
      <span className="spacer" />
      <button onClick={onClose}>Cancel</button>
      <button className="primary" onClick={download} disabled={busy || picked.size === 0}>Download {picked.size || ""} file{picked.size === 1 ? "" : "s"}</button>
    </>}>
      <div className="stack">
        {!initialLinks?.length && (
          <div className="grabber-bar">
            <Field label="Web page">
              <input data-autofocus value={url} onChange={(event) => setUrl(event.target.value)} spellCheck={false} placeholder="https://example.com/gallery"
                onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); void grab(); } }} />
            </Field>
            <Field label="Look in">
              <select value={depth} onChange={(event) => setDepth(Number(event.target.value))}>
                <option value={0}>This page</option><option value={1}>This page and pages it links to</option><option value={2}>Two levels deep</option>
              </select>
            </Field>
            <button className="primary" onClick={grab} disabled={busy || !/^https?:\/\//i.test(url.trim())}>
              {busy ? <Loader2 size={15} className="spin" /> : <Search size={15} />}Find files
            </button>
          </div>
        )}
        {!initialLinks?.length && depth > 0 && <Toggle checked={sameSite} onChange={setSameSite} label="Stay on the same site" />}
        {error && <p className="form-error">{error}</p>}

        {links.length > 0 && (
          <>
            <div className="chips" role="tablist" aria-label="Filter by type">
              <button className={filter === "files" ? "on" : ""} onClick={() => setFilter("files")}>Files {links.filter((l) => l.category !== "Pages").length}</button>
              {groups.map(([name, count]) => (
                <button key={name} className={filter === name ? "on" : ""} onClick={() => setFilter(name)}>{name} {count}</button>
              ))}
              <button className={filter === "all" ? "on" : ""} onClick={() => setFilter("all")}>Everything {links.length}</button>
              <input className="chip-search" value={query} onChange={(event) => setQuery(event.target.value)} placeholder="Filter, e.g. .pdf" aria-label="Filter links" />
            </div>
            <div className="pick-list grab">
              <div className="list-actions">
                <label><input type="checkbox" checked={allPicked} onChange={() => {
                  const next = new Set(picked);
                  for (const link of visible) { if (allPicked) next.delete(link.url); else next.add(link.url); }
                  setPicked(next);
                }} />{allPicked ? "Unselect shown" : `Select ${visible.length} shown`}</label>
                {scanned > 0 && <span className="muted">{scanned} page{scanned === 1 ? "" : "s"} scanned</span>}
              </div>
              <ul>
                {visible.slice(0, 2000).map((link) => (
                  <li key={link.url}>
                    <label>
                      <input type="checkbox" checked={picked.has(link.url)} onChange={(event) => {
                        const next = new Set(picked);
                        if (event.target.checked) next.add(link.url); else next.delete(link.url);
                        setPicked(next);
                      }} />
                      <FileIcon category={link.category} size={14} />
                      <span className="truncate" title={link.url}>{link.name || link.url}</span>
                      <span className="truncate muted">{link.text}</span>
                    </label>
                  </li>
                ))}
              </ul>
            </div>
          </>
        )}
        {!links.length && !busy && !error && (
          <p className="muted">Namao lists every file a page links to, such as images, videos, archives and documents, so you can download them all at once.</p>
        )}
      </div>
    </Modal>
  );
}
