// Runs in every page and every frame inside it. Shows a download button on the video that the
// person watches, and hands what the page tells about that video to the browser. Until a page
// has a video, this only waits for one.
(function () {
  if (window.__zivarVideo || !/^https?:$/.test(location.protocol)) return;
  Object.defineProperty(window, "__zivarVideo", { value: true });

  const MIN_WIDTH = 230;
  const MIN_HEIGHT = 125;
  // Shorter ones are effects of the page.
  const MIN_SECONDS = 4;
  const SHOWN_MS = 5000;
  const isYouTube = /(^|\.)(youtube|youtube-nocookie)\.com$/.test(location.hostname);
  const STREAM = /\.(m3u8|mpd)([?#/]|$)|[?&=/](m3u8|mpd)([?&#/]|$)/i;
  // Addresses of a single video, for pages that show many of them.
  const OWN_PAGE = /\/(status|reels?|p|videos?|shorts|clips?)\/[\w.-]{4,}|[?&]v=[\w-]{4,}|\/watch\b/;

  const top = window.top;
  const isTop = window === top;
  /** When each video got its content, which tells its streams from those of others. */
  const loadedAt = new WeakMap();
  const closed = new WeakSet();
  /** Addresses of streams that the page loaded, with the time. */
  const streams = [];
  let isWatching = false;
  let current = null;
  let button = null;
  let hideAt = 0;
  let timer = 0;

  function watch() {
    isWatching = true;
    try {
      new PerformanceObserver((list) => {
        for (const entry of list.getEntries()) {
          if (!STREAM.test(entry.name) || !/^https?:/.test(entry.name)) continue;
          const known = streams.findIndex((stream) => stream.url === entry.name);
          if (known >= 0) streams.splice(known, 1);
          streams.push({ url: entry.name, at: entry.startTime });
          if (streams.length > 12) streams.shift();
        }
      }).observe({ type: "resource", buffered: true });
    } catch {}
    window.addEventListener("pointermove", onMove, { capture: true, passive: true });
    window.addEventListener("scroll", place, { capture: true, passive: true });
    window.addEventListener("resize", place, { passive: true });
  }

  function isWanted(video) {
    if (!video.isConnected || closed.has(video) || document.fullscreenElement) return false;
    // The small previews on other pages of YouTube play a video that has another address.
    if (isYouTube && !/^\/(watch|shorts|live|embed)\b/.test(location.pathname)) return false;
    if (!video.currentSrc && !video.srcObject || video.readyState === 0) return false;
    if (video.duration < MIN_SECONDS) return false;
    // A camera or a call.
    if (video.srcObject instanceof MediaStream) return false;
    const box = video.getBoundingClientRect();
    return box.width >= MIN_WIDTH && box.height >= MIN_HEIGHT && box.bottom > 40 && box.top < innerHeight - 20 && box.right > 0 && box.left < innerWidth;
  }

  function onVideo(event) {
    const video = event.composedPath()[0];
    if (!(video instanceof HTMLVideoElement)) return;
    if (!isWatching) watch();
    if (event.type === "loadstart") {
      closed.delete(video);
      return;
    }
    if (event.type === "loadedmetadata") {
      loadedAt.set(video, performance.now());
      return;
    }
    show(video);
  }

  for (const type of ["loadstart", "loadedmetadata", "playing"]) document.addEventListener(type, onVideo, true);

  // Some players keep their video in a part of the page that its events do not leave.
  document.addEventListener("pointerover", (event) => {
    for (const el of event.composedPath()) {
      const video = el instanceof HTMLVideoElement ? el : el.shadowRoot && el.shadowRoot.querySelector("video");
      if (!video) continue;
      if (!isWatching) watch();
      if (video !== current) show(video);
      return;
    }
  }, { capture: true, passive: true });

  let lastMove = 0;
  function onMove(event) {
    const now = performance.now();
    if (now - lastMove < 150) return;
    lastMove = now;
    const { clientX: x, clientY: y } = event;
    const isOver = (video) => {
      const box = video.getBoundingClientRect();
      return x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
    };
    if (current && current.isConnected && isOver(current)) return show(current);
    // Players lay other elements over their video, so its place counts.
    for (const video of document.getElementsByTagName("video")) {
      if (isOver(video) && isWanted(video)) return show(video);
    }
  }

  function show(video) {
    if (!isWanted(video)) return;
    current = video;
    hideAt = performance.now() + SHOWN_MS;
    if (!button) button = makeButton();
    // The end of the page, so that nothing covers it.
    if (!button.host.isConnected) document.documentElement.append(button.host);
    place();
    if (!timer) timer = setInterval(tick, 400);
  }

  function hide() {
    clearInterval(timer);
    timer = 0;
    current = null;
    if (button) button.host.remove();
  }

  function tick() {
    if (!current || !isWanted(current) || performance.now() > hideAt && !button.host.matches(":hover")) hide();
    else place();
  }

  function place() {
    if (!current || !button) return;
    const box = current.getBoundingClientRect();
    button.set("top", Math.max(8, box.top + 10) + "px");
    button.set("left", Math.max(8, Math.min(innerWidth, box.right) - button.host.offsetWidth - 10) + "px");
  }

  function makeButton() {
    const make = (tag, parent, text) => {
      const el = document.createElement(tag);
      if (text) el.textContent = text;
      if (parent) parent.append(el);
      return el;
    };
    const host = make("div");
    // The styles of the page may be meant for anything, so what matters is set here.
    const set = (name, value) => host.style.setProperty(name, value, "important");
    const fixed = { display: "block", position: "fixed", right: "auto", bottom: "auto", width: "auto", height: "auto", margin: "0", padding: "0", border: "0",
      background: "none", transform: "none", filter: "none", opacity: "1", visibility: "visible", "pointer-events": "auto", "z-index": "2147483647" };
    for (const [name, value] of Object.entries(fixed)) set(name, value);
    const root = host.attachShadow({ mode: "closed" });
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(`
      .bar { display: flex; font: 600 13px/1 "Segoe UI", system-ui, sans-serif; border-radius: 8px; overflow: hidden;
        background: #14202b; color: #fff; box-shadow: 0 1px 6px rgb(0 0 0 / .45); }
      button { all: unset; box-sizing: border-box; cursor: pointer; display: flex; align-items: center; gap: 7px; height: 32px; padding: 0 11px; }
      button:hover { background: #1f8fc0; }
      button:focus-visible { outline: 2px solid #33b5e5; outline-offset: -2px; }
      .close { padding: 0 9px; border-left: 1px solid rgb(255 255 255 / .18); }
      svg { width: 15px; height: 15px; fill: none; stroke: currentColor; stroke-width: 2.2; stroke-linecap: round; stroke-linejoin: round; }
      .close svg { width: 10px; height: 10px; }`);
    root.adoptedStyleSheets = [sheet];
    const bar = make("div", root);
    bar.className = "bar";
    const addIcon = (el, path) => {
      const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
      svg.setAttribute("viewBox", "0 0 24 24");
      const line = document.createElementNS("http://www.w3.org/2000/svg", "path");
      line.setAttribute("d", path);
      svg.append(line);
      el.append(svg);
    };
    const get = make("button", bar);
    addIcon(get, "M12 4v11M7 11l5 5 5-5M5 20h14");
    make("span", get, tr("Download video"));
    const close = make("button", bar);
    close.className = "close";
    close.title = tr("Hide for this video");
    close.setAttribute("aria-label", close.title);
    addIcon(close, "M4 4l16 16M20 4 4 20");
    // The player must not take a click on this as one on the video.
    for (const type of ["pointerdown", "pointerup", "mousedown", "mouseup", "click", "dblclick", "touchstart", "touchend"]) {
      host.addEventListener(type, (event) => event.stopPropagation());
    }
    get.addEventListener("click", (event) => { if (event.isTrusted && current) ask(current); });
    close.addEventListener("click", () => {
      if (current) closed.add(current);
      hide();
    });
    return { host, set };
  }

  /** The page of this one video, when the page around it shows many. */
  function pageOf(video) {
    if (!isTop || OWN_PAGE.test(location.pathname + location.search)) return location.href;
    let el = video;
    for (let depth = 0; el && depth < 14; depth++) {
      if (el.tagName === "A" && OWN_PAGE.test(el.href)) return el.href;
      if (el.querySelectorAll) {
        const link = Array.from(el.querySelectorAll("a[href]")).find((a) => /^https?:/.test(a.href) && a.hostname === location.hostname && OWN_PAGE.test(a.pathname + a.search));
        if (link) return link.href;
      }
      el = el.parentNode || el.host;
    }
    return location.href;
  }

  function ask(video) {
    const loaded = loadedAt.get(video) ?? Infinity;
    // Those that came right before this video belong to it. The newest go first.
    const own = streams.filter((stream) => stream.at <= loaded).reverse();
    const later = streams.filter((stream) => stream.at > loaded);
    send({
      page: pageOf(video),
      title: document.title,
      src: /^https?:/.test(video.currentSrc) ? video.currentSrc : "",
      streams: [...own, ...later].map((stream) => stream.url).slice(0, 6),
    });
  }

  function send(video) {
    if (isTop) window.ipc.postMessage(JSON.stringify({ type: "video", ...video }));
    else top.postMessage({ zivarVideo: video }, "*");
  }

  // Only the page itself can reach the browser, so the frames inside it go through here.
  if (isTop) {
    window.addEventListener("message", (event) => {
      const video = event.data && event.data.zivarVideo;
      if (!video || typeof video !== "object" || !navigator.userActivation.hasBeenActive) return;
      event.stopImmediatePropagation();
      send({ page: String(video.page), title: document.title || String(video.title), src: String(video.src), streams: Array.from(video.streams || [], String).slice(0, 6), frame: location.href });
    }, true);
  }
})();
