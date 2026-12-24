// Namao browser integration: hands downloads, links and videos to the Namao app.
const api = globalThis.browser ?? globalThis.chrome;
const ENDPOINT = "http://127.0.0.1:51760";
const KIND = api.runtime.getURL("").startsWith("moz-extension:") ? "firefox" : "chromium";
const HEADERS = { "Content-Type": "application/json", "X-Namao-Client": `extension/${api.runtime.getManifest().version} ${KIND}` };
const DEFAULTS = { capture: true, videoButton: true, quality: "ask", hiddenSites: [] };
const NOT_RUNNING = "Namao isn't running. Open it and try again.";

const prefs = () => api.storage.local.get(DEFAULTS);

// --- Talking to the app ---------------------------------------------------
let statusCache = { until: 0, value: null };

async function appStatus(force = false) {
  if (!force && Date.now() < statusCache.until) return statusCache.value;
  let value = null;
  try {
    const response = await fetch(ENDPOINT + "/status", { headers: HEADERS, cache: "no-store" });
    if (response.ok) value = await response.json();
  } catch { /* not running */ }
  // Ask again soon while Namao is closed, so opening it takes effect right away.
  statusCache = { until: Date.now() + (value ? 15000 : 2000), value };
  return value;
}

async function cookieHeader(url) {
  try {
    const cookies = await api.cookies.getAll({ url });
    return cookies.map(cookie => `${cookie.name}=${cookie.value}`).join("; ");
  } catch { return ""; }
}

async function send(payload) {
  const body = { userAgent: navigator.userAgent, ...payload };
  if (body.url && /^https?:/i.test(body.url)) body.cookies = await cookieHeader(body.url);
  let response;
  try {
    response = await fetch(ENDPOINT + "/add", { method: "POST", headers: HEADERS, body: JSON.stringify(body) });
  } catch { throw new Error(NOT_RUNNING); }
  if (!response.ok) throw new Error(`Namao refused the request (${response.status})`);
}

// --- Taking over browser downloads ----------------------------------------
const MIME_TYPES = {
  "application/zip": "zip", "application/x-zip-compressed": "zip", "application/x-rar-compressed": "rar", "application/vnd.rar": "rar",
  "application/x-7z-compressed": "7z", "application/gzip": "gz", "application/x-gzip": "gz", "application/x-tar": "tar",
  "application/pdf": "pdf", "application/x-msdownload": "exe", "application/x-msi": "msi", "application/x-apple-diskimage": "dmg",
  "application/vnd.debian.binary-package": "deb", "application/x-iso9660-image": "iso", "application/vnd.android.package-archive": "apk",
  "application/x-bittorrent": "torrent", "video/mp4": "mp4", "video/webm": "webm", "video/x-matroska": "mkv", "video/quicktime": "mov",
  "audio/mpeg": "mp3", "audio/mp4": "m4a", "audio/flac": "flac", "audio/ogg": "ogg", "audio/wav": "wav",
};

const baseName = path => (path || "").split(/[\\/]/).pop() || "";

function extensionOf(address) {
  const name = baseName((address || "").split(/[?#]/)[0]);
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
}

function hostOf(url) {
  try { return new URL(url).hostname.toLowerCase(); } catch { return ""; }
}

function excluded(host, list) {
  return (list || []).some(entry => {
    const wanted = String(entry).trim().toLowerCase().replace(/^\*\./, "");
    return wanted && (host === wanted || host.endsWith("." + wanted));
  });
}

/** Chrome only knows the file's name a moment after the download starts. */
async function withFileName(item) {
  for (let attempt = 0; attempt < 8 && !item.filename; attempt += 1) {
    await new Promise(resolve => setTimeout(resolve, 150));
    const [fresh] = await api.downloads.search({ id: item.id });
    if (!fresh) break;
    item = fresh;
  }
  return item;
}

api.downloads.onCreated.addListener(async created => {
  try {
    const url = created.finalUrl || created.url || "";
    if (!/^(https?|ftp):/i.test(url)) return; // blob: and data: only exist inside the browser
    if (created.state && created.state !== "in_progress") return;
    if (!(await prefs()).capture) return;
    const status = await appStatus();
    if (!status?.enabled) return;
    if (excluded(hostOf(url), status.excludeHosts) || excluded(hostOf(created.referrer || ""), status.excludeHosts)) return;
    const item = await withFileName(created);
    const extension = extensionOf(item.filename) || extensionOf(url) || MIME_TYPES[(item.mime || "").split(";")[0]] || "";
    if (!status.captureAll) {
      const wanted = new Set([...(status.captureExtensions || []).map(value => String(value).toLowerCase()), "torrent", "metalink", "meta4"]);
      if (!wanted.has(extension)) return;
    }
    await send({
      kind: "download", url, referrer: item.referrer || "",
      // Without an extension it is only a temporary name; Namao finds the real one.
      fileName: extensionOf(item.filename) ? baseName(item.filename) : "",
      fileSize: Math.max(0, item.totalBytes || 0, item.fileSize || 0), mime: item.mime || "",
    });
    // Namao has it, so the browser's own copy can go.
    await api.downloads.cancel(item.id).catch(() => {});
    await api.downloads.removeFile?.(item.id).catch(() => {});
    await api.downloads.erase({ id: item.id }).catch(() => {});
  } catch { /* Namao is closed or refused: the browser keeps the download */ }
});

// --- Right-click menus ----------------------------------------------------
function setUp() {
  api.contextMenus.removeAll(() => {
    api.contextMenus.create({ id: "namao-link", title: "Download with Namao", contexts: ["link"] });
    api.contextMenus.create({ id: "namao-media", title: "Download with Namao", contexts: ["image", "video", "audio"] });
    api.contextMenus.create({ id: "namao-video", title: "Download the video on this page", contexts: ["page", "video"] });
    api.contextMenus.create({ id: "namao-all", title: "Choose from all links…", contexts: ["page", "selection"] });
  });
  void appStatus(true); // Lets the app show that the extension is connected.
}
api.runtime.onInstalled.addListener(setUp);
api.runtime.onStartup.addListener(setUp);

async function sendLinks(tab, pageUrl, selectionOnly) {
  const response = await api.tabs.sendMessage(tab.id, { type: "namao-collect-links", selectionOnly }, { frameId: 0 }).catch(() => null);
  const links = response?.links ?? [];
  if (!links.length) throw new Error("No links found on this page");
  await send({ kind: "links", url: pageUrl, pageUrl, pageTitle: tab.title || "", referrer: pageUrl, links });
  return links.length;
}

api.contextMenus.onClicked.addListener(async (info, tab) => {
  const pageUrl = info.pageUrl || tab?.url || "";
  const page = { kind: "media", url: pageUrl, pageUrl, pageTitle: tab?.title || "" };
  try {
    if (info.menuItemId === "namao-link") await send({ ...page, kind: "download", url: info.linkUrl, referrer: pageUrl });
    else if (info.menuItemId === "namao-video") await send(page);
    else if (info.menuItemId === "namao-media") await send(/^https?:/i.test(info.srcUrl || "") ? { ...page, kind: "download", url: info.srcUrl, referrer: pageUrl } : page);
    else if (info.menuItemId === "namao-all") await sendLinks(tab, pageUrl, Boolean(info.selectionText));
  } catch (error) {
    if (tab?.id != null) api.tabs.sendMessage(tab.id, { type: "namao-toast", text: error.message }, { frameId: 0 }).catch(() => {});
  }
});

// --- Messages from pages and the popup ------------------------------------
async function answer(message, sender) {
  switch (message?.type) {
    case "namao-send":
      await send({ ...message.payload, referrer: message.payload.referrer || sender.tab?.url || "" });
      return {};
    case "namao-status": {
      const status = await appStatus(true);
      return { online: Boolean(status), enabled: Boolean(status?.enabled) };
    }
    case "namao-page-links":
      return { count: await sendLinks(message.tab, message.tab.url, false) };
    default:
      return {};
  }
}

api.runtime.onMessage.addListener((message, sender, reply) => {
  answer(message, sender).then(value => reply({ ok: true, ...value }), error => reply({ ok: false, error: error.message }));
  return true;
});
