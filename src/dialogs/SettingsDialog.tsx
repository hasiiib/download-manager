import { disable as disableAutostart, enable as enableAutostart, isEnabled as autostartEnabled } from "@tauri-apps/plugin-autostart";
import { open } from "@tauri-apps/plugin-dialog";
import { AlertCircle, CheckCircle2, FolderOpen, LoaderCircle, Plus, Rocket, Sparkles, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { api, errorText, on, type AppInfo, type ExtensionContact, type MediaTools, type Settings, type UpdateInfo } from "../api";
import { shortDate } from "../format";
import { Current, Field, Modal, Segmented, Toggle } from "../ui";
import type { UpdatePhase } from "./AppDialogs";
import { ExtensionDialog } from "./ExtensionDialog";

export type Theme = "system" | "light" | "dark";
export type SettingsTab = "general" | "connection" | "categories" | "browser" | "sites" | "advanced";
type Tab = SettingsTab;

const TABS: { value: Tab; label: string }[] = [
  { value: "general", label: "General" },
  { value: "connection", label: "Connection" },
  { value: "categories", label: "Categories" },
  { value: "browser", label: "Browser" },
  { value: "sites", label: "Site logins" },
  { value: "advanced", label: "Advanced and about" },
];

function NumberField({ label, value, min, max, onChange, hint, suffix }: {
  label: string; value: number; min: number; max: number; onChange: (value: number) => void; hint?: string; suffix?: string;
}) {
  return (
    <Field label={label} hint={hint}>
      <div className="input-suffix">
        <input type="number" min={min} max={max} value={value}
          onChange={(event) => onChange(Math.max(min, Math.min(max, Number(event.target.value) || 0)))} />
        {suffix && <span>{suffix}</span>}
      </div>
    </Field>
  );
}

type CheckState = { kind: "idle" } | { kind: "checking" } | { kind: "latest"; version: string } | { kind: "error"; message: string };

/** Checks for a new version and shows the answer in place, with the next step. */
function UpdatePanel({ version, update, onCheck, onDownload, onInstall }: {
  version: string;
  update: { info: UpdateInfo; phase: UpdatePhase } | null;
  onCheck: () => Promise<UpdateInfo>;
  onDownload: () => void;
  onInstall: () => void;
}) {
  const [check, setCheck] = useState<CheckState>({ kind: "idle" });
  const run = async () => {
    setCheck({ kind: "checking" });
    try {
      const info = await onCheck();
      setCheck(info.available ? { kind: "idle" } : { kind: "latest", version: info.current });
    } catch (err) { setCheck({ kind: "error", message: errorText(err) }); }
  };

  let tone = "";
  let icon = null;
  let text = `Namao ${version}`;
  let action = <button onClick={run}>Check for updates</button>;
  let progress: number | null = null;
  if (check.kind === "checking") {
    icon = <LoaderCircle size={15} className="spin" />; text = "Checking for updates…"; action = <button disabled>Check for updates</button>;
  } else if (update?.phase.kind === "offer") {
    tone = "accent"; icon = <Sparkles size={15} />; text = `Namao ${update.info.version} is available. You have ${update.info.current}.`;
    action = <button className="primary" onClick={onDownload}>Update now</button>;
  } else if (update?.phase.kind === "downloading") {
    tone = "accent"; icon = <LoaderCircle size={15} className="spin" />; text = `Downloading Namao ${update.info.version}… ${Math.floor(update.phase.progress)}%`;
    action = <></>; progress = update.phase.progress;
  } else if (update?.phase.kind === "installing") {
    tone = "accent"; icon = <LoaderCircle size={15} className="spin" />; text = `Installing Namao ${update.info.version}… It reopens by itself.`;
    action = <></>;
  } else if (update?.phase.kind === "ready") {
    tone = "good"; icon = <Rocket size={15} />;
    text = `Namao ${update.info.version} is ready. ${update.info.installsItself ? "Restart to finish, or it installs when you quit Namao." : "Restart to install it."}`;
    action = <button className="primary" onClick={onInstall}>Restart now</button>;
  } else if (update?.phase.kind === "failed") {
    tone = "bad"; icon = <AlertCircle size={15} />; text = `The update didn't finish: ${update.phase.message}`;
    action = <button onClick={onDownload}>Try again</button>;
  } else if (check.kind === "latest") {
    tone = "good"; icon = <CheckCircle2 size={15} />; text = `You have the latest version (Namao ${check.version}).`;
    action = <button onClick={run}>Check again</button>;
  } else if (check.kind === "error") {
    tone = "bad"; icon = <AlertCircle size={15} />; text = `Couldn't check for updates. ${check.message}`;
    action = <button onClick={run}>Try again</button>;
  }
  return (
    <div className={`update-panel ${tone}`} aria-live="polite">
      <div className="update-panel-row">
        <span className="update-panel-text">{icon}<span>{text}</span></span>
        {action}
      </div>
      {progress !== null && <Current value={progress} state="flow" />}
    </div>
  );
}

export function SettingsDialog({ initial, initialTab, theme, onTheme, onClose, onSaved, onToast, update, onCheckUpdates, onDownloadUpdate, onInstallUpdate }: {
  initial: Settings;
  initialTab?: Tab;
  theme: Theme;
  onTheme: (theme: Theme) => void;
  onClose: () => void;
  onSaved: (settings: Settings) => void;
  onToast: (text: string, tone?: "ok" | "error") => void;
  update: { info: UpdateInfo; phase: UpdatePhase } | null;
  onCheckUpdates: () => Promise<UpdateInfo>;
  onDownloadUpdate: () => void;
  onInstallUpdate: () => void;
}) {
  const [tab, setTab] = useState<Tab>(initialTab ?? "general");
  const [draft, setDraft] = useState<Settings>(() => JSON.parse(JSON.stringify(initial)) as Settings);
  const [autostart, setAutostart] = useState<boolean | null>(null);
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [engine, setEngine] = useState("");
  const [tools, setTools] = useState<MediaTools | null>(null);
  const [updatingTools, setUpdatingTools] = useState(false);
  const [extension, setExtension] = useState<ExtensionContact | null>(null);
  const [settingUp, setSettingUp] = useState(false);
  const [newCategory, setNewCategory] = useState("");
  const [captureText, setCaptureText] = useState(() => initial.captureTypes.join(" "));
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    autostartEnabled().then(setAutostart).catch(() => setAutostart(null));
    api.appInfo().then(setInfo).catch(() => {});
    api.extensionStatus().then(setExtension).catch(() => {});
    return on<ExtensionContact>("extension-seen", setExtension);
  }, []);

  useEffect(() => { if (tab === "advanced" && !tools) api.mediaTools().then(setTools).catch(() => {}); }, [tab, tools]);

  const updateTools = async () => {
    setUpdatingTools(true);
    try {
      const version = await api.installMediaTools();
      setTools(await api.mediaTools());
      onToast(`Video tool ${version} is ready`);
    } catch (err) { onToast(errorText(err), "error"); } finally { setUpdatingTools(false); }
  };

  const set = <K extends keyof Settings>(key: K, value: Settings[K]) => setDraft((current) => ({ ...current, [key]: value }));

  const pickFolder = async (current: string, apply: (value: string) => void) => {
    const value = await open({ directory: true, defaultPath: current || draft.downloadDir });
    if (typeof value === "string") apply(value);
  };

  const toggleAutostart = async (value: boolean) => {
    try { if (value) await enableAutostart(); else await disableAutostart(); setAutostart(await autostartEnabled()); }
    catch (err) { onToast(errorText(err), "error"); }
  };

  const save = async () => {
    setBusy(true); setError("");
    try {
      const cleaned: Settings = {
        ...draft,
        captureExcludeHosts: draft.captureExcludeHosts.map((host) => host.trim()).filter(Boolean),
        siteLogins: draft.siteLogins.filter((login) => login.host.trim()),
        captureTypes: [...new Set(captureText.toLowerCase().split(/[\s,;]+/).map((type) => type.replace(/^\./, "")).filter(Boolean))],
      };
      await api.saveSettings(cleaned);
      onSaved(await api.getSettings());
      onToast("Settings saved");
      onClose();
    } catch (err) { setError(errorText(err)); } finally { setBusy(false); }
  };

  // Firefox keeps the version it was given; Chrome and others read the renewed folder.
  const outdated = extension?.browser === "firefox" && Boolean(info && extension.version && extension.version !== info.version);
  const categories = Object.keys(draft.categoryExtensions);

  return (<>
    <Modal title="Settings" onClose={onClose} width={760} className="settings tall" footer={<>
      {error && <p className="form-error inline">{error}</p>}
      <span className="spacer" />
      <button onClick={onClose}>Cancel</button>
      <button className="primary" onClick={save} disabled={busy}>Save settings</button>
    </>}>
      <div className="settings-layout">
        <div className="settings-tabs" role="tablist" aria-orientation="vertical">
          {TABS.map((item) => (
            <button key={item.value} role="tab" aria-selected={tab === item.value} className={tab === item.value ? "on" : ""} onClick={() => setTab(item.value)}>{item.label}</button>
          ))}
        </div>
        <div className="settings-pane" role="tabpanel">
          {tab === "general" && (
            <div className="stack">
              <Field label="Download folder" hint={draft.organizeByCategory ? "Files go into a subfolder for their category, like Videos or Documents." : undefined}>
                <div className="input-with-button">
                  <input value={draft.downloadDir} onChange={(event) => set("downloadDir", event.target.value)} spellCheck={false} />
                  <button type="button" onClick={() => pickFolder(draft.downloadDir, (value) => set("downloadDir", value))}><FolderOpen size={15} />Browse</button>
                </div>
              </Field>
              <Field label="Temporary folder" hint={draft.tempDir
                ? "Downloads stay here until they finish, then move to the download folder. Leftovers are deleted automatically."
                : "Unfinished downloads are kept in the download folder. If drive C is filling up, choose a folder on another drive, and move the download folder there too."}>
                <div className="input-with-button">
                  <input value={draft.tempDir} onChange={(event) => set("tempDir", event.target.value)} placeholder="Same as the download folder" spellCheck={false} />
                  {draft.tempDir && <button type="button" onClick={() => set("tempDir", "")}>Clear</button>}
                  <button type="button" onClick={() => pickFolder(draft.tempDir, (value) => set("tempDir", value))}><FolderOpen size={15} />Browse</button>
                </div>
              </Field>
              <Toggle checked={draft.confirmBrowserDownloads} onChange={(value) => set("confirmBrowserDownloads", value)}
                label="Always ask before downloading"
                hint={draft.confirmBrowserDownloads
                  ? "Downloads from the browser and links you copy show a small window on top first, so you can rename the file or choose a folder."
                  : "Downloads from the browser and links to files you copy start right away in your download folder, with no window. Videos download in the best quality."} />
              <Field label="Appearance">
                <Segmented label="Theme" value={theme} onChange={onTheme} options={[
                  { value: "system", label: "Match system" }, { value: "light", label: "Light" }, { value: "dark", label: "Dark" },
                ]} />
              </Field>
              <Toggle checked={autostart ?? false} disabled={autostart === null} onChange={toggleAutostart}
                label="Open Namao when you sign in" hint="Starts quietly in the menu bar or system tray." />
              <Toggle checked={draft.closeToTray} onChange={(value) => set("closeToTray", value)}
                label="Keep running when the window is closed" hint="Downloads continue in the background. Quit from the tray icon." />
              <Toggle checked={draft.clipboardMonitor} onChange={(value) => set("clipboardMonitor", value)}
                label="Watch for copied links" hint="Copy a link to a file and Namao gets it ready to download." />
              <Toggle checked={draft.notifications} onChange={(value) => set("notifications", value)} label="Show a notification when a download finishes or fails" />
              <Toggle checked={draft.completionSound} onChange={(value) => set("completionSound", value)} label="Play a sound when a download finishes" />
              <Toggle checked={draft.showCompleteWindow} onChange={(value) => set("showCompleteWindow", value)}
                label="Show a card when a download finishes" hint="With buttons to open the file or its folder." />
              <Toggle checked={draft.dropTarget} onChange={(value) => set("dropTarget", value)}
                label="Show the drop box" hint="A small floating window that stays on top. Drag links onto it to download them." />
              <Field label="Updates">
                <UpdatePanel version={info?.version ?? "…"} update={update}
                  onCheck={onCheckUpdates} onDownload={onDownloadUpdate} onInstall={onInstallUpdate} />
              </Field>
              <Toggle checked={draft.checkUpdates} onChange={(value) => set("checkUpdates", value)}
                label="Check for new versions" hint="Namao looks for a new release on GitHub when it opens, and twice a day after that." />
              <Toggle checked={draft.autoUpdate} onChange={(value) => set("autoUpdate", value)} disabled={!draft.checkUpdates}
                label="Update automatically" hint="New versions download and get ready in the background. Namao then offers to restart. When this is off, Namao asks first." />
              <Field label="If a file with the same name exists" hint="The download window lets you choose each time. This is what it suggests, and what downloads that start without a window do.">
                <select value={draft.duplicateAction} onChange={(event) => set("duplicateAction", event.target.value as Settings["duplicateAction"])}>
                  <option value="rename">Keep both and number the new one</option>
                  <option value="overwrite">Replace the existing file</option>
                </select>
              </Field>
            </div>
          )}

          {tab === "connection" && (
            <div className="stack">
              <div className="grid-2">
                <NumberField label="Connections per download" value={draft.connections} min={1} max={32} onChange={(value) => set("connections", value)}
                  hint="Namao splits each file into parts and downloads them in parallel. Up to 16 per server." />
                <NumberField label="Smallest part size" value={draft.minSplitSizeMib} min={1} max={64} suffix="MB" onChange={(value) => set("minSplitSizeMib", value)} />
                <NumberField label="Downloads at the same time" value={draft.concurrent} min={1} max={20} onChange={(value) => set("concurrent", value)}
                  hint="Others wait in the queue." />
                <NumberField label="Speed limit when turned on" value={draft.speedLimitKib} min={1} max={10485760} suffix="KB/s" onChange={(value) => set("speedLimitKib", value)} />
                <NumberField label="Retry a failed connection" value={draft.maxTries} min={0} max={100} suffix="times" onChange={(value) => set("maxTries", value)} />
                <NumberField label="Wait between retries" value={draft.retryWaitSecs} min={0} max={600} suffix="sec" onChange={(value) => set("retryWaitSecs", value)} />
                <NumberField label="Give up on a silent server after" value={draft.timeoutSecs} min={5} max={600} suffix="sec" onChange={(value) => set("timeoutSecs", value)} />
              </div>
              <Field label="Browser identity (user agent)" hint="Some sites only serve files to browsers. Leave empty to look like Chrome.">
                <input value={draft.userAgent} onChange={(event) => set("userAgent", event.target.value)} spellCheck={false} placeholder="Chrome on Windows" />
              </Field>
              <Toggle checked={draft.proxy.mode === "manual"} onChange={(value) => set("proxy", { ...draft.proxy, mode: value ? "manual" : "none" })}
                label="Use a proxy server" hint="HTTP, HTTPS and SOCKS5 proxies are supported." />
              {draft.proxy.mode === "manual" && (
                <div className="grid-2">
                  <Field label="Proxy address" wide><input value={draft.proxy.url} onChange={(event) => set("proxy", { ...draft.proxy, url: event.target.value })} placeholder="http://127.0.0.1:8080 or socks5://host:1080" spellCheck={false} /></Field>
                  <Field label="Username"><input value={draft.proxy.username} onChange={(event) => set("proxy", { ...draft.proxy, username: event.target.value })} autoComplete="off" /></Field>
                  <Field label="Password"><input type="password" value={draft.proxy.password} onChange={(event) => set("proxy", { ...draft.proxy, password: event.target.value })} autoComplete="off" /></Field>
                  <Field label="Don't use the proxy for" wide hint="Comma separated, like localhost, 192.168.0.0/16, intranet.example.com">
                    <input value={draft.proxy.bypass} onChange={(event) => set("proxy", { ...draft.proxy, bypass: event.target.value })} spellCheck={false} />
                  </Field>
                </div>
              )}
              <div className="grid-2">
                <NumberField label="Keep sharing torrents for" value={draft.seedMinutes} min={0} max={10080} suffix="min" onChange={(value) => set("seedMinutes", value)}
                  hint="0 stops sharing as soon as the download finishes." />
                <Field label="Or until the share ratio reaches" hint="0 means no ratio limit.">
                  <input type="number" min={0} max={100} step={0.1} value={draft.seedRatio} onChange={(event) => set("seedRatio", Math.max(0, Math.min(100, Number(event.target.value) || 0)))} />
                </Field>
              </div>
            </div>
          )}

          {tab === "categories" && (
            <div className="stack">
              <Toggle checked={draft.organizeByCategory} onChange={(value) => set("organizeByCategory", value)}
                label="Sort downloads into folders by category" hint="Each category can use its own folder." />
              <div className="category-table">
                {categories.map((name) => (
                  <div key={name} className="category-row">
                    <strong>{name}</strong>
                    <input aria-label={`${name} file types`} defaultValue={draft.categoryExtensions[name].join(" ")} spellCheck={false}
                      onChange={(event) => set("categoryExtensions", { ...draft.categoryExtensions, [name]: event.target.value.toLowerCase().split(/[\s,;.]+/).filter(Boolean) })} />
                    <div className="input-with-button">
                      <input aria-label={`${name} folder`} value={draft.categoryDirectories[name] ?? ""} placeholder={`${draft.downloadDir}/${name}`} spellCheck={false}
                        onChange={(event) => {
                          const next = { ...draft.categoryDirectories };
                          if (event.target.value) next[name] = event.target.value; else delete next[name];
                          set("categoryDirectories", next);
                        }} />
                      <button type="button" aria-label="Choose folder" onClick={() => pickFolder(draft.categoryDirectories[name] ?? "", (value) => set("categoryDirectories", { ...draft.categoryDirectories, [name]: value }))}><FolderOpen size={14} /></button>
                    </div>
                    <button className="icon-button" aria-label={`Remove ${name}`} onClick={() => {
                      const extensions = { ...draft.categoryExtensions }; delete extensions[name];
                      const directories = { ...draft.categoryDirectories }; delete directories[name];
                      setDraft({ ...draft, categoryExtensions: extensions, categoryDirectories: directories });
                    }}><Trash2 size={14} /></button>
                  </div>
                ))}
              </div>
              <form className="input-with-button" onSubmit={(event) => {
                event.preventDefault();
                const name = newCategory.trim();
                if (!name || draft.categoryExtensions[name]) return;
                set("categoryExtensions", { ...draft.categoryExtensions, [name]: [] });
                setNewCategory("");
              }}>
                <input value={newCategory} onChange={(event) => setNewCategory(event.target.value)} placeholder="New category name" maxLength={40} />
                <button type="submit"><Plus size={14} />Add category</button>
              </form>
              <p className="muted small">File types are separated by spaces, like: zip rar 7z</p>
            </div>
          )}

          {tab === "browser" && (
            <div className="stack">
              <div className="setup-card">
                <div>
                  <strong>Browser extension</strong>
                  <p>{outdated ? `Firefox has version ${extension?.version}. Add it again to get ${info?.version}.` : extension?.lastSeen ? `Connected. Last used ${shortDate(extension.lastSeen)}.` : "Not connected yet. It comes with Namao and takes a minute to add."}</p>
                </div>
                <button className={extension?.lastSeen && !outdated ? "" : "primary"} onClick={() => setSettingUp(true)}>{outdated ? "Update in Firefox" : extension?.lastSeen ? "Add to another browser" : "Add to your browser"}</button>
              </div>
              <Toggle checked={draft.browserIntegration} onChange={(value) => set("browserIntegration", value)}
                label="Take over downloads from the browser" hint="With the Namao extension installed, files you download in the browser come to Namao instead." />
              <Toggle checked={draft.captureAll} onChange={(value) => set("captureAll", value)} disabled={!draft.browserIntegration}
                label="Take over every download" hint="Any file the browser starts to download goes to Namao. Turn this off to take only the file types below." />
              <Field label="File types to take over" hint="Separated by spaces. Leave empty to take every known type except images.">
                <textarea rows={3} value={captureText} spellCheck={false} disabled={!draft.browserIntegration || draft.captureAll}
                  placeholder="zip rar 7z exe msi dmg iso mp4 mkv mp3 pdf torrent …"
                  onChange={(event) => setCaptureText(event.target.value)} />
              </Field>
              <Field label="Never take downloads from these sites" hint="One per line, like mail.google.com">
                <textarea rows={3} value={draft.captureExcludeHosts.join("\n")} spellCheck={false}
                  onChange={(event) => set("captureExcludeHosts", event.target.value.split("\n"))} />
              </Field>
            </div>
          )}

          {tab === "sites" && (
            <div className="stack">
              <p className="muted">Namao signs in automatically when it downloads from these sites. Passwords are stored only on this computer.</p>
              <div className="login-table">
                {draft.siteLogins.map((login, index) => (
                  <div key={index} className="login-row">
                    <input placeholder="files.example.com" value={login.host} aria-label="Site" spellCheck={false}
                      onChange={(event) => set("siteLogins", draft.siteLogins.map((item, i) => i === index ? { ...item, host: event.target.value } : item))} />
                    <input placeholder="Username" value={login.username} aria-label="Username" autoComplete="off"
                      onChange={(event) => set("siteLogins", draft.siteLogins.map((item, i) => i === index ? { ...item, username: event.target.value } : item))} />
                    <input placeholder="Password" type="password" value={login.password} aria-label="Password" autoComplete="off"
                      onChange={(event) => set("siteLogins", draft.siteLogins.map((item, i) => i === index ? { ...item, password: event.target.value } : item))} />
                    <button className="icon-button" aria-label="Remove login" onClick={() => set("siteLogins", draft.siteLogins.filter((_, i) => i !== index))}><Trash2 size={14} /></button>
                  </div>
                ))}
              </div>
              <button className="align-start" onClick={() => set("siteLogins", [...draft.siteLogins, { host: "", username: "", password: "" }])}><Plus size={14} />Add a site</button>
            </div>
          )}

          {tab === "advanced" && (
            <div className="stack">
              <Field label="Scan finished files with" hint="An antivirus program to run on each finished download. [FILE] is replaced by the file's path.">
                <div className="input-with-button">
                  <input value={draft.scanProgram} onChange={(event) => set("scanProgram", event.target.value)} placeholder="No scanner" spellCheck={false} />
                  <button type="button" onClick={async () => { const value = await open({ multiple: false }); if (typeof value === "string") set("scanProgram", value); }}>Choose…</button>
                </div>
              </Field>
              <Field label="Scanner arguments"><input value={draft.scanArgs} onChange={(event) => set("scanArgs", event.target.value)} spellCheck={false} /></Field>
              <div className="about-card">
                <div><span className="muted">Version</span><strong>{info?.version ?? "…"}</strong></div>
                <div><span className="muted">Download engine</span><strong>{engine || "Not checked"}</strong>
                  <button className="mini-text" onClick={() => api.checkEngine().then(setEngine).catch((err) => setEngine(errorText(err)))}>Check</button></div>
                <div><span className="muted">Video tool (yt-dlp)</span><strong>{!tools ? "…" : tools.ytDlp ?? "Not installed"}</strong>
                  <button className="mini-text" disabled={updatingTools || !tools} onClick={updateTools}>{updatingTools ? "Working…" : tools?.ytDlp ? "Update" : "Install"}</button></div>
                <div><span className="muted">Data folder</span><strong className="truncate" title={info?.dataDir}>{info?.dataDir}</strong>
                  {info && <button className="mini-text" onClick={() => api.revealPath(info.dataDir)}>Show</button>}</div>
                <div><span className="muted">Browser connection port</span><strong>{info?.integrationPort}</strong></div>
              </div>
              <UpdatePanel version={info?.version ?? "…"} update={update}
                onCheck={onCheckUpdates} onDownload={onDownloadUpdate} onInstall={onInstallUpdate} />
            </div>
          )}
        </div>
      </div>
    </Modal>
    {settingUp && <ExtensionDialog onClose={() => setSettingUp(false)} onToast={onToast} />}
  </>);
}
