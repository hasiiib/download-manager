import { open } from "@tauri-apps/plugin-dialog";
import { FileUp, FolderOpen } from "lucide-react";
import { useMemo, useState } from "react";
import { api, errorText, type Settings } from "../api";
import { expandPattern, extractLinks, isVideoPage } from "../format";
import { Field, Modal, Segmented, Toggle } from "../ui";

export function BatchDialog({ initial, settings, categories, onClose, onToast }: {
  initial?: string[];
  settings: Settings;
  categories: string[];
  onClose: () => void;
  onToast: (text: string, tone?: "ok" | "error") => void;
}) {
  const [mode, setMode] = useState<"list" | "pattern">("list");
  const [text, setText] = useState((initial ?? []).join("\n"));
  const [pattern, setPattern] = useState("https://example.com/photos/img[001-050].jpg");
  const [step, setStep] = useState(1);
  const [directory, setDirectory] = useState("");
  const [category, setCategory] = useState("");
  const [later, setLater] = useState(false);
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<string[]>([]);

  const links = useMemo(() => mode === "list" ? extractLinks(text) : expandPattern(pattern.trim(), step).filter((link) => /^(https?|ftp):\/\//i.test(link)), [mode, text, pattern, step]);
  const validPattern = mode === "list" || /\[[^\]]+-[^\]]+\]/.test(pattern);

  const importFile = async () => {
    const picked = await open({ multiple: false, filters: [{ name: "Text or link list", extensions: ["txt", "lst", "csv", "html", "htm"] }] });
    if (typeof picked !== "string") return;
    try {
      const imported = await api.readLinkFile(picked);
      setMode("list");
      setText((current) => [current.trim(), ...imported].filter(Boolean).join("\n"));
    } catch (error) { onToast(errorText(error), "error"); }
  };

  const chooseFolder = async () => {
    const picked = await open({ directory: true, defaultPath: directory || settings.downloadDir });
    if (typeof picked === "string") setDirectory(picked);
  };

  const submit = async () => {
    if (!links.length) return;
    setBusy(true); setErrors([]);
    try {
      const videos = links.filter(isVideoPage);
      const files = links.filter((link) => !isVideoPage(link));
      const result = files.length ? await api.addBatch(files, { directory, category, startPaused: later }) : { added: 0, errors: [] as string[] };
      for (const source of videos) {
        try {
          await api.startMedia({ source, title: "", format: "best", playlist: false, playlistItems: [], downloadDir: directory.trim() || null, subtitles: false, cookiesBrowser: "" });
          result.added += 1;
        } catch (error) { result.errors.push(`${source}: ${errorText(error)}`); }
      }
      if (result.errors.length) setErrors(result.errors);
      if (result.added) onToast(`Added ${result.added} download${result.added === 1 ? "" : "s"}`);
      if (!result.errors.length) onClose();
    } catch (error) {
      setErrors([errorText(error)]);
    } finally { setBusy(false); }
  };

  return (
    <Modal title="Batch download" onClose={onClose} width={640} footer={<>
      <button className="ghost" onClick={importFile}><FileUp size={15} />Import from file…</button>
      <span className="spacer" />
      <button onClick={onClose}>Cancel</button>
      <button className="primary" onClick={submit} disabled={busy || !links.length || !validPattern}>
        {busy ? "Adding…" : `Add ${links.length || ""} download${links.length === 1 ? "" : "s"}`}
      </button>
    </>}>
      <div className="stack">
        <Segmented label="How to add links" value={mode} onChange={setMode} options={[
          { value: "list", label: "Paste a list" }, { value: "pattern", label: "Numbered pattern" },
        ]} />
        {mode === "list" ? (
          <Field label="Links" hint="Paste text that contains links. Namao picks out every address and skips duplicates.">
            <textarea data-autofocus rows={8} value={text} onChange={(event) => setText(event.target.value)} spellCheck={false}
              placeholder={"https://example.com/part1.zip\nhttps://example.com/part2.zip"} />
          </Field>
        ) : (
          <>
            <Field label="Address pattern" hint="Put a range in square brackets: [1-20], [001-120] keeps leading zeros, [a-z] for letters.">
              <input data-autofocus value={pattern} onChange={(event) => setPattern(event.target.value)} spellCheck={false} />
            </Field>
            <div className="grid-2">
              <Field label="Step"><input type="number" min={1} max={100} value={step} onChange={(event) => setStep(Math.max(1, Number(event.target.value) || 1))} /></Field>
              <div className="pattern-preview">
                {validPattern && links.length > 0
                  ? <><span className="truncate">{links[0]}</span><span className="muted">…</span><span className="truncate">{links[links.length - 1]}</span></>
                  : <span className="muted">Add a range like [1-10] to the address.</span>}
              </div>
            </div>
          </>
        )}
        <div className="grid-2">
          <Field label="Folder">
            <div className="input-with-button">
              <input value={directory} onChange={(event) => setDirectory(event.target.value)} placeholder="Sorted by category" spellCheck={false} />
              <button type="button" onClick={chooseFolder}><FolderOpen size={15} />Browse</button>
            </div>
          </Field>
          <Field label="Category">
            <select value={category} onChange={(event) => setCategory(event.target.value)}>
              <option value="">Automatic</option>
              {categories.map((name) => <option key={name}>{name}</option>)}
            </select>
          </Field>
        </div>
        <Toggle checked={later} onChange={setLater} label="Add to the queue paused" hint="Start them later from the queue or with the scheduler." />
        {errors.length > 0 && (
          <div className="form-error list">
            {errors.slice(0, 6).map((line) => <p key={line}>{line}</p>)}
            {errors.length > 6 && <p>and {errors.length - 6} more</p>}
          </div>
        )}
      </div>
    </Modal>
  );
}
