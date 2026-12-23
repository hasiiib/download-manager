// Namao browser integration: hands downloads, links and videos to the Namao app.
const api = globalThis.browser ?? globalThis.chrome;
const ENDPOINT = "http://127.0.0.1:51760";
const HEADERS = { "Content-Type": "application/json", "X-Namao-Client": "extension" };
const DEFAULTS = { capture: true, videoButton: true };
let statusCache = { at: 0, value: null };

async function prefs() {
  const stored = await api.storage.local.get(DEFAULTS);
  return { ...DEFAULTS, ...stored };
}

async function appStatus(force = false) {
  if (!force && Date.now() - statusCache.at < 30000) return statusCache.value;
  try {
    const response = await fetch(ENDPOINT + "/status", { headers: HEADERS, cache: "no-store" });
    statusCache = { at: Date.now(), value: response.ok ? await response.json() : null };
  } catch {
    statusCache = { at: Date.now(), value: null };
  }
  return statusCache.value;
}

async function cookieHeader(url) {
  try {
    if (!api.cookies) return "";
    const cookies = await api.cookies.getAll({ url });
    return cookies.map(cookie => cookie.name + "=" + cookie.value).join("; ");
  } catch {
    return "";
  }
}

async function send(payload) {
  const body = {
    userAgent: navigator.userAgent,
    ...payload,
  };
  if (body.url && !body.cookies && /^https?:/i.test(body.url)) body.cookies = await cookieHeader(body.url);
  const response = await fetch(ENDPOINT + "/add", { method: "POST", headers: HEADERS, body: JSON.stringify(body) });
  if (!response.ok) throw new Error("Namao refused the request (" + response.status + ")");
  return true;
}

function extensionOf(name) {
  const clean = (name || "").split(/[?#]/)[0];
  const last = clean.split(/[\\/]/).pop() || "";
  const dot = last.lastIndexOf(".");
  return dot > 0 ? last.slice(dot + 1).toLowerCase() : "";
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

// --- Capture browser downloads -------------------------------------------
const handled = new Set();

api.downloads.onCreated.addListener(async item => {
  try {
    const settings = await prefs();
    if (!settings.capture || handled.has(item.id)) return;
    const url = item.finalUrl || item.url || "";
    if (!/^(https?|ftp):/i.test(url)) return; // blob:, data: and file: stay in the browser
    const status = await appStatus();
    if (!status || !status.enabled) return;
    if (excluded(hostOf(url), status.excludeHosts) || excluded(hostOf(item.referrer || ""), status.excludeHosts)) return;
    const name = item.filename || url;
    const ext = extensionOf(name) || extensionOf(url);
    const wanted = new Set((status.captureExtensions || []).map(value => String(value).toLowerCase()));
    for (const meta of ["torrent", "metalink", "meta4"]) wanted.add(meta);
    if (!ext || !wanted.has(ext)) return;
    handled.add(item.id);
    await send({
      kind: "download", url, referrer: item.referrer || "",
      fileName: (item.filename || "").split(/[\\/]/).pop() || "",
      fileSize: item.totalBytes > 0 ? item.totalBytes : (item.fileSize > 0 ? item.fileSize : 0),
      mime: item.mime || "",
    });
    // Only cancel once Namao has accepted the download.
    await api.downloads.cancel(item.id).catch(() => {});
    await api.downloads.erase({ id: item.id }).catch(() => {});
  } catch {
    // Namao is not running or refused: let the browser download normally.
    handled.delete(item.id);
  }
});

// --- Context menus --------------------------------------------------------
function createMenus() {
  api.contextMenus.removeAll(() => {
    api.contextMenus.create({ id: "namao-link", title: "Download with Namao", contexts: ["link"] });
    api.contextMenus.create({ id: "namao-media", title: "Download with Namao", contexts: ["image", "video", "audio"] });
    api.contextMenus.create({ id: "namao-video", title: "Download video from this page with Namao", contexts: ["page", "video"] });
    api.contextMenus.create({ id: "namao-all", title: "Download all links with Namao…", contexts: ["page", "selection"] });
  });
}
api.runtime.onInstalled.addListener(createMenus);
api.runtime.onStartup?.addListener(createMenus);

async function collectLinks(tabId, selectionOnly) {
  try {
    const response = await api.tabs.sendMessage(tabId, { type: "namao-collect-links", selectionOnly });
    return response?.links || [];
  } catch {
    return [];
  }
}

async function notifyFailure(tabId) {
  try { await api.tabs.sendMessage(tabId, { type: "namao-toast", text: "Namao is not running. Start Namao and try again." }); } catch { /* ignore */ }
}

api.contextMenus.onClicked.addListener(async (info, tab) => {
  try {
    const pageUrl = info.pageUrl || tab?.url || "";
    if (info.menuItemId === "namao-link") {
      await send({ kind: "download", url: info.linkUrl, referrer: pageUrl, pageUrl, pageTitle: tab?.title || "" });
    } else if (info.menuItemId === "namao-media") {
      const url = info.srcUrl || "";
      if (/^https?:/i.test(url)) await send({ kind: "download", url, referrer: pageUrl, pageUrl });
      else await send({ kind: "media", url: pageUrl, pageUrl, pageTitle: tab?.title || "" });
    } else if (info.menuItemId === "namao-video") {
      await send({ kind: "media", url: pageUrl, pageUrl, pageTitle: tab?.title || "" });
    } else if (info.menuItemId === "namao-all" && tab?.id != null) {
      const links = await collectLinks(tab.id, info.menuItemId === "namao-all" && !!info.selectionText);
      await send({ kind: "links", url: pageUrl, pageUrl, pageTitle: tab?.title || "", referrer: pageUrl, links });
    }
  } catch {
    if (tab?.id != null) notifyFailure(tab.id);
  }
});

// --- Messages from the content script and popup -------------------------
api.runtime.onMessage.addListener((message, sender, reply) => {
  (async () => {
    if (message?.type === "namao-send") {
      try {
        await send({ ...message.payload, referrer: message.payload.referrer || sender.tab?.url || "" });
        reply({ ok: true });
      } catch (error) {
        reply({ ok: false, error: String(error?.message || error) });
      }
    } else if (message?.type === "namao-status") {
      const status = await appStatus(true);
      reply({ ok: !!status, status, prefs: await prefs() });
    } else if (message?.type === "namao-prefs") {
      await api.storage.local.set(message.prefs || {});
      reply({ ok: true, prefs: await prefs() });
    } else if (message?.type === "namao-page-links") {
      const links = await collectLinks(message.tabId, false);
      try {
        await send({ kind: "links", url: message.pageUrl, pageUrl: message.pageUrl, pageTitle: message.pageTitle, referrer: message.pageUrl, links });
        reply({ ok: true, count: links.length });
      } catch (error) {
        reply({ ok: false, error: String(error?.message || error) });
      }
    }
  })();
  return true;
});
