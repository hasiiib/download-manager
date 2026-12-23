const api = globalThis.browser ?? globalThis.chrome;
const $ = id => document.getElementById(id);

async function activeTab() {
  const [tab] = await api.tabs.query({ active: true, currentWindow: true });
  return tab;
}

async function refresh() {
  const result = await api.runtime.sendMessage({ type: "namao-status" }).catch(() => null);
  const online = !!result?.ok;
  $("dot").classList.toggle("on", online);
  $("state").textContent = online ? (result.status.enabled ? "Connected" : "Integration off") : "Not running";
  $("capture").checked = result?.prefs?.capture !== false;
  $("videoButton").checked = result?.prefs?.videoButton !== false;
  $("video").disabled = !online;
  $("links").disabled = !online;
  if (!online) $("note").textContent = "Start Namao to send downloads.";
}

for (const id of ["capture", "videoButton"]) {
  $(id).addEventListener("change", () => api.runtime.sendMessage({ type: "namao-prefs", prefs: { [id]: $(id).checked } }));
}

$("video").addEventListener("click", async () => {
  const tab = await activeTab();
  const result = await api.runtime.sendMessage({ type: "namao-send", payload: { kind: "media", url: tab.url, pageUrl: tab.url, pageTitle: tab.title } });
  $("note").textContent = result?.ok ? "Sent to Namao." : (result?.error || "Could not reach Namao.");
});

$("links").addEventListener("click", async () => {
  const tab = await activeTab();
  const result = await api.runtime.sendMessage({ type: "namao-page-links", tabId: tab.id, pageUrl: tab.url, pageTitle: tab.title });
  $("note").textContent = result?.ok ? `Sent ${result.count} links to Namao.` : (result?.error || "Could not reach Namao.");
});

refresh();
