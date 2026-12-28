// Namao page helper: the download button on videos, and link collection.
(() => {
  const api = globalThis.browser ?? globalThis.chrome;
  if (window.__namaoLoaded) return;
  window.__namaoLoaded = true;

  const PREFS = { videoButton: true, quality: "ask", hiddenSites: [] };
  const QUALITIES = [["best", "Best quality"], ["1080p", "1080p"], ["720p", "720p"], ["480p", "480p"], ["mp3", "Audio, MP3"]];
  const MIN_WIDTH = 200, MIN_HEIGHT = 110;
  const site = location.hostname.replace(/^www\./, "");
  const prefs = { ...PREFS };
  const readPrefs = () => api.storage.local.get(PREFS).then(value => { Object.assign(prefs, value); if (!allowed()) hide(); }).catch(() => {});
  const allowed = () => prefs.videoButton !== false && !(prefs.hiddenSites || []).includes(site);
  api.storage.onChanged?.addListener(readPrefs);

  // --- Which address belongs to a video ----------------------------------
  // In a feed the page address is the feed, so look for the video's own link.
  const PERMALINKS = [
    [/(^|\.)youtube(-nocookie)?\.com$/, /^\/(watch$|shorts\/[^/]+|live\/[^/]+|embed\/[^/]+)/],
    [/(^|\.)(x|twitter)\.com$/, /^\/[^/]+\/status\/\d+/],
    [/(^|\.)instagram\.com$/, /^\/(?:[^/]+\/)?(p|reel|reels|tv)\/[^/]+/],
    [/(^|\.)facebook\.com$/, /^\/(watch\/?$|reel\/\d+|share\/[rv]\/|[^/]+\/videos\/)/],
    [/(^|\.)tiktok\.com$/, /^\/@[^/]+\/video\/\d+/],
    [/(^|\.)reddit\.com$/, /^\/(r|user)\/[^/]+\/comments\/[^/]+/],
  ];

  function pageOf(video) {
    const rule = PERMALINKS.find(([host]) => host.test(location.hostname));
    if (!rule || rule[1].test(location.pathname)) return location.href;
    for (let node = video.parentElement, depth = 0; node && depth < 25; node = node.parentElement, depth += 1) {
      for (const link of node.querySelectorAll("a[href]")) {
        const match = link.hostname === location.hostname && link.pathname.match(rule[1]);
        if (match) return link.pathname === "/watch" ? link.href : link.origin + match[0];
      }
    }
    return location.href;
  }

  function requestFor(video, format) {
    const src = video.currentSrc || video.src || "";
    const direct = /^https?:/i.test(src) && /\.(mp4|webm|mkv|mov|m4v)(\?|$)/i.test(src) && format !== "mp3";
    if (direct && !PERMALINKS.some(([host]) => host.test(location.hostname))) return { kind: "download", url: src, pageUrl: location.href, pageTitle: document.title };
    const url = pageOf(video);
    const title = url === location.href && window === window.top ? document.title.replace(/^\(\d+\)\s*/, "").replace(/ - YouTube$/, "") : "";
    return { kind: "media", url, pageUrl: location.href, pageTitle: title, format };
  }

  // --- The button ---------------------------------------------------------
  const el = (tag, className, text) => {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text) node.textContent = text;
    return node;
  };
  function icon(...paths) {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("aria-hidden", "true");
    for (const d of paths) {
      const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
      path.setAttribute("d", d);
      svg.append(path);
    }
    return svg;
  }

  /** Namao's logo, in its own colours. */
  function logo() {
    const svg = icon("M512 232C566 300 458 358 512 426C558 484 512 548 512 628", "M374 502 512 640 650 502", "M340 784H684");
    svg.setAttribute("viewBox", "100 100 824 824");
    svg.setAttribute("class", "logo");
    const tile = document.createElementNS("http://www.w3.org/2000/svg", "rect");
    for (const [name, value] of Object.entries({ x: 100, y: 100, width: 824, height: 824, rx: 190 })) tile.setAttribute(name, value);
    svg.prepend(tile);
    return svg;
  }

  const host = el("div");
  host.style.cssText = "all:initial;position:fixed;top:0;left:0;z-index:2147483647;display:none;";
  const shadow = host.attachShadow({ mode: "closed" });
  const style = el("style");
  style.textContent = `
    * { box-sizing: border-box; }
    .wrap { position: relative; font: 600 12px/1 system-ui, -apple-system, "Segoe UI", sans-serif; animation: in .14s ease-out; }
    @keyframes in { from { opacity: 0; transform: translateY(-3px); } }
    .pill { display: flex; height: 30px; border-radius: 11px; overflow: hidden; background: linear-gradient(165deg, rgba(58, 53, 47, .82), rgba(28, 25, 22, .86)); box-shadow: 0 0 0 1px rgba(255, 255, 255, .14), 0 4px 16px rgba(0, 0, 0, .35); }
    button { all: unset; box-sizing: border-box; cursor: pointer; color: #fff; }
    .pill button { display: flex; align-items: center; height: 100%; padding: 0 5px; }
    .pill button + button { padding: 0 7px; border-left: 1px solid rgba(255, 255, 255, .14); }
    .pill button:hover, .pill button:focus-visible { background: #80602f; }
    .pill button:disabled { cursor: default; }
    svg { width: 15px; height: 15px; fill: none; stroke: #ecd0a0; stroke-width: 2.6; stroke-linecap: round; stroke-linejoin: round; }
    button:hover svg, button:focus-visible svg { stroke: #fff; }
    .pill .logo { width: 22px; height: 22px; stroke: #fff; stroke-width: 76; }
    .logo rect { fill: #17b978; stroke: none; }
    .busy .logo { animation: pulse .8s ease-in-out infinite alternate; }
    @keyframes pulse { to { opacity: .4; } }
    .mark { width: 22px; height: 22px; padding: 2px; }
    .menu { position: absolute; right: 0; top: 35px; width: 168px; padding: 5px; border-radius: 15px; background: linear-gradient(165deg, #3a352f, #24201d); box-shadow: 0 0 0 1px rgba(255, 255, 255, .12), 0 12px 32px rgba(0, 0, 0, .45); font-weight: 500; }
    .menu.up { top: auto; bottom: 35px; }
    .menu[hidden] { display: none; }
    .menu button { display: block; width: 100%; padding: 8px 9px; border-radius: 10px; }
    .menu button:hover, .menu button:focus-visible { background: #80602f; }
    .menu hr { border: 0; border-top: 1px solid rgba(255, 255, 255, .1); margin: 4px; }
    .menu .quiet { color: #bdb6ab; }
    @media (prefers-reduced-motion: reduce) { .wrap, .busy .logo { animation: none; } }`;
  const wrap = el("div", "wrap");
  const pill = el("div", "pill");
  const main = el("button");
  /** The button is only a picture, so its name says what it shows. */
  function face(picture, text, className = "") {
    main.replaceChildren(picture);
    main.className = className;
    main.title = text;
    main.setAttribute("aria-label", text);
  }
  const mark = (className, ...paths) => { const svg = icon(...paths); svg.setAttribute("class", className); return svg; };
  const ready = () => face(logo(), "Download with Namao");
  ready();
  const more = el("button");
  more.title = "Choose quality";
  more.setAttribute("aria-label", "Choose quality");
  more.append(icon("m7 10 5 5 5-5"));
  const menu = el("div", "menu");
  menu.hidden = true;
  pill.append(main, more);
  wrap.append(pill, menu);
  shadow.append(style, wrap);

  const item = (text, run, className) => { const button = el("button", className, text); button.addEventListener("click", run); return button; };
  menu.append(
    ...QUALITIES.map(([format, text]) => item(text, () => send(format))),
    el("hr"),
    item("More options…", () => send("")),
    item("Hide on this site", () => {
      api.storage.local.set({ hiddenSites: [...new Set([...(prefs.hiddenSites || []), site])] }).catch(() => {});
      hide();
      toast("Hidden here. Turn it back on from the Namao icon.");
    }, "quiet"),
  );

  // The page must not treat clicks on the button as clicks on its player.
  for (const type of ["pointerdown", "pointerup", "mousedown", "mouseup", "click", "dblclick", "touchstart", "touchend", "keydown"]) {
    host.addEventListener(type, event => event.stopPropagation());
  }

  let current = null, busy = false, hideTimer = 0, trackTimer = 0;

  function hide() {
    clearTimeout(hideTimer); clearInterval(trackTimer);
    trackTimer = 0; current = null; menu.hidden = true;
    host.style.display = "none";
  }
  const hideSoon = delay => { clearTimeout(hideTimer); hideTimer = setTimeout(() => { if (menu.hidden && !busy) hide(); }, delay); };

  function place() {
    if (!current?.isConnected || document.fullscreenElement) { hide(); return; }
    const rect = current.getBoundingClientRect();
    if (rect.width < MIN_WIDTH || rect.height < MIN_HEIGHT || rect.bottom < 40 || rect.top > innerHeight - 40) { hide(); return; }
    const width = pill.offsetWidth || 62;
    const left = Math.min(rect.right, innerWidth) - width - 10;
    const top = Math.max(rect.top, 0) + 10;
    host.style.transform = `translate(${Math.round(Math.max(4, left))}px, ${Math.round(top)}px)`;
    menu.classList.toggle("up", top + 280 > innerHeight && top > 280);
  }

  function show(video) {
    clearTimeout(hideTimer);
    if (video !== current) {
      current = video;
      menu.hidden = true;
      if (!host.isConnected) document.documentElement.append(host);
      host.style.display = "block";
      if (!trackTimer) trackTimer = setInterval(place, 250);
    }
    place();
  }

  /** Players cover their video with other layers, so look through all of them. */
  function videoAt(root, x, y) {
    for (const node of root.elementsFromPoint(x, y)) {
      if (node instanceof HTMLVideoElement) {
        const rect = node.getBoundingClientRect();
        if (rect.width >= MIN_WIDTH && rect.height >= MIN_HEIGHT) return node;
      }
      const found = node.shadowRoot && node.shadowRoot !== root ? videoAt(node.shadowRoot, x, y) : null;
      if (found) return found;
    }
    return null;
  }

  let lastLook = 0;
  document.addEventListener("pointermove", event => {
    if (event.target === host) { clearTimeout(hideTimer); return; }
    const now = performance.now();
    if (now - lastLook < 120 || busy || !allowed() || document.fullscreenElement) return;
    lastLook = now;
    const video = videoAt(document, event.clientX, event.clientY);
    if (video) { show(video); hideSoon(3500); } else if (current) hideSoon(700);
  }, { passive: true, capture: true });
  document.addEventListener("pointerdown", event => { if (event.target !== host) menu.hidden = true; }, { passive: true, capture: true });
  document.addEventListener("fullscreenchange", hide);
  addEventListener("scroll", () => { if (current) place(); }, { passive: true, capture: true });

  more.addEventListener("click", () => { menu.hidden = !menu.hidden; });
  main.addEventListener("click", () => send(prefs.quality === "ask" ? "" : prefs.quality));
  shadow.addEventListener("keydown", event => { if (event.key === "Escape") menu.hidden = true; });

  async function send(format) {
    if (!current || busy) return;
    const payload = requestFor(current, format);
    busy = true;
    menu.hidden = true;
    main.disabled = true;
    face(logo(), "Sending…", "busy");
    const result = await api.runtime.sendMessage({ type: "namao-send", payload }).catch(() => null);
    if (result?.ok) face(mark("mark", "m5 12.5 4.5 4.5L19 7.5"), "Sent");
    else face(mark("mark", "M6 6l12 12", "M18 6 6 18"), "Failed");
    if (!result?.ok) toast("Namao isn't running. Open it and try again.");
    setTimeout(() => { busy = false; main.disabled = false; ready(); hide(); }, 1400);
  }

  function toast(text) {
    const note = el("div", "", text);
    note.setAttribute("role", "status");
    note.style.cssText = "all:initial;position:fixed;right:16px;bottom:16px;z-index:2147483647;max-width:320px;padding:11px 16px;border-radius:16px;background:#2e2a26;color:#fff;font:500 13px/1.4 system-ui,-apple-system,'Segoe UI',sans-serif;box-shadow:0 10px 30px rgba(0,0,0,.4)";
    document.documentElement.append(note);
    setTimeout(() => note.remove(), 3500);
  }

  // --- Links on the page --------------------------------------------------
  function collect(selectionOnly) {
    let nodes = [...document.querySelectorAll("a[href], img[src], video[src], source[src], audio[src]")];
    if (selectionOnly) {
      const selection = getSelection();
      if (selection?.rangeCount) nodes = nodes.filter(node => selection.containsNode(node, true));
    }
    const links = new Map();
    for (const node of nodes) {
      const url = node.href || node.currentSrc || node.src || "";
      if (!/^(https?|ftp):|^magnet:\?/i.test(url) || links.has(url)) continue;
      links.set(url, { url, text: (node.textContent || node.alt || "").trim().slice(0, 200) });
      if (links.size >= 5000) break;
    }
    return [...links.values()];
  }

  api.runtime.onMessage.addListener((message, _sender, reply) => {
    if (message?.type === "namao-collect-links") reply({ links: collect(Boolean(message.selectionOnly)) });
    if (message?.type === "namao-toast") toast(message.text);
    return false;
  });
  readPrefs();
})();
