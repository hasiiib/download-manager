import { emitTo } from "@tauri-apps/api/event";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, on, type ExternalRequest, type Queue, type Settings } from "./api";
import { applyTheme, rememberOpenWhenDone } from "./App";
import { AddDialog, type AddInitial } from "./dialogs/AddDialog";

const WIDTH = 440;
const MAX_HEIGHT = 540;

function initialFor(request: ExternalRequest): AddInitial {
  if (request.kind === "media") return { url: request.url, video: true, fromBrowser: true };
  return {
    url: request.url, referrer: request.referrer, cookies: request.cookies, userAgent: request.userAgent,
    fileName: request.fileName, fileSize: request.fileSize, fromBrowser: true,
  };
}

/**
 * The small "new download" window. Downloads caught from the browser are asked
 * about here, in front of the browser, one at a time, without opening the main window.
 */
export function PromptWindow() {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [queues, setQueues] = useState<Queue[]>([]);
  const [requests, setRequests] = useState<ExternalRequest[]>([]);
  const [loaded, setLoaded] = useState(false);
  const shell = useRef<HTMLDivElement>(null);
  const current = requests[0];
  // A new key per request starts the download box fresh.
  const key = useMemo(() => (current ? `${Date.now()}-${current.url}` : ""), [current]);

  useEffect(() => {
    document.documentElement.classList.add("prompt-root");
    const onStorage = (event: StorageEvent) => {
      if (event.key === "namao-theme") applyTheme(event.newValue === "light" || event.newValue === "dark" ? event.newValue : "system");
    };
    window.addEventListener("storage", onStorage);
    api.getSettings().then(setSettings).catch(() => {});
    api.listQueues().then(setQueues).catch(() => {});
    const pull = () => {
      api.takePrompts().then((list) => { if (list.length) setRequests((queue) => [...queue, ...list]); })
        .catch(() => {}).finally(() => setLoaded(true));
    };
    pull();
    const offs = [
      on<null>("prompt-request", pull),
      on<Settings>("settings-changed", setSettings),
      // The window's own close button: drop this download, keep any others.
      on<null>("prompt-dismiss", () => setRequests((queue) => queue.slice(1))),
    ];
    return () => { window.removeEventListener("storage", onStorage); offs.forEach((off) => off()); };
  }, []);

  // Hide when nothing is left to ask; come back for the next one.
  useEffect(() => {
    if (!loaded) return;
    const window = getCurrentWindow();
    if (requests.length) void window.show().then(() => window.setFocus()).catch(() => {});
    else void window.hide().catch(() => {});
  }, [loaded, requests.length]);

  // Fit the window to the download box as it grows and shrinks.
  useEffect(() => {
    const modal = shell.current?.querySelector<HTMLElement>(".modal");
    if (!modal) return;
    let last = 0;
    const fit = () => {
      const body = modal.querySelector<HTMLElement>(".modal-body");
      const natural = modal.offsetHeight - (body?.clientHeight ?? 0) + (body?.scrollHeight ?? 0);
      const height = Math.min(MAX_HEIGHT, Math.ceil(natural));
      if (height === last) return;
      // More options makes it much taller, so keep all of it on the screen.
      const recenter = last > 0 && height - last > 150;
      last = height;
      const window = getCurrentWindow();
      void window.setSize(new LogicalSize(WIDTH, height))
        .then(() => { if (recenter) globalThis.setTimeout(() => { window.center().catch(() => {}); }, 80); }).catch(() => {});
    };
    const observer = new ResizeObserver(fit);
    observer.observe(modal);
    const body = modal.querySelector(".modal-body");
    if (body) for (const child of body.children) observer.observe(child);
    const mutations = new MutationObserver(() => {
      fit();
      if (body) for (const child of body.children) observer.observe(child);
    });
    if (body) mutations.observe(body, { childList: true, subtree: true });
    fit();
    return () => { observer.disconnect(); mutations.disconnect(); };
  }, [key, settings]);

  const next = () => setRequests((queue) => queue.slice(1));
  const toMain = (event: string, payload: unknown) => {
    void api.showMain().catch(() => {});
    void emitTo("main", event, payload).catch(() => {});
    next();
  };

  if (!current || !settings) return <div ref={shell} className="prompt-shell" />;
  return (
    <div ref={shell} className="prompt-shell">
      <AddDialog key={key} initial={initialFor(current)} settings={settings} queues={queues}
        categories={Object.keys(settings.categoryExtensions)}
        onClose={next}
        onAdded={(item, openWhenDone) => { if (openWhenDone) rememberOpenWhenDone(item.gid); }}
        onVideo={() => {}}
        onGrab={(url) => toMain("open-grabber", url)}
        onBatch={(links) => toMain("open-batch", links)}
        onSettings={setSettings}
        onToast={() => {}} />
    </div>
  );
}
