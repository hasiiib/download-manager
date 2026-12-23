// Namao page helper: floating "Download video" button and link collection.
(() => {
  const api = globalThis.browser ?? globalThis.chrome;
  if (window.__namaoLoaded) return;
  window.__namaoLoaded = true;

  let enabled = true;
  api.storage.local.get({ videoButton: true }).then(value => { enabled = value.videoButton !== false; }).catch(() => {});
  api.storage.onChanged?.addListener(changes => { if (changes.videoButton) enabled = changes.videoButton.newValue !== false; });

  const host = document.createElement("div");
  host.style.cssText = "position:absolute;z-index:2147483647;display:none;pointer-events:auto;";
  const shadow = host.attachShadow({ mode: "closed" });
  shadow.innerHTML = `<style>
    button{all:initial;display:flex;align-items:center;gap:7px;padding:7px 12px 7px 9px;border-radius:999px;cursor:pointer;
      font:600 12px/1 system-ui,-apple-system,Segoe UI,sans-serif;color:#fff;background:linear-gradient(135deg,#6d5cff,#1fb5c4);
      box-shadow:0 6px 20px rgba(10,14,40,.45);transition:transform .12s ease,opacity .12s ease;opacity:.94}
    button:hover{transform:translateY(-1px);opacity:1}
    svg{width:15px;height:15px}
  </style><button type="button" title="Download this video with Namao">
    <svg viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3c1.6 2-1.6 3.6 0 5.6 1.3 1.6 0 3.2 0 5.4"/><path d="m7 11 5 5 5-5"/><path d="M6 21h12"/></svg>
    <span>Download video</span></button>`;
  const button = shadow.querySelector("button");
  let current = null;
  let hideTimer = 0;

  const attach = () => { if (!host.isConnected) (document.body || document.documentElement).appendChild(host); };

  function place(video) {
    const rect = video.getBoundingClientRect();
    if (rect.width < 240 || rect.height < 135) return;
    attach();
    current = video;
    host.style.top = window.scrollY + rect.top + 10 + "px";
    host.style.left = window.scrollX + rect.right - 160 + "px";
    host.style.display = "block";
  }

  document.addEventListener("mouseover", event => {
    if (!enabled) return;
    const target = event.target;
    const video = target instanceof HTMLVideoElement ? target : target?.closest?.("video");
    if (video) { clearTimeout(hideTimer); place(video); }
    else if (current && !host.contains(target)) {
      clearTimeout(hideTimer);
      hideTimer = setTimeout(() => { host.style.display = "none"; current = null; }, 1600);
    }
  }, { passive: true });

  function toast(text) {
    const note = document.createElement("div");
    note.textContent = text;
    note.style.cssText = "position:fixed;right:18px;bottom:18px;z-index:2147483647;padding:11px 15px;border-radius:10px;background:#141a2e;color:#fff;font:13px system-ui,sans-serif;box-shadow:0 10px 30px rgba(0,0,0,.35)";
    document.documentElement.appendChild(note);
    setTimeout(() => note.remove(), 3200);
  }

  button.addEventListener("click", async event => {
    event.preventDefault();
    event.stopPropagation();
    const src = current?.currentSrc || current?.src || "";
    const direct = /^https?:/i.test(src) && /\.(mp4|webm|mkv|mov|m4v)(\?|$)/i.test(src);
    const payload = direct
      ? { kind: "download", url: src, pageUrl: location.href, pageTitle: document.title }
      : { kind: "media", url: location.href, pageUrl: location.href, pageTitle: document.title };
    const result = await api.runtime.sendMessage({ type: "namao-send", payload }).catch(() => null);
    toast(result?.ok ? "Sent to Namao" : "Namao is not running");
    host.style.display = "none";
  });

  function collect(selectionOnly) {
    let anchors = Array.from(document.querySelectorAll("a[href], img[src], video[src], source[src], audio[src]"));
    if (selectionOnly) {
      const selection = window.getSelection();
      if (selection && selection.rangeCount) anchors = anchors.filter(node => selection.containsNode(node, true));
    }
    const seen = new Set();
    const links = [];
    for (const node of anchors) {
      const url = node.href || node.currentSrc || node.src || "";
      if (!/^(https?|ftp):|^magnet:\?/i.test(url) || seen.has(url)) continue;
      seen.add(url);
      links.push({ url, text: (node.textContent || node.alt || "").trim().slice(0, 200) });
      if (links.length >= 5000) break;
    }
    return links;
  }

  api.runtime.onMessage.addListener((message, _sender, reply) => {
    if (message?.type === "namao-collect-links") { reply({ links: collect(!!message.selectionOnly) }); return true; }
    if (message?.type === "namao-toast") { toast(message.text); }
    return false;
  });
})();
