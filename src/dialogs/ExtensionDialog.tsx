import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { CheckCircle2, Copy, FolderOpen, Loader2 } from "lucide-react";
import { useEffect, useState } from "react";
import { api, errorText, on, type Browser, type ExtensionContact } from "../api";
import { SETUP_BROWSER } from "../ExtensionSetup";
import { Modal, Segmented } from "../ui";

const PAGES = { chromium: "chrome://extensions", firefox: "about:debugging#/runtime/this-firefox" };
const FALLBACK: Browser[] = [{ id: "chrome", name: "Chrome, Edge or Brave", kind: "chromium" }, { id: "firefox", name: "Firefox", kind: "firefox" }];

/** Adds the bundled extension to a browser and shows when it connects. */
export function ExtensionDialog({ onClose, onToast }: { onClose: () => void; onToast: (text: string, tone?: "ok" | "error") => void }) {
  const [browsers, setBrowsers] = useState<Browser[]>([]);
  const [id, setId] = useState("");
  const [folder, setFolder] = useState("");
  const [addon, setAddon] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [seen, setSeen] = useState<string | null>(null);
  // Firefox takes the add-on from a file, so it works even when Namao can't find Firefox.
  const firefoxFound = browsers.some((item) => item.kind === "firefox");
  const list = !browsers.length ? FALLBACK : firefoxFound || !addon ? browsers : [...browsers, FALLBACK[1]];
  const browser = list.find((item) => item.id === id) ?? list[0];
  const firefox = browser.kind === "firefox";
  // Another browser that already has the extension doesn't count.
  const connected = seen !== null && (seen === "firefox") === firefox;

  useEffect(() => {
    api.installedBrowsers().then(setBrowsers).catch(() => {});
    api.prepareFirefoxAddon().then(setAddon).catch(() => {});
    return on<ExtensionContact>("extension-seen", (contact) => setSeen(contact.browser));
  }, []);

  useEffect(() => {
    setError("");
    api.prepareExtension(browser.kind).then(setFolder).catch((err) => setError(errorText(err)));
  }, [browser.kind]);

  const copy = async (text: string) => { await writeText(text); onToast("Copied"); };
  const startSetup = () => {
    localStorage.setItem(SETUP_BROWSER, browser.name);
    api.startExtensionSetup(browser.id).catch((err) => onToast(errorText(err), "error"));
  };
  const openPage = () => api.openExtensionsPage(browser.id).catch((err) => onToast(errorText(err), "error"));

  return (
    <Modal title="Add Namao to your browser" onClose={onClose} width={560} className="extension" footer={<>
      <span className={`connection${connected ? " on" : ""}`} role="status">
        {connected ? <><CheckCircle2 size={15} />Connected. You're all set.</> : <><Loader2 size={14} className="spin" />Waiting for the extension…</>}
      </span>
      <span className="spacer" />
      <button className={connected ? "primary" : ""} onClick={onClose}>{connected ? "Done" : "Later"}</button>
    </>}>
      <div className="stack">
        <p className="muted">Puts a download button on videos and sends the browser's downloads to Namao. The extension is already on this computer, so there is nothing to download.</p>
        {list.length > 1 && <Segmented label="Browser" value={browser.id} onChange={setId} options={list.map((item) => ({ value: item.id, label: item.name }))} />}
        {firefox && addon ? <ol className="steps">
          {firefoxFound && <li>
            <div><strong>Open it in Firefox</strong><span>Firefox asks whether to add Namao. Allow it, then choose Add.</span></div>
            <div className="step-actions">
              <button className="primary" onClick={() => api.openFirefoxAddon().catch((err) => onToast(errorText(err), "error"))}>Add to Firefox</button>
            </div>
          </li>}
          <li>
            <div><strong>{firefoxFound ? "Or install it from the file" : "Install it from the file"}</strong>
              <span>In Firefox, open the <code>about:addons</code> page, click the gear, then “Install Add-on From File…” and choose this file:</span>
              <code className="truncate" title={addon}>{addon}</code></div>
            <div className="step-actions">
              <button className="icon-button" aria-label="Copy the file path" title="Copy the file path" onClick={() => copy(addon)}><Copy size={14} /></button>
              <button onClick={() => api.revealPath(addon).catch((err) => onToast(errorText(err), "error"))}><FolderOpen size={14} />Show</button>
            </div>
          </li>
        </ol> : <>
        {!firefox && browsers.length > 0 && <div className="setup-card">
          <div>
            <strong>Add it with one drag</strong>
            <p>{browser.name} opens with a small Namao window on top that shows what to do: turn on Developer mode, then drag the extension onto the page.</p>
          </div>
          <button className="primary" onClick={startSetup}>Add to {browser.name}</button>
        </div>}
        <details className="by-hand" open={firefox || !browsers.length}><summary>{firefox ? "Steps" : "Or do it by hand"}</summary><ol className="steps">
          <li>
            <div><strong>Open the extensions page</strong><span>If the browser opens somewhere else, paste this address: <code>{PAGES[browser.kind]}</code></span></div>
            <div className="step-actions">
              <button className="icon-button" aria-label="Copy the address" title="Copy the address" onClick={() => copy(PAGES[browser.kind])}><Copy size={14} /></button>
              {browsers.length > 0 && <button onClick={openPage}>Open {browser.name}</button>}
            </div>
          </li>
          <li>
            {firefox
              ? <div><strong>Click “Load Temporary Add-on…”</strong></div>
              : <div><strong>Turn on Developer mode, then click “Load unpacked”</strong><span>The switch is at the top right of the page.</span></div>}
          </li>
          <li>
            <div><strong>Choose {firefox ? "manifest.json in this folder" : "this folder"}</strong>
              {error ? <span className="error-text">{error}</span> : <code className="truncate" title={folder}>{folder || "Preparing…"}</code>}</div>
            <div className="step-actions">
              <button className="icon-button" aria-label="Copy the folder path" title="Copy the folder path" disabled={!folder} onClick={() => copy(folder)}><Copy size={14} /></button>
              <button disabled={!folder} onClick={() => api.revealPath(folder).catch((err) => onToast(errorText(err), "error"))}><FolderOpen size={14} />Show</button>
            </div>
          </li>
        </ol></details></>}
        {firefox && !addon && <p className="form-note">Firefox removes add-ons loaded this way when it closes, so repeat steps 2 and 3 after restarting it. Chrome, Edge and Brave keep the extension.</p>}
      </div>
    </Modal>
  );
}
