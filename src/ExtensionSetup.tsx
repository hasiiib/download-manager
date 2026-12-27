import { getCurrentWindow } from "@tauri-apps/api/window";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { CheckCircle2, Copy, GripVertical } from "lucide-react";
import { useEffect, useState } from "react";
import { api, errorText, on, type ExtensionContact } from "./api";
import icon from "../browser-extension/src/icons/icon-48.png?inline";

export const SETUP_BROWSER = "namao-setup-browser";
const PAGE = "chrome://extensions";
const PASTE = navigator.userAgent.includes("Mac") ? "⌘V" : "Ctrl+V";

/** The small window that floats over the browser: drag the extension from here onto its page. */
export function ExtensionSetup() {
  const browser = localStorage.getItem(SETUP_BROWSER) || "your browser";
  const [folder, setFolder] = useState("");
  const [connected, setConnected] = useState(false);
  const [note, setNote] = useState("");

  useEffect(() => {
    api.prepareExtension("chromium").then(setFolder).catch((error) => setNote(errorText(error)));
    return on<ExtensionContact>("extension-seen", (contact) => { if (contact.browser !== "firefox") setConnected(true); });
  }, []);

  useEffect(() => {
    if (!connected) return;
    const timer = window.setTimeout(() => { getCurrentWindow().close().catch(() => {}); }, 4000);
    return () => window.clearTimeout(timer);
  }, [connected]);

  if (connected) {
    return (
      <div className="setup-window done" role="status">
        <CheckCircle2 size={40} />
        <strong>Namao is connected</strong>
        <p>Downloads and videos in {browser} now go to Namao.</p>
      </div>
    );
  }
  return (
    <div className="setup-window">
      <ol className="steps">
        <li><div><strong>Open the extensions page</strong><span>Its address is already copied. In the new tab press <kbd>{PASTE}</kbd>, then <kbd>Enter</kbd>.</span></div></li>
        <li><div><strong>Turn on Developer mode</strong><span>The switch is on that page.</span></div></li>
        <li><div><strong>Drag this onto the page</strong><span>Let go when the page says “Drop to install”.</span></div></li>
      </ol>
      <div className="drag-card" draggable={Boolean(folder)} onDragStart={(event) => {
        event.preventDefault();
        api.dragOut(folder, icon).catch((error) => setNote(errorText(error)));
      }}>
        <img src={icon} alt="" width={40} height={40} draggable={false} />
        <span><strong>Namao extension</strong><small>Drag me to {browser}</small></span>
        <GripVertical size={18} />
      </div>
      <p className="setup-note">{note || <span>The address: <code>{PAGE}</code></span>}
        <button className="icon-button" aria-label="Copy the address" title="Copy the address"
          onClick={() => writeText(PAGE).then(() => setNote("Copied. Paste it in the address bar.")).catch((error) => setNote(errorText(error)))}><Copy size={13} /></button>
      </p>
    </div>
  );
}
