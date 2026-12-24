import { X } from "lucide-react";
import { useEffect, useRef, useState, type DragEvent } from "react";
import { api, errorText, on, type Stats } from "./api";
import { applyTheme } from "./App";
import { Logo } from "./components/Sidebar";
import { bytes, extractLinks } from "./format";

function toBase64(buffer: ArrayBuffer): string {
  const data = new Uint8Array(buffer);
  let binary = "";
  for (let i = 0; i < data.length; i += 0x8000) binary += String.fromCharCode(...data.subarray(i, i + 0x8000));
  return btoa(binary);
}

/** The small floating window: drop links here from any app. */
export function DropBox() {
  const [stats, setStats] = useState<Stats>({ downloadSpeed: 0, uploadSpeed: 0, active: 0 });
  const [over, setOver] = useState(false);
  const [note, setNote] = useState("");
  const depth = useRef(0);
  const noteTimer = useRef(0);

  useEffect(() => {
    document.documentElement.classList.add("dropbox-root");
    // Follow theme changes made in the main window.
    const onStorage = (event: StorageEvent) => {
      if (event.key === "namao-theme") applyTheme(event.newValue === "light" || event.newValue === "dark" ? event.newValue : "system");
    };
    window.addEventListener("storage", onStorage);
    const off = on<Stats>("stats", setStats);
    return () => { off(); window.removeEventListener("storage", onStorage); };
  }, []);

  const flash = (text: string) => {
    setNote(text);
    window.clearTimeout(noteTimer.current);
    noteTimer.current = window.setTimeout(() => setNote(""), 2500);
  };

  const onDrop = async (event: DragEvent) => {
    event.preventDefault();
    depth.current = 0;
    setOver(false);
    try {
      const files = [...event.dataTransfer.files].filter((file) => /\.(torrent|metalink|meta4)$/i.test(file.name) && file.size < 32 * 1024 * 1024);
      for (const file of files) await api.addMetadataBytes(file.name, toBase64(await file.arrayBuffer()));
      if (files.length) { flash(files.length === 1 ? "Torrent added" : `${files.length} torrents added`); return; }
      const links = extractLinks(event.dataTransfer.getData("text/uri-list") || event.dataTransfer.getData("text/plain"));
      if (!links.length) { flash("No link found"); return; }
      const count = await api.submitLinks(links);
      flash(count === 1 ? "Link sent" : `${count} links sent`);
    } catch (error) { flash(errorText(error)); }
  };

  const busy = stats.active > 0;
  return (
    <div className={`dropbox${over ? " over" : ""}${busy ? " busy" : ""}`} data-tauri-drag-region
      onDoubleClick={() => { api.showMain().catch(() => {}); }}
      onDragEnter={(event) => { event.preventDefault(); depth.current += 1; setOver(true); }}
      onDragOver={(event) => { event.preventDefault(); event.dataTransfer.dropEffect = "copy"; }}
      onDragLeave={() => { depth.current = Math.max(0, depth.current - 1); if (!depth.current) setOver(false); }}
      onDrop={onDrop} title="Drop links here. Double-click to open Namao.">
      <span className="dropbox-logo" data-tauri-drag-region><Logo size={30} /></span>
      <span className="dropbox-text" data-tauri-drag-region>
        <strong data-tauri-drag-region>{over ? "Drop to download" : note || (busy ? `${bytes(stats.downloadSpeed)}/s` : "Namao")}</strong>
        <small data-tauri-drag-region>{busy ? `${stats.active} downloading` : "Drop links here"}</small>
      </span>
      <button className="dropbox-close" aria-label="Hide the drop box" onClick={() => { api.setDropBox(false).catch(() => {}); }}><X size={12} /></button>
    </div>
  );
}
