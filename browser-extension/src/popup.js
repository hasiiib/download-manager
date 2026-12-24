const api = globalThis.browser ?? globalThis.chrome;
const $ = id => document.getElementById(id);
const ask = message => api.runtime.sendMessage(message).catch(() => null);
const EVERYWHERE = { origins: ["<all_urls>"] };
let tab, site = "", hiddenSites = [];

function note(text) {
  $("note").textContent = text;
  $("note").hidden = !text;
}

async function refresh() {
  [tab] = await api.tabs.query({ active: true, currentWindow: true });
  const onWeb = /^https?:/i.test(tab?.url || "");
  if (onWeb) site = new URL(tab.url).hostname.replace(/^www\./, "");

  const prefs = await api.storage.local.get({ capture: true, videoButton: true, quality: "ask", hiddenSites: [] });
  hiddenSites = prefs.hiddenSites;
  $("capture").checked = prefs.capture;
  $("videoButton").checked = prefs.videoButton;
  $("quality").value = prefs.quality;
  $("siteRow").hidden = !hiddenSites.includes(site);
  $("siteName").textContent = `Button on ${site}`;

  // Firefox lets people install the extension without access to websites.
  const access = await api.permissions.contains(EVERYWHERE).catch(() => true);
  $("access").hidden = access;

  const status = await ask({ type: "namao-status" });
  const online = Boolean(status?.online);
  $("state").className = online ? "on" : "off";
  $("state").textContent = online ? "Connected" : "Not running";
  $("video").disabled = $("links").disabled = !online || !onWeb;
  if (!online && access) note("Open the Namao app to send downloads to it.");
  else if (online && !status.enabled) note("Taking over downloads is turned off in Namao's settings.");
}

for (const id of ["capture", "videoButton"]) $(id).addEventListener("change", () => api.storage.local.set({ [id]: $(id).checked }));
$("quality").addEventListener("change", () => api.storage.local.set({ quality: $("quality").value }));
$("siteButton").addEventListener("change", () => {
  hiddenSites = $("siteButton").checked ? hiddenSites.filter(name => name !== site) : [...hiddenSites, site];
  api.storage.local.set({ hiddenSites });
});
$("access").addEventListener("click", () => { api.permissions.request(EVERYWHERE).then(granted => { if (granted) { note(""); refresh(); } }).catch(() => {}); });

$("video").addEventListener("click", async () => {
  const quality = $("quality").value;
  const payload = { kind: "media", url: tab.url, pageUrl: tab.url, pageTitle: quality === "ask" ? tab.title : "", format: quality === "ask" ? "" : quality };
  const result = await ask({ type: "namao-send", payload });
  note(result?.ok ? "Sent to Namao" : result?.error || "Couldn't reach Namao");
});

$("links").addEventListener("click", async () => {
  const result = await ask({ type: "namao-page-links", tab: { id: tab.id, url: tab.url, title: tab.title } });
  note(result?.ok ? `Sent ${result.count} links to Namao` : result?.error || "Couldn't reach Namao");
});

refresh();
