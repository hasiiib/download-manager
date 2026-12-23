import { disable as disableAutostart, enable as enableAutostart, isEnabled as autostartEnabled } from "@tauri-apps/plugin-autostart";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Download as DownloadIcon, ExternalLink, FolderOpen, PartyPopper, Rocket } from "lucide-react";
import { useEffect, useState } from "react";
import { api, errorText, type Settings, type UpdateInfo } from "../api";
import { Logo } from "../components/Sidebar";
import { MOD } from "../components/Toolbar";
import { bytes } from "../format";
import { Current, Field, Modal, Segmented, Toggle } from "../ui";
import type { Theme } from "./SettingsDialog";

export type UpdatePhase = { kind: "offer" } | { kind: "downloading"; gid: string; progress: number } | { kind: "ready"; gid: string } | { kind: "failed"; message: string };

/** Release notes from GitHub are markdown. Show them as plain, readable lines. */
function plainNotes(notes: string): string[] {
  return notes
    .split(/\r?\n/)
    .map((line) => line.replace(/^#+\s*/, "").replace(/\*\*(.+?)\*\*/g, "$1").replace(/\[(.+?)\]\((.+?)\)/g, "$1").replace(/^[-*]\s+/, "• ").trimEnd())
    .filter((line, index, list) => line || (index > 0 && list[index - 1]))
    .slice(0, 40);
}

export function UpdateDialog({ info, phase, onNow, onLater, onSkip, onInstall, onClose }: {
  info: UpdateInfo;
  phase: UpdatePhase;
  onNow: () => void;
  onLater: () => void;
  onSkip: () => void;
  onInstall: () => void;
  onClose: () => void;
}) {
  const notes = plainNotes(info.notes);
  const published = info.publishedAt ? new Date(info.publishedAt).toLocaleDateString(undefined, { dateStyle: "medium" }) : "";
  const footer = phase.kind === "offer" ? <>
    <button className="ghost" onClick={onSkip}>Skip this version</button>
    <span className="spacer" />
    <button onClick={onLater}>Later</button>
    <button className="primary" onClick={onNow}><DownloadIcon size={15} />{info.assetUrl ? "Download now" : "Open download page"}</button>
  </> : phase.kind === "downloading" ? <>
    <span className="spacer" />
    <button onClick={onClose}>Hide</button>
  </> : phase.kind === "ready" ? <>
    <span className="spacer" />
    <button onClick={onClose}>Install later</button>
    <button className="primary" onClick={onInstall}><Rocket size={15} />Install and restart</button>
  </> : <>
    <button className="ghost" onClick={() => openUrl(info.pageUrl).catch(() => {})}><ExternalLink size={14} />Release page</button>
    <span className="spacer" />
    <button onClick={onClose}>Close</button>
    <button className="primary" onClick={onNow}>Try again</button>
  </>;

  return (
    <Modal title="Update available" onClose={phase.kind === "offer" ? onLater : onClose} width={500} className="update" footer={footer}>
      <div className="update-hero">
        <Logo size={44} />
        <div>
          <strong>Namao {info.version}</strong>
          <span className="muted">You have {info.current}{published ? `. Released ${published}` : ""}{info.assetSize ? `. ${bytes(info.assetSize)}` : ""}</span>
        </div>
      </div>
      {phase.kind === "downloading" && (
        <div className="update-progress">
          <Current value={phase.progress} state="flow" />
          <span className="num muted">{Math.floor(phase.progress)}%. Downloading with Namao. You can keep working.</span>
        </div>
      )}
      {phase.kind === "ready" && <p className="form-note good"><PartyPopper size={14} />Downloaded. Namao closes, installs the new version over this one and opens again.</p>}
      {phase.kind === "failed" && <p className="form-error">{phase.message}</p>}
      {notes.length > 0 && phase.kind === "offer" && (
        <div className="update-notes" aria-label="What's new">
          {notes.map((line, index) => line ? <p key={index}>{line}</p> : <br key={index} />)}
        </div>
      )}
    </Modal>
  );
}

export function WelcomeDialog({ settings, theme, onTheme, onDone, onToast }: {
  settings: Settings;
  theme: Theme;
  onTheme: (theme: Theme) => void;
  onDone: (settings: Settings) => void;
  onToast: (text: string, tone?: "ok" | "error") => void;
}) {
  const [folder, setFolder] = useState(settings.downloadDir);
  const [capture, setCapture] = useState(settings.browserIntegration);
  const [clipboard, setClipboard] = useState(settings.clipboardMonitor);
  const [autostart, setAutostart] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => { autostartEnabled().then(setAutostart).catch(() => setAutostart(null)); }, []);

  const exportExtension = async (browser: "chromium" | "firefox") => {
    const target = await open({ directory: true, title: "Choose where to put the extension folder" });
    if (typeof target !== "string") return;
    try { onToast(`Extension saved to ${await api.exportExtension(browser, target)}`); } catch (err) { onToast(errorText(err), "error"); }
  };

  const finish = async () => {
    setBusy(true);
    const next = { ...settings, downloadDir: folder.trim() || settings.downloadDir, browserIntegration: capture, clipboardMonitor: clipboard };
    try {
      await api.saveSettings(next);
      if (autostart !== null) { if (autostart) await enableAutostart(); else await disableAutostart(); }
      onDone(await api.getSettings());
    } catch (err) { onToast(errorText(err), "error"); setBusy(false); }
  };

  return (
    <Modal title="Welcome to Namao" onClose={finish} width={560} className="welcome" footer={<>
      <span className="muted small">You can change all of this later in Settings.</span>
      <span className="spacer" />
      <button className="primary" onClick={finish} disabled={busy}>Start downloading</button>
    </>}>
      <div className="welcome-hero">
        <Logo size={52} />
        <p>Namao splits every file into up to 16 parts and downloads them at once, resumes after a dropped connection, and takes over downloads from your browser.</p>
      </div>
      <div className="stack">
        <Field label="Save downloads in">
          <div className="input-with-button">
            <input value={folder} onChange={(event) => setFolder(event.target.value)} spellCheck={false} />
            <button type="button" onClick={async () => { const value = await open({ directory: true, defaultPath: folder }); if (typeof value === "string") setFolder(value); }}>
              <FolderOpen size={15} />Browse
            </button>
          </div>
        </Field>
        <Field label="Appearance">
          <Segmented label="Theme" value={theme} onChange={onTheme} options={[
            { value: "system", label: "Match system" }, { value: "light", label: "Light" }, { value: "dark", label: "Dark" },
          ]} />
        </Field>
        <Toggle checked={capture} onChange={setCapture} label="Take over downloads from the browser" hint="Needs the Namao extension. Add it now or later from Settings, Browser." />
        {capture && (
          <div className="button-row indent">
            <button onClick={() => exportExtension("chromium")}>Extension for Chrome, Edge, Brave</button>
            <button onClick={() => exportExtension("firefox")}>For Firefox</button>
          </div>
        )}
        <Toggle checked={clipboard} onChange={setClipboard} label="Offer to download links you copy" />
        <Toggle checked={autostart ?? false} disabled={autostart === null} onChange={setAutostart} label="Open Namao when you sign in" />
      </div>
    </Modal>
  );
}

const SHORTCUTS: [string, string][] = [
  [`${MOD}N`, "Add a download"],
  [`${MOD}V`, "Download the link on the clipboard"],
  [`${MOD}F`, "Search"],
  [`${MOD}A`, "Select everything in the list"],
  ["Space", "Pause or resume the selection"],
  ["Enter", "Open a finished file"],
  [MOD === "⌘" ? "⌘⌫" : "Delete", "Delete the selection"],
  ["↑ ↓", "Move through the list. Hold Shift to select"],
  ["I", "Show or hide details"],
  [`${MOD}J`, "Scheduler"],
  [`${MOD},`, "Settings"],
  ["?", "This list"],
];

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  return (
    <Modal title="Keyboard shortcuts" onClose={onClose} width={440} footer={<><span className="spacer" /><button className="primary" onClick={onClose}>Done</button></>}>
      <dl className="shortcuts">
        {SHORTCUTS.map(([keys, label]) => <div key={keys}><dt><kbd>{keys}</kbd></dt><dd>{label}</dd></div>)}
      </dl>
    </Modal>
  );
}
