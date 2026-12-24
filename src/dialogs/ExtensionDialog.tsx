import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { CheckCircle2, Copy, FolderOpen, Loader2 } from "lucide-react";
import { useEffect, useState } from "react";
import { api, errorText, on, type Browser, type ExtensionContact } from "../api";
import { Modal, Segmented } from "../ui";

const PAGES = { chromium: "chrome://extensions", firefox: "about:debugging#/runtime/this-firefox" };
const FALLBACK: Browser[] = [{ id: "chrome", name: "Chrome, Edge or Brave", kind: "chromium" }, { id: "firefox", name: "Firefox", kind: "firefox" }];

/** Adds the bundled extension to a browser and shows when it connects. */
export function ExtensionDialog({ onClose, onToast }: { onClose: () => void; onToast: (text: string, tone?: "ok" | "error") => void }) {
  const [browsers, setBrowsers] = useState<Browser[]>([]);
  const [id, setId] = useState("");
  const [folder, setFolder] = useState("");
  const [error, setError] = useState("");
  const [connected, setConnected] = useState(false);
  const list = browsers.length ? browsers : FALLBACK;
  const browser = list.find((item) => item.id === id) ?? list[0];
  const firefox = browser.kind === "firefox";

  useEffect(() => {
    api.installedBrowsers().then(setBrowsers).catch(() => {});
    return on<ExtensionContact>("extension-seen", () => setConnected(true));
  }, []);

  useEffect(() => {
    setError("");
    api.prepareExtension(browser.kind).then(setFolder).catch((err) => setError(errorText(err)));
  }, [browser.kind]);

  const copy = async (text: string) => { await writeText(text); onToast("Copied"); };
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
        <ol className="steps">
          <li>
            <div><strong>Open the extensions page</strong><span>If the browser opens somewhere else, paste this address: <code>{PAGES[browser.kind]}</code></span></div>
            <div className="step-actions">
              <button className="icon-button" aria-label="Copy the address" title="Copy the address" onClick={() => copy(PAGES[browser.kind])}><Copy size={14} /></button>
              {browsers.length > 0 && <button className="primary" onClick={openPage}>Open {browser.name}</button>}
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
        </ol>
        {firefox && <p className="form-note">Firefox removes add-ons loaded this way when it closes, so repeat steps 2 and 3 after restarting it. Chrome, Edge and Brave keep the extension.</p>}
      </div>
    </Modal>
  );
}
