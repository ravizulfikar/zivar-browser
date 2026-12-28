// Zivar's own pages: zivar://settings and the other entries of its menu. They are drawn over the
// tab that has the address, see src/pages.rs. This script shares its scope with chrome.html.

// ---- Building blocks, so that every page looks the same ----

// Makes an element: h("button.pill-btn", { onclick, title }, "Text", child, ...). Text is never
// read as HTML, because much of it comes from websites.
function h(tag, props, ...children) {
  const [name, ...classes] = tag.split(".");
  const el = document.createElement(name);
  if (classes.length) el.className = classes.join(" ");
  for (const [key, value] of Object.entries(props || {})) {
    if (value === undefined || value === null || value === false) continue;
    if (key === "style") el.style.cssText = value;
    else if (key.startsWith("on") || key === "value" || key === "textContent") el[key] = value;
    else el.setAttribute(key, value === true ? "" : value);
  }
  el.append(...children.flat().filter((child) => child !== null && child !== undefined && child !== false));
  return el;
}

function iconEl(paths, size = 18) {
  const box = h("span.icon");
  box.innerHTML = icon(paths, size);
  return box;
}

// A heading with rows below it on one card. `note` is one line under the heading.
function group(title, note, ...rows) {
  return h("section.set-group", null,
    title && h("h2", null, title),
    note && h("p.set-note", null, note),
    h("div.set-card", null, ...rows));
}

const rowText = (title, sub) => h("div.set-text", null, h("div.list-title", null, title), sub && h("div.list-sub", null, sub));

// Text at the left, controls at the right.
function row(title, sub, ...controls) {
  return h("div.set-row", null, rowText(title, sub), h("div.set-controls", null, ...controls));
}

// Text above, with controls that need the whole width below it.
function stack(title, sub, ...content) {
  return h("div.set-row.stack", null, title && rowText(title, sub), ...content);
}

// Something in a list: a picture, two lines of text and what can be done with it.
function item({ lead, title, sub, hint, onOpen, onOpenNew }, ...controls) {
  const text = rowText(title, sub);
  const main = onOpen
    ? h("button.set-open", { title: hint, onclick: onOpen, onauxclick: (e) => { if (e.button === 1 && onOpenNew) onOpenNew(); } }, lead, text)
    : h("div.set-open", { title: hint }, lead, text);
  return h("div.set-row.item", null, main, h("div.set-controls", null, ...controls));
}

const empty = (title, text) => h("div.set-empty", null, h("div.list-title", null, title), text && h("div.list-sub", null, text));

const line = (...children) => h("div.set-line", null, ...children);

function button(label, onclick, kind = "", props = {}) {
  return h("button.pill-btn" + (kind && "." + kind), { onclick, ...props }, label);
}

function iconButton(paths, label, onclick) {
  return h("button.icon-btn", { title: label, "aria-label": label, onclick }, iconEl(paths, 16));
}

function toggle(label, on, onclick) {
  return h("button.switch", { role: "switch", "aria-checked": String(!!on), "aria-label": label, onclick });
}

function choice(label, options, value, onPick) {
  const box = h("select", { "aria-label": label, onchange: () => onPick(box.value) },
    options.map(([id, name]) => h("option", { value: id }, name)));
  box.value = value;
  return box;
}

// Shows all of a few options side by side.
function segmented(label, options, value, onPick) {
  return h("div.seg", { role: "group", "aria-label": label },
    options.map(([id, name, hint]) => h("button", { "aria-pressed": String(id === value), title: hint, onclick: () => onPick(id) }, name)));
}

// `keep` names what was typed, so that it is still there after the page is drawn again.
function field(label, { keep, onEnter, ...props } = {}) {
  return h("input.ua-input", {
    type: "text", "aria-label": label, placeholder: label, autocomplete: "off", spellcheck: "false", "data-keep": keep, ...props,
    onkeydown: onEnter && ((e) => { if (e.key === "Enter") { e.preventDefault(); onEnter(); } }),
  });
}

function textBox(label, { keep, ...props } = {}) {
  return h("textarea.dev-textarea", { "aria-label": label, placeholder: label, spellcheck: "false", "data-keep": keep, ...props });
}

// A button for what cannot be undone. It asks once more at the same place.
function sureButton(paths, label, sure, onYes) {
  const box = h("span.sure");
  const rest = () => box.replaceChildren(paths ? iconButton(paths, label, ask) : button(label, ask));
  const ask = () => {
    const cancel = button("Cancel", rest);
    box.replaceChildren(cancel, button(sure, onYes, "danger"));
    cancel.focus();
  };
  rest();
  return box;
}

function siteIcon(url) {
  const box = h("span.lead");
  setSiteIcon(box, url);
  return box;
}

const PAGE_ICONS = {
  settings: '<path d="M4 7h10M18 7h2M4 17h2M10 17h10"/><circle cx="16" cy="7" r="2"/><circle cx="8" cy="17" r="2"/>',
  downloads: '<path d="M12 4v11M7 11l5 5 5-5M5 20h14"/>',
  workspaces: '<rect x="3.5" y="4" width="17" height="6.5" rx="2"/><rect x="3.5" y="13.5" width="17" height="6.5" rx="2"/><path d="M7 7.2v.01M7 16.7v.01"/>',
  containers: '<path d="m12 3 9 5-9 5-9-5zM3 13l9 5 9-5"/>',
  agents: '<rect x="5" y="8" width="14" height="11" rx="3"/><path d="M12 8V4M9.5 13v1M14.5 13v1M2.5 12.5v2.5M21.5 12.5v2.5"/>',
  developer: '<path d="m16 18 6-6-6-6M8 6l-6 6 6 6"/>',
  api: '<path d="M21 3 10 14M21 3l-7 18-4-7-7-4z"/>',
  utilities: '<path d="M4 6h16M4 12h16M4 18h9"/>',
  remove: '<path d="M5 7h14M10 7V4.5h4V7M7 7l.8 12.5h8.4L17 7M10.3 10.5v5.5M13.7 10.5v5.5"/>',
  edit: '<path d="m4 20 1-4.5L16 4.5l3.5 3.5L8.5 19z"/>',
  copy: '<rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V5.5A1.5 1.5 0 0 0 14.5 4h-9A1.5 1.5 0 0 0 4 5.5v9A1.5 1.5 0 0 0 5.5 16H8"/>',
  folder: '<path d="M3 7.5A1.5 1.5 0 0 1 4.5 6H9l2 2.5h8.5A1.5 1.5 0 0 1 21 10v8a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18z"/>',
  file: '<path d="M6 3h8l5 5v13H6zM14 3v5h5"/>',
  person: '<circle cx="12" cy="8" r="4"/><path d="M4.5 20a7.5 7.5 0 0 1 15 0"/>',
  key: '<circle cx="8" cy="15" r="4"/><path d="m11 12 8.5-8.5M16 7l3 3"/>',
  check: '<path d="m5 12.5 4.5 4.5L19 7.5"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  pause: '<path d="M9 6v12M15 6v12"/>',
  play: '<path d="M8 5.5v13l10.5-6.5z"/>',
  retry: '<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3M19.5 4v4h-4"/>',
  up: '<path d="m6 14.5 6-6 6 6"/>',
  down: '<path d="m6 9.5 6 6 6-6"/>',
  stop: '<path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/>',
  link: '<path d="M10 14a4 4 0 0 0 5.7 0l3.1-3.1a4 4 0 0 0-5.7-5.7L12 6.3M14 10a4 4 0 0 0-5.7 0l-3.1 3.1a4 4 0 0 0 5.7 5.7l1.1-1.1"/>',
};

const plural = (n, one) => `${n} ${one}${n === 1 ? "" : "s"}`;

function hostOf(url) {
  try { return new URL(url).host.replace(/^www\./, ""); } catch (_) { return ""; }
}

// ---- The pages ----

// Every page by the name in its address, in the order of the menu.
//   title, sub    the heading and one line below it
//   icon          in the menu and on the tab
//   render(body)  fills the page
//   uses(state)   what it shows. It is drawn again only when that changes, so a website that
//                 loads in the background never disturbs somebody who is typing.
//   live(state)   updates the parts that change often, without drawing the page again
//   count(state)  a number in the menu
//   actions()     buttons beside the heading
//   search        the text in its search field; filterPage() then runs for what was typed
//   sections      parts of a long page, shown one at a time: [id, name]
//   fill          leaves the whole width and height to render(), without heading or margins
//   divider       starts a new part of the menu
const PANELS = {};

// ---- Settings ----
PANELS.settings = {
  title: "Settings",
  icon: PAGE_ICONS.settings,
  search: "Search settings",
  uses: (s) => [s.settings, s.connectionWaits],
  live(s) {
    const note = document.getElementById("set-blocked");
    if (note) note.textContent = s.blockedCount ? `Stops them before they load, which also saves memory. ${s.blockedCount.toLocaleString()} blocked since Zivar started.` : "Stops them before they load, which also saves memory";
  },
  render(body) {
    const s = appState.settings;
    const send = (type) => () => sendIpc({ type });

    const home = field("https://www.google.com/", { value: s.homeUrl || "", "aria-label": "Home page", onEnter: () => saveHome() });
    const saveHome = () => sendIpc({ type: "set_home_url", url: home.value.trim() });
    const agent = field("Default", { value: s.userAgent || "", "aria-label": "User agent", onEnter: () => saveAgent() });
    const saveAgent = () => sendIpc({ type: "set_user_agent", userAgent: agent.value.trim() });

    const adblock = row("Block ads and trackers", " ", toggle("Block ads and trackers", s.adblockEnabled, send("toggle_adblock")));
    adblock.querySelector(".list-sub").id = "set-blocked";

    const sites = h("div.set-row.stack", { id: "notif-sites", hidden: true }, rowText("Websites that asked", null));

    const importButtons = [["chrome", "Chrome"], ["edge", "Edge"], ["brave", "Brave"], ["firefox", "Firefox"]].map(([browser, name]) =>
      button(name, () => sendIpc({ type: browser === "firefox" ? "import_browser_data" : "offer_import", browser })));

    body.append(
      group("Appearance", null,
        row("Theme", "Colors of the browser window",
          segmented("Theme", [["dark", "Dark"], ["light", "Light"], ["midnight", "Midnight"], ["rose", "Rose"]], s.theme, (theme) => sendIpc({ type: "set_theme", theme }))),
        row("Dark websites", "Gives bright websites dark colors", toggle("Dark websites", s.forceDarkMode, send("toggle_force_dark"))),
        row("Vertical tabs", "Shows tabs in a column at the left", toggle("Vertical tabs", s.sidebarMode, send("toggle_sidebar"))),
        row("Bookmarks bar", "Shows bookmarks under the address bar (Ctrl+Shift+B)", toggle("Bookmarks bar", s.showBookmarksBar, send("toggle_bookmarks_bar")))),
      group("Search and start", null,
        row("Search engine", "Shortcuts also work: !yt, !gh, !w and !g before your search",
          choice("Search engine", [["duckduckgo", "DuckDuckGo"], ["google", "Google"], ["brave", "Brave Search"], ["bing", "Bing"]], s.searchEngine || "duckduckgo", (engine) => sendIpc({ type: "set_search_engine", engine }))),
        row("On startup", "Restored tabs load only when you open them",
          choice("On startup", [["home", "Open the home page"], ["restore", "Continue where you left off"]], s.startup, (mode) => sendIpc({ type: "set_startup", mode }))),
        row("Home page", "Leave empty for Google", home, button("Save", saveHome))),
      group("Privacy", null,
        adblock,
        row("Block pop-ups", "Blocks windows that open without a click", toggle("Block pop-ups", s.blockPopups, send("toggle_popup_blocker"))),
        row("Notifications", "Websites ask first. Their messages arrive while Zivar is running.", toggle("Notifications", s.notificationsEnabled !== false, send("toggle_notifications"))),
        sites,
        row("Clear browsing data", `Removes history, cookies and cache, and signs you out of websites in the workspace “${appState.activeWorkspace}”. Other workspaces and containers stay signed in.`,
          sureButton(null, "Clear data", "Clear and sign out", send("clear_browsing_data")))),
      connectionSettings(),
      downloadSettings(),
      downloadTimes(),
      group("Performance", null,
        row("Save memory", "Pauses hidden tabs and puts idle ones to sleep after 3 minutes", toggle("Save memory", s.ecoRamMode !== false, send("toggle_eco_ram_mode")))),
      group("Import", null,
        row("Bookmarks and history", "Copies them from another browser on this computer", ...importButtons),
        row("Passwords", "Reads the file that Chrome makes when you export passwords", button("Open Passwords", () => openPanel("passwords")))),
      group("Advanced", null,
        row("User agent", "The name that new tabs give to websites. Leave empty for the default.", agent, button("Save", saveAgent))),
    );
    PANELS.settings.live(appState);
    notifySites.forEach((list, jar) => window.onNotificationSites(jar, list));
    sendIpc({ type: "list_notification_sites" });
  },
};

const saveDownloadSettings = (change) => sendIpc({ type: "set_download_settings", settings: { ...appState.settings.downloads, ...change } });

const SPEED_LIMITS = [0, 128, 256, 512, 1024, 2048, 5120, 10240, 20480, 51200];

function downloadSettings() {
  const s = appState.settings;
  const d = s.downloads;
  const pick = (label, name, values, text = String) => choice(label, [...new Set([...values, d[name]])].sort((a, b) => a - b).map((n) => [n, text(n)]), d[name], (value) => saveDownloadSettings({ [name]: Number(value) }));
  const flip = (label, name) => toggle(label, d[name], () => saveDownloadSettings({ [name]: !d[name] }));
  const types = textBox("File types", { keep: "download-types", value: d.types.join(" "), rows: 3 });
  const sites = field("example.com, files.example.org", { keep: "download-sites", value: d.skippedSites.join(", "), "aria-label": "Websites to leave out", onEnter: () => saveSites() });
  const saveSites = () => { forgetTyped("download-sites"); saveDownloadSettings({ skippedSites: [sites.value] }); };
  const saveTypes = () => { forgetTyped("download-types"); saveDownloadSettings({ types: [types.value] }); };
  const takesOver = appState.downloadCapture;
  return group("Downloads", null,
    row("Download folder", s.downloadDir || "Your system's Downloads folder",
      s.downloadDir && button("Reset", () => sendIpc({ type: "reset_download_dir" })),
      button("Change", () => sendIpc({ type: "pick_download_dir" }))),
    row("Sort into folders", "Puts videos, music, images, documents, archives and programs into folders of their own", flip("Sort into folders", "kindFolders")),
    row("Connections for each file", "More can be faster. Some websites allow only a few.", pick("Connections for each file", "connections", [1, 2, 4, 6, 8, 12, 16])),
    row("Files at the same time", "The others wait in the queue", pick("Files at the same time", "atOnce", [1, 2, 3, 4, 5, 6, 8, 10])),
    row("Speed limit", "For all downloads together", pick("Speed limit", "speedLimit", SPEED_LIMITS, (kb) => kb ? formatBytes(kb * 1024).replace(".0 ", " ") + "/s" : "No limit")),
    row("Tell me when a download is over", "Shows a notification while Zivar is in the background", flip("Tell me when a download is over", "notify")),
    row("Download button on videos", "Shows a button on the videos of a page. Tabs that you open from now on follow this.", flip("Download button on videos", "videoButton")),
    takesOver && row("Fast downloads from websites", "Takes over the file types below, so they use several connections and can be paused", flip("Fast downloads from websites", "capture")),
    takesOver && d.capture && row("Ask before each download", "Shows the name, the size and the website first", flip("Ask before each download", "ask")),
    takesOver && d.capture && stack("File types", "Other files download in the usual way. A star stands for the rest of a name, as in R0*.", types, line(button("Save", saveTypes))),
    takesOver && d.capture && row("Websites to leave out", "Their files always download in the usual way", sites, button("Save", saveSites)));
}

const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const NETWORK_KINDS = { wifi: "Wi-Fi", mobile: "Mobile network", ethernet: "Cable", other: "Another kind" };
// The networks of this computer, once Zivar has looked.
let networkList = null;

window.onNetworks = function (list) {
  networkList = list;
  if (isDrawerOpen && currentPanel === "settings") renderDrawer();
};

function downloadTimes() {
  const d = appState.settings.downloads;
  const flip = (label, name) => toggle(label, d[name], () => saveDownloadSettings({ [name]: !d[name] }));
  const saveSchedule = (change) => saveDownloadSettings({ schedule: { ...d.schedule, ...change } });
  // It is saved when the person is done with it, because saving draws the page again.
  const time = (name, label) => {
    const box = h("input.ua-input.time-box", { type: "time", value: d.schedule[name], "aria-label": label });
    box.onblur = () => { if (box.value && box.value !== d.schedule[name]) saveSchedule({ [name]: box.value }); };
    box.onkeydown = (e) => { if (e.key === "Enter") box.blur(); };
    return box;
  };
  const days = h("div.day-picks", { role: "group", "aria-label": "Days" }, DAYS.map((name, day) => {
    const isOn = d.schedule.days.includes(day);
    return h("button.pill-btn", { "aria-pressed": String(isOn), disabled: isOn && d.schedule.days.length === 1, onclick: () => saveSchedule({ days: isOn ? d.schedule.days.filter((other) => other !== day) : [...d.schedule.days, day] }) }, name);
  }));
  const isNextDay = d.schedule.to <= d.schedule.from;
  // These need what only Windows offers so far.
  const onWindows = appState.downloadCapture;
  if (appState.networksSupported && d.allNetworks && !networkList) sendIpc({ type: "list_networks" });
  return group("When and how downloads run", null,
    row("Schedule", "Downloads run only at the times that you choose. The others wait in the queue.", toggle("Schedule", d.schedule.on, () => saveSchedule({ on: !d.schedule.on }))),
    d.schedule.on && stack(null, null,
      line("From", time("from", "From"), "to", time("to", "To"), h("span.list-sub", null, isNextDay ? "on the next day" : "")),
      days),
    onWindows && row("Go on after the window is closed", "Zivar then stays beside the clock until all downloads are over", flip("Go on after the window is closed", "keepGoing")),
    onWindows && row("Offer to download copied links", "Asks when you copy a link to a file of the types above or to a YouTube video, in any program", flip("Offer to download copied links", "clipboard")),
    appState.networksSupported && row("Use all networks", "Gets one file through several networks at once, such as cable and Wi-Fi. It helps when each has its own internet, and goes around a VPN.", flip("Use all networks", "allNetworks")),
    appState.networksSupported && d.allNetworks && networkPicks(d));
}

function networkPicks(d) {
  if (!networkList) return stack(null, null, h("p.set-note", null, "Looking for networks…"));
  if (!networkList.length) return stack(null, null, h("p.set-note", null, "This computer has no network now."));
  const isUsed = (network) => d.networks.length ? d.networks.includes(network.name) : !network.isVirtual;
  const used = networkList.filter(isUsed);
  const boxes = networkList.map((network) => {
    const box = h("input", { type: "checkbox", checked: isUsed(network) });
    box.onchange = () => {
      const names = networkList.filter((other) => other === network ? box.checked : isUsed(other)).map((other) => other.name);
      saveDownloadSettings({ networks: names });
    };
    return h("label.check-row", null, box, h("span", null, network.name), h("span", null, network.isVirtual ? "Made by a program" : NETWORK_KINDS[network.kind]));
  });
  return stack(null, null, h("div.check-list", null, ...boxes), used.length < 2 && h("p.set-note", null, "With one network, downloads run as usual."));
}

// The DNS services that Zivar offers, by the addresses that src/connection.rs knows them by.
const DNS_SERVICES = [
  ["https://1.1.1.1/dns-query https://1.0.0.1/dns-query", "Cloudflare (1.1.1.1)"],
  ["https://8.8.8.8/dns-query https://8.8.4.4/dns-query", "Google (8.8.8.8)"],
  ["https://9.9.9.9/dns-query https://149.112.112.112/dns-query", "Quad9 (9.9.9.9)"],
  ["https://94.140.14.14/dns-query https://94.140.15.15/dns-query", "AdGuard (94.140.14.14)"],
];

// Which own server is being filled in, although nothing was saved yet.
const connectionDraft = { ownDns: false, ownProxy: false };

function connectionSettings() {
  if (!appState.connectionSupported) {
    return group("Network", null, row("DNS and proxy", "Zivar uses those of your system. Choosing others works only on Windows for now."));
  }
  const { dns, proxy, proxyServer } = appState.settings.connection;
  const draft = connectionDraft;
  const problem = (part) => h("p.set-note.set-error", { id: part + "-problem", role: "alert" });

  const isListed = !dns || DNS_SERVICES.some(([server]) => server === dns);
  const ownDns = draft.ownDns || !isListed;
  const server = field("1.1.1.1 or https://dns.example.com/dns-query", { id: "dns-server", keep: "dns-server", value: isListed ? "" : dns, "aria-label": "DNS server", onEnter: () => saveDns() });
  const saveServer = button("Save", () => saveDns(), "primary", { id: "dns-save" });
  const saveDns = () => {
    if (!server.value.trim()) return server.focus();
    // Zivar first asks the server something, which can take a few seconds.
    saveServer.disabled = true;
    saveServer.textContent = "Checking…";
    showConnectionProblem("dns", "");
    sendIpc({ type: "set_dns", server: server.value });
  };

  const ownProxy = draft.ownProxy || proxy === "server";
  const kind = choice("Kind of proxy", [["http", "HTTP"], ["socks5", "SOCKS5"]], proxyServer.kind, () => syncKind());
  const address = field("proxy.example.com:8080", { id: "proxy-address", keep: "proxy-address", value: proxyServer.address, "aria-label": "Address and port of the proxy", onEnter: () => saveProxy() });
  const username = field("Username, if it needs one", { keep: "proxy-username", value: proxyServer.username, onEnter: () => saveProxy() });
  const password = field(proxyServer.password ? "Password (saved)" : "Password", { type: "password", "aria-label": "Password for the proxy", onEnter: () => saveProxy() });
  const bypass = field("Websites without the proxy, such as *.example.com or 192.168.0.0/16", { keep: "proxy-bypass", value: proxyServer.bypass.replaceAll(";", ", "), "aria-label": "Websites without the proxy", onEnter: () => saveProxy() });
  const login = line(username, password);
  kind.dataset.keep = "proxy-kind";
  kind.addEventListener("input", () => syncKind());
  const syncKind = () => { login.hidden = kind.value === "socks5"; };
  syncKind();
  const saveProxy = () => {
    if (!address.value.trim()) return address.focus();
    const signsIn = kind.value === "http";
    sendIpc({
      type: "set_proxy_server", kind: kind.value, address: address.value, bypass: bypass.value,
      username: signsIn ? username.value : "",
      // An empty field keeps the saved password, which this page never gets to see.
      password: password.value || (username.value.trim() !== proxyServer.username ? "" : null),
    });
  };

  return group("Network", "Only for Zivar. Other programs on this computer keep their own.",
    ...[
      appState.connectionWaits && h("div.set-row.set-waits", { role: "status" },
        rowText("Restart Zivar to use the new network settings", "Your tabs open again, except incognito tabs."),
        h("div.set-controls", null, button("Restart browser", () => sendIpc({ type: "restart" }), "primary"))),
      row("DNS server", dns
        ? "Finds the addresses of websites. Lookups are encrypted and never go to the DNS server of Windows."
        : "Finds the addresses of websites. Zivar now asks the DNS server of Windows.",
        choice("DNS server", [["", "Same as system"], ...DNS_SERVICES, ["own", "Another server"]], ownDns ? "own" : dns, (picked) => {
          draft.ownDns = picked === "own";
          if (draft.ownDns) focusNext = "dns-server";
          else sendIpc({ type: "set_dns", server: picked });
          renderDrawer();
        })),
      ownDns && stack("Your DNS server", "It has to support DNS over HTTPS. Zivar tries it before it saves.",
        line(server, saveServer),
        problem("dns")),
      row("Proxy", {
        system: "Passes your connections on. Zivar now uses the proxy of Windows, if there is one.",
        direct: "Zivar connects directly, also when Windows has a proxy.",
        server: "All websites go through your proxy, which also finds their addresses. Voice and video calls can still connect directly.",
      }[proxy],
        choice("Proxy", [["system", "Same as system"], ["direct", "No proxy"], ["server", "Own proxy"]], ownProxy ? "server" : proxy, (mode) => {
          draft.ownProxy = mode === "server";
          if (draft.ownProxy && !proxyServer.address) focusNext = "proxy-address";
          sendIpc({ type: "set_proxy_mode", mode });
          renderDrawer();
        })),
      ownProxy && stack("Your proxy", null,
        line(kind, address),
        login,
        line(bypass, button("Save", saveProxy, "primary")),
        problem("proxy")),
    ].filter(Boolean));
}

function showConnectionProblem(part, text) {
  const note = document.getElementById(part + "-problem");
  if (note) note.textContent = text;
}

// Zivar saved a DNS server or proxy, or says why not. What was typed stays when it did not.
window.onConnectionSaved = function (part, error) {
  if (error) {
    const save = document.getElementById(part + "-save");
    if (save) {
      save.disabled = false;
      save.textContent = "Save";
    }
    showConnectionProblem(part, error);
    return;
  }
  // The settings now have the values, in the form that Zivar gave them.
  connectionDraft[part === "dns" ? "ownDns" : "ownProxy"] = false;
  forgetTyped(part, "settings");
  if (currentPanel === "settings") renderDrawer();
};

// Lists the websites that may send notifications. There is one list for every jar with an open
// tab: each workspace and each container keeps its own.
window.onNotificationSites = function (jar, sites) {
  notifySites.set(jar, sites);
  const list = document.getElementById("notif-sites");
  if (!list) return;
  list.querySelectorAll(".set-line").forEach((el) => { if (el.dataset.jar === (jar || "")) el.remove(); });
  const workspaces = appState.workspaces || [];
  const owner = workspaces.find((w) => w.jar === (jar || null));
  // The name of the only place would say nothing.
  const place = owner ? (workspaces.length > 1 ? owner.name : "") : jar;
  for (const site of sites) {
    const name = siteName(site.origin);
    const pick = choice(`Notifications from ${name}`, [["allow", "Allowed"], ["block", "Blocked"], ["ask", "Ask again"]], site.allowed ? "allow" : "block", (value) => {
      sendIpc({ type: "set_notification_site", origin: site.origin, container: jar || null, allowed: value === "ask" ? null : value === "allow" });
    });
    const el = line(h("span.grow", null, name, place && h("span.list-sub", null, ` in ${place}`)), pick);
    el.dataset.jar = jar || "";
    list.append(el);
  }
  list.hidden = !list.querySelector(".set-line");
};

// ---- Bookmarks ----
function openRow(url) {
  return { onOpen: () => sendIpc({ type: "navigate", url }), onOpenNew: () => sendIpc({ type: "new_tab", url }) };
}

const matches = (query, ...texts) => texts.join(" ").toLowerCase().includes(query);

PANELS.bookmarks = {
  title: "Bookmarks",
  icon: ICONS.star,
  search: "Search bookmarks",
  count: (s) => s.bookmarks.length,
  uses: (s) => s.bookmarks,
  render(body, query) {
    const found = appState.bookmarks.filter((b) => matches(query, b.title, b.url));
    if (!found.length) {
      body.append(query ? empty("No bookmark matches", "Try another word, or part of the address.") : empty("No bookmarks yet", "Select the star in the address bar to keep a page here."));
      return;
    }
    body.append(group(null, null, ...found.map((b) =>
      item({ lead: siteIcon(b.url), title: b.title || b.url, sub: b.url, hint: b.url, ...openRow(b.url) },
        iconButton(PAGE_ICONS.remove, "Remove bookmark", () => sendIpc({ type: "remove_bookmark", url: b.url }))))));
  },
};

// ---- History ----
PANELS.history = {
  title: "History",
  icon: ICONS.clock,
  search: "Search history",
  uses(s) {
    const newest = s.history[0];
    return [s.history.length, newest && [newest.url, newest.timestamp, newest.title]];
  },
  actions: () => appState.history.length ? [sureButton(null, "Clear history", "Clear all", () => sendIpc({ type: "clear_history" }))] : [],
  render(body, query) {
    const found = appState.history.filter((entry) => matches(query, entry.title, entry.url));
    if (!found.length) {
      body.append(query ? empty("No page matches", "Try another word, or part of the address.") : empty("No history yet", "Pages that you visit appear here. Incognito tabs never do."));
      return;
    }
    const days = new Map();
    for (const entry of found.slice(0, 200)) {
      const when = new Date(entry.timestamp * 1000);
      const day = when.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" });
      if (!days.has(day)) days.set(day, []);
      days.get(day).push(item({
        lead: h("span.lead-pair", null, h("time", null, when.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })), siteIcon(entry.url)),
        title: entry.title || entry.url, sub: entry.url, hint: entry.url, ...openRow(entry.url),
      }, iconButton(PAGE_ICONS.remove, "Remove from history", () => sendIpc({ type: "delete_history_entry", url: entry.url, timestamp: entry.timestamp }))));
    }
    for (const [day, rows] of days) body.append(group(day, null, ...rows));
    if (found.length > 200) body.append(h("p.set-note", null, "Only the newest 200 are listed. Search to find older ones."));
  },
};

// ---- Downloads ----
const KIND_NAMES = { video: "Videos", audio: "Music", image: "Images", document: "Documents", archive: "Archives", program: "Programs", other: "Other" };
const KIND_ICONS = {
  video: '<rect x="3.5" y="5.5" width="17" height="13" rx="2"/><path d="m10.5 9.5 4 2.5-4 2.5z"/>',
  audio: '<path d="M9 17.5V6l10-2v11.5"/><circle cx="6.5" cy="17.5" r="2.5"/><circle cx="16.5" cy="15.5" r="2.5"/>',
  image: '<rect x="3.5" y="5" width="17" height="14" rx="2"/><circle cx="9" cy="10" r="1.5"/><path d="m4 17 5-4 3.5 3 3-2.5 4.5 4"/>',
  document: '<path d="M6 3h8l5 5v13H6zM14 3v5h5M9 13h7M9 16.5h5"/>',
  archive: '<path d="M4 4.5h16v4H4zM5.5 8.5v11h13v-11M10 12h4"/>',
  program: '<rect x="3.5" y="5" width="17" height="14" rx="2"/><path d="M3.5 9h17M6.5 7v.01M9 7v.01"/>',
  other: PAGE_ICONS.file,
};
const isUnfinished = (d) => ["active", "queued", "paused"].includes(d.state);

const downloadsView = {
  // Whether the form for new links is open, and whether Zivar is reading them.
  isAdding: false,
  // The download that shows its details.
  open: null,
};

const AFTER_DOWNLOADS = [["nothing", "Do nothing"], ["quit", "Close Zivar"], ["sleep", "Sleep"], ["shut_down", "Shut down the computer"]];
const isBusyDownload = (d) => d.state === "active" && !d.needsConfirm || d.state === "queued";

PANELS.downloads = {
  title: "Downloads",
  icon: PAGE_ICONS.downloads,
  search: "Search downloads",
  sections: [["all", "All"], ["unfinished", "Unfinished"], ["done", "Finished"], ...Object.entries(KIND_NAMES)],
  count: (s) => s.downloads.filter((d) => d.state === "active" || d.state === "queued").length,
  uses: (s) => [s.downloads.map(({ received, ...rest }) => rest), s.downloadQueue, s.downloadsWait, s.afterDownloads, s.settings.downloads.schedule],
  live: (s) => s.downloads.forEach((d) => showDownloadProgress(d)),
  actions() {
    const own = appState.downloads.filter((d) => d.own);
    return [
      own.some((d) => d.state === "active" || d.state === "queued") && button("Pause all", () => sendIpc({ type: "pause_downloads" })),
      own.some((d) => d.state === "paused") && button("Resume all", () => sendIpc({ type: "resume_downloads" })),
      appState.downloads.some((d) => !isUnfinished(d) && d.state !== "asking") && button("Clear list", () => sendIpc({ type: "clear_downloads" }), "", { title: "Finished files stay on your computer" }),
      button("Get files from a website", () => {
        grabView.isOpen = !grabView.isOpen;
        if (grabView.isOpen) {
          const site = appState.tabs.find((t) => t.id === appState.pageTabId);
          if (!grabView.links.length && site && /^https?:/.test(site.url)) grabView.address = site.url;
          focusNext = "grab-address";
        }
        renderDrawer();
      }, "", { "aria-expanded": String(grabView.isOpen) }),
      button("Add links", () => {
        downloadsView.isAdding = !downloadsView.isAdding;
        if (downloadsView.isAdding) focusNext = "download-links";
        renderDrawer();
      }, "primary", { "aria-expanded": String(downloadsView.isAdding) }),
    ].filter(Boolean);
  },
  render(body, query, section) {
    if (downloadsView.isAdding) body.append(addDownloadsForm());
    if (grabView.isOpen) body.append(grabForm());
    const { afterDownloads, downloads, downloadsWait } = appState;
    if (afterDownloads !== "nothing" || downloads.some(isBusyDownload)) {
      body.append(group(null, null, row("When all downloads are over", "Only this time. You get a minute to stop it.",
        choice("When all downloads are over", AFTER_DOWNLOADS, afterDownloads, (action) => sendIpc({ type: "set_after_downloads", action })))));
    }
    const listed = appState.downloads.filter((d) => d.state !== "asking");
    if (!listed.length) {
      body.append(empty("No downloads yet", "Files that you download appear here. With Add links you can also paste addresses."));
      return;
    }
    const isShown = (d) => section === "all" || (section === "unfinished" ? isUnfinished(d) : section === "done" ? d.state === "done" : d.kind === section);
    const found = listed.filter((d) => isShown(d) && matches(query, d.filename + " " + d.url));
    if (!found.length) {
      body.append(empty(query ? "No downloads found" : "Nothing here", query ? "Try another word." : "No download in the list belongs here."));
      return;
    }
    // The queue shows who is next, so its order counts more than when they were added.
    const turn = (d) => d.state === "queued" ? appState.downloadQueue.indexOf(d.id) : -1;
    const waiting = found.filter((d) => turn(d) >= 0).sort((a, b) => turn(a) - turn(b));
    const others = found.filter((d) => turn(d) < 0);
    if (waiting.length) {
      const running = others.filter((d) => d.state === "active");
      if (running.length) body.append(group("Now", null, ...running.map(downloadRow)));
      body.append(group("Waiting", downloadsWait ? `By your schedule, downloads start at ${appState.settings.downloads.schedule.from}.` : null, ...waiting.map(downloadRow)));
      const rest = others.filter((d) => d.state !== "active");
      if (rest.length) body.append(group("Earlier", null, ...rest.map(downloadRow)));
    } else {
      body.append(group(null, null, ...others.map(downloadRow)));
    }
  },
};

function addDownloadsForm() {
  const links = textBox("https://example.com/file.zip", { id: "download-links", keep: "download-links", rows: 4, "aria-label": "Links" });
  const problem = h("p.set-note.set-error", { id: "download-links-problem", role: "alert" });
  const add = (now) => () => {
    problem.textContent = "";
    sendIpc({ type: "add_downloads", links: links.value, now });
  };
  links.onkeydown = (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); add(true)(); } };
  return group("Add links", null, stack(null, null,
    links,
    h("p.set-note", null, "One link on each line. For numbered files, write the numbers like this: https://example.com/photo-[001-120].jpg"),
    problem,
    line(button("Download", add(true), "primary"), button("Add for later", add(false)), button("Cancel", () => { downloadsView.isAdding = false; renderDrawer(); }))));
}

// Zivar read the links. `problem` is empty when all of them are fine.
window.onDownloadsAdded = function (problem) {
  if (!problem) {
    forgetTyped("download-links");
    const links = document.getElementById("download-links");
    if (links) links.value = "";
    downloadsView.isAdding = false;
    if (isDrawerOpen && currentPanel === "downloads") renderDrawer();
    return;
  }
  const el = document.getElementById("download-links-problem");
  if (el) el.textContent = problem;
};

// ---- Files from a website ----
const grabView = {
  isOpen: false,
  // What to search, kept here because the page is drawn anew when a download changes.
  address: "",
  depth: 1,
  types: "",
  isRunning: false,
  pages: 0,
  left: 0,
  problem: "",
  links: [],
  // The files that are ticked, by their place in the list, and the kind that is shown.
  picked: new Set(),
  kind: "all",
};

function grabForm() {
  const v = grabView;
  const address = field("https://example.com/files", { id: "grab-address", "aria-label": "Address of the website", keep: "grab-address", value: v.address, oninput: (e) => { v.address = e.target.value; }, onEnter: () => search() });
  const types = field("All kinds of files, or for example: video, pdf, zip", { "aria-label": "Which files", keep: "grab-types", value: v.types, oninput: (e) => { v.types = e.target.value; }, onEnter: () => search() });
  const search = () => {
    if (!address.value.trim()) return address.focus();
    Object.assign(v, { address: address.value, types: types.value, isRunning: true, pages: 0, left: 0, problem: "", links: [], picked: new Set(), kind: "all" });
    sendIpc({ type: "grab_site", order: { address: v.address, depth: Number(v.depth), types: v.types } });
    renderDrawer();
  };
  const close = () => {
    if (v.isRunning) sendIpc({ type: "stop_grab" });
    v.isOpen = false;
    renderDrawer();
  };
  const results = h("div.grab-results", { id: "grab-results" });
  drawGrabResults(results);
  return group("Get files from a website", "Zivar reads the pages of a website and lists the files that they link to.", stack(null, null,
    line(address, choice("How far to look", [[0, "Only this page"], [1, "1 click further"], [2, "2 clicks further"], [3, "3 clicks further"]], v.depth, (depth) => { v.depth = depth; })),
    line(types, v.isRunning ? button("Stop", () => sendIpc({ type: "stop_grab" })) : button("Search", search, "primary"), button("Close", close)),
    results));
}

function drawGrabResults(box) {
  const v = grabView;
  const scrolled = box.querySelector(".check-list")?.scrollTop || 0;
  const status = v.problem || (v.isRunning
    ? `Reading page ${v.pages + 1}${v.left > 1 ? ` of at least ${v.pages + v.left}` : ""}. ${plural(v.links.length, "file")} so far.`
    : v.pages ? v.links.length ? `${plural(v.links.length, "file")} on ${plural(v.pages, "page")}.` : `No files on ${plural(v.pages, "page")}. Files that a page only loads with a script cannot be found.` : "");
  const parts = [status && h("p.set-note" + (v.problem ? ".set-error" : ""), { role: "status" }, status)];
  if (v.links.length) {
    const kinds = [...new Set(v.links.map((link) => link.kind))];
    const shown = v.links.map((link, at) => [link, at]).filter(([link]) => v.kind === "all" || link.kind === v.kind);
    const picked = shown.filter(([, at]) => v.picked.has(at)).map(([, at]) => at);
    const redraw = () => drawGrabResults(box);
    const all = h("input", { type: "checkbox", checked: picked.length === shown.length });
    all.indeterminate = picked.length > 0 && picked.length < shown.length;
    all.onchange = () => { for (const [, at] of shown) all.checked ? v.picked.add(at) : v.picked.delete(at); redraw(); };
    const add = (now) => () => {
      sendIpc({ type: "add_grabbed", picked, now });
      for (const at of picked) v.picked.delete(at);
      redraw();
    };
    parts.push(
      line(h("label.check-row", null, all, h("span", null, "Select all")), h("span.grow"),
        kinds.length > 1 && choice("Kind", [["all", "All kinds"], ...kinds.map((kind) => [kind, KIND_NAMES[kind]])], v.kind, (kind) => { v.kind = kind; redraw(); })),
      h("div.check-list", null, ...shown.map(([link, at]) => {
        const tick = h("input", { type: "checkbox", checked: v.picked.has(at) });
        tick.onchange = () => { tick.checked ? v.picked.add(at) : v.picked.delete(at); redraw(); };
        return h("label.check-row", { title: link.address }, tick, h("span", null, link.name), h("span", null, link.size ? formatBytes(link.size) : hostOf(link.address)));
      })),
      line(button(picked.length ? `Download ${plural(picked.length, "file")}` : "Download", add(true), "primary", { disabled: !picked.length }), button("Add for later", add(false), "", { disabled: !picked.length })));
  }
  const focused = [...box.querySelectorAll("input, button, select")].indexOf(document.activeElement);
  box.replaceChildren(...parts.filter(Boolean));
  const list = box.querySelector(".check-list");
  if (list) list.scrollTop = scrolled;
  if (focused >= 0) box.querySelectorAll("input, button, select")[focused]?.focus({ preventScroll: true });
}

let grabTimer = 0;
function showGrab() {
  // Pages can come quickly one after the other.
  grabTimer = grabTimer || setTimeout(() => {
    grabTimer = 0;
    const box = isDrawerOpen && currentPanel === "downloads" && document.getElementById("grab-results");
    if (box) drawGrabResults(box);
  }, 150);
}

window.onGrabStep = function ({ pages, left, links }) {
  const v = grabView;
  Object.assign(v, { pages, left });
  for (const link of links) {
    v.picked.add(v.links.length);
    v.links.push(link);
  }
  showGrab();
};

// `problem` is null when the search went well, also when the person stopped it.
window.onGrabDone = function (problem) {
  Object.assign(grabView, { isRunning: false, problem: problem && !grabView.pages ? problem : "" });
  if (isDrawerOpen && currentPanel === "downloads") renderDrawer();
};

function downloadRow(d) {
  const act = (type, more) => () => sendIpc({ type, id: d.id, ...more });
  const done = d.state === "done";
  const isOpen = downloadsView.open === d.id;
  const showDetails = () => { downloadsView.open = isOpen ? null : d.id; renderDrawer(); };
  const canStart = /^https?:/.test(d.url);
  const cancel = iconButton(PAGE_ICONS.stop, "Cancel", act("cancel_download"));
  const remove = iconButton(PAGE_ICONS.remove, "Remove from the list", act("remove_download"));
  const controls = d.needsConfirm ? [button("Discard", act("cancel_download")), button("Keep", act("keep_download"))]
    : d.state === "active" ? [d.own && iconButton(PAGE_ICONS.pause, "Pause", act("pause_download")), cancel]
    : d.state === "queued" ? [
      appState.downloadsWait && button("Start now", act("start_download")),
      iconButton(PAGE_ICONS.up, "Move up", act("move_download", { places: -1 })),
      iconButton(PAGE_ICONS.down, "Move down", act("move_download", { places: 1 })),
      iconButton(PAGE_ICONS.pause, "Pause", act("pause_download")), cancel]
    : d.state === "paused" ? [iconButton(PAGE_ICONS.play, "Resume", act("resume_download")), cancel]
    : done ? [iconButton(PAGE_ICONS.folder, "Show in folder", act("show_download")), remove]
    : [canStart && iconButton(PAGE_ICONS.retry, d.own ? "Try again" : "Download again", act("resume_download")), remove];
  const details = iconButton(isOpen ? PAGE_ICONS.up : PAGE_ICONS.down, isOpen ? "Hide details" : "Details", showDetails);
  details.setAttribute("aria-expanded", String(isOpen));
  if (d.state === "queued") details.firstChild.innerHTML = icon(ICONS.info, 16);
  const el = item({ lead: h("span.lead", null, iconEl(KIND_ICONS[d.kind] || PAGE_ICONS.file)), title: d.filename, sub: " ", hint: d.path || d.url, onOpen: done ? act("open_download") : showDetails }, ...controls.filter(Boolean), details);
  el.dataset.download = d.id;
  el.querySelector(".set-text").append(h("progress", { "aria-label": "Progress of " + d.filename }));
  updateDownloadRow(el, d);
  return isOpen ? h("div.download-open", null, el, downloadDetails(d, act)) : el;
}

function downloadDetails(d, act) {
  const fact = (name, value, ...more) => value && h("div.download-fact", null, h("dt", null, name), h("dd", null, value, ...more));
  const facts = h("dl.download-facts", null,
    fact("Address", d.url, " ", iconButton(PAGE_ICONS.copy, "Copy the address", () => copyText(d.url, "Address copied"))),
    fact("Website", hostOf(d.page) || hostOf(d.url)),
    fact("Saved as", d.path),
    fact("Kind", KIND_NAMES[d.kind]),
    fact("Size", d.total ? formatBytes(d.total) : isUnfinished(d) && "Not known yet"),
    fact("Networks", d.state === "active" && (downloadPace.get(d.id)?.networks || []).join(", ")),
    fact("Added", d.added ? new Date(d.added * 1000).toLocaleString() : ""),
    d.own && d.total ? fact("After a pause", d.resumable ? "Goes on where it stopped" : "Starts over, because the website sends this file only as a whole") : null);
  const parts = [facts];
  if (d.own && !d.video && (d.state === "failed" || d.state === "paused")) {
    const link = field("https://", { keep: "download-link-" + d.id, "aria-label": "New link", onEnter: () => change() });
    const change = () => {
      if (!link.value.trim()) return link.focus();
      const url = link.value;
      forgetTyped("download-link-" + d.id);
      link.value = "";
      sendIpc({ type: "change_download_link", id: d.id, url });
    };
    parts.push(rowText("The link no longer works?", d.awaitsLink
      ? "Open the website and click its download link now. Zivar goes on with this download when the file has the same size."
      : "Zivar can go on with a new link to the same file. Paste it here, or click it on the website."),
      line(link, button("Use this link", change),
        appState.downloadCapture && d.total > 0 && button(d.awaitsLink ? "Stop waiting" : "Wait for a click", act("await_download_link", { awaits: !d.awaitsLink }))));
  }
  if (d.state === "done") {
    const expected = field("Paste the checksum from the website", { keep: "download-sum-" + d.id, oninput: () => compare() });
    const verdict = h("p.set-note", { role: "status" });
    const LENGTHS = { MD5: 32, "SHA-1": 40, "SHA-256": 64 };
    const compare = () => {
      const wanted = expected.value.trim().toLowerCase();
      const [method, sum] = d.sum || [];
      const isWrong = !!sum && wanted.length === LENGTHS[method] && wanted !== sum;
      verdict.classList.toggle("set-error", isWrong);
      verdict.textContent = !sum ? "" : wanted === sum ? `The file is right. Its ${method} matches.`
        : isWrong ? `This is not the file that the website describes. Its ${method} is ${sum}` : `${method}: ${sum}`;
    };
    parts.push(rowText("Check the file", "Compares it with the MD5, SHA-1 or SHA-256 that a website shows"),
      line(expected, button("Check", () => sendIpc({ type: "check_download", id: d.id, like: expected.value.trim() }))), verdict);
    compare();
  }
  return h("div.download-details", null, ...parts);
}

// ---- Passwords ----
PANELS.passwords = {
  title: "Passwords",
  sub: "Encrypted on this computer with your master password",
  icon: ICONS.lock,
  count: (s) => s.vaultUnlocked ? s.vaultEntries.length : 0,
  uses: (s) => [s.vaultUnlocked, s.vaultExists, s.vaultEntries, s.vaultStaysOpen, s.neverSave, s.settings.offerPasswords, s.settings.fillPasswords, s.passkeys, s.settings.virtualPasskeyEnabled, s.pageTabId],
  actions: () => appState.vaultUnlocked ? [button("Lock", () => sendIpc({ type: "lock_vault" }))] : [],
  render(body) {
    const unlocked = appState.vaultUnlocked;
    body.append(unlocked ? savedPasswords() : lockedVault(), passwordSettings(), passkeyList(), group("Import from Chrome", null,
      row("Passwords from Chrome", "In Chrome, open chrome://password-manager/settings, choose Export passwords and download the file. Then choose it here. The file is not encrypted, so delete it afterwards.",
        button("Choose file", choosePasswordFile, "", { disabled: !unlocked, title: unlocked ? undefined : "Open the vault first" }))));
  },
};

function lockedVault() {
  const exists = appState.vaultExists;
  const master = field("Master password", { type: "password", id: "vault-master", onEnter: () => unlock() });
  const unlock = () => { if (master.value) sendIpc({ type: "unlock_vault", master: master.value }); };
  return group("Saved passwords", null, row(
    exists ? "Locked" : "Choose a master password",
    exists ? "Enter your master password to see and use your passwords" : "It protects everything you save here. Nobody can recover it, so choose one you will remember.",
    master, button(exists ? "Unlock" : "Create vault", unlock, "primary")));
}

function passwordSettings() {
  const { settings: s, neverSave, vaultUnlocked, vaultStaysOpen, vaultCanStayOpen } = appState;
  const change = (offer, fill) => sendIpc({ type: "set_password_settings", offer, fill });
  const { offerPasswords: offers, fillPasswords: fills } = s;
  return group("On websites", null,
    row("Offer to save passwords", "Asks after you sign in to a website. Never in private tabs.", toggle("Offer to save passwords", offers, () => change(!offers, fills))),
    row("Fill in by itself", "Fills in your login when its page opens, if you have one login there and the connection is encrypted. Otherwise, click the field to pick one.", toggle("Fill in by itself", fills, () => change(offers, !fills))),
    vaultCanStayOpen && row("Keep passwords unlocked on this computer", vaultUnlocked || vaultStaysOpen
      ? "Zivar then opens them without your master password. Everybody who uses your Windows account can see them. “Lock” turns this off."
      : "Unlock your passwords first",
      toggle("Keep passwords unlocked on this computer", vaultStaysOpen, () => vaultUnlocked || vaultStaysOpen ? sendIpc({ type: "set_vault_stay", stay: !vaultStaysOpen }) : window.onToast("Unlock your passwords first"))),
    ...neverSave.map((host) => item({ lead: siteIcon("https://" + host), title: host, sub: "Zivar does not offer to save passwords here" },
      button("Ask again", () => sendIpc({ type: "allow_saving", host })))));
}

function savedPasswords() {
  const site = appState.tabs.find((t) => t.id === appState.pageTabId);
  const host = site ? hostOf(site.url) : "";
  const domain = field("Website", { keep: "domain", value: host });
  const user = field("Username or email", { keep: "user" });
  const pass = field("Password", { type: "password", onEnter: () => save() });
  const save = () => {
    const entry = { domain: domain.value.trim(), username: user.value.trim(), password: pass.value };
    if (!entry.domain || !entry.username || !entry.password) {
      window.onToast("Fill in the website, username and password");
      return;
    }
    domain.value = user.value = pass.value = "";
    sendIpc({ type: "add_vault_entry", ...entry });
  };
  const rows = appState.vaultEntries.map((entry) => item(
    { lead: siteIcon("https://" + entry.domain.replace(/^https?:\/\//, "")), title: entry.domain, sub: entry.username },
    button("Fill in", () => sendIpc({ type: "autofill_vault", id: entry.id }), "", { disabled: !host, title: host ? "Fills it in on " + host : "Open the website in a tab first" }),
    iconButton(PAGE_ICONS.copy, "Copy password", () => copyText(entry.password, "Password copied")),
    sureButton(PAGE_ICONS.remove, "Delete password", "Delete", () => sendIpc({ type: "delete_vault_entry", id: entry.id }))));
  return group("Saved passwords", null,
    ...(rows.length ? rows : [empty("No passwords yet", "Add one below, or import them from Chrome.")]),
    stack("Add a password", null, line(domain, user, pass, button("Save", save, "primary"))));
}

// ---- Details for forms ----
// The kinds that src/fill.rs knows, in the order in which people fill them in.
const PROFILE_FIELDS = [
  ["name", "Full name"], ["email", "Email"], ["phone", "Phone"], ["company", "Company"], ["street", "Street and number"],
  ["village", "Village (kelurahan)"], ["district", "District (kecamatan)"], ["city", "City or regency"], ["province", "Province or state"],
  ["postal", "Postal code"], ["country", "Country"],
];
let editedProfile = null;

// Two lines that tell a profile from others: `[title, sub]`. `kinds` leaves out what a form has no field for.
function profileLines(profile, kinds = PROFILE_FIELDS.map(([kind]) => kind)) {
  const values = profile.values;
  const shown = PROFILE_FIELDS.map(([kind]) => kind).filter((kind) => values[kind] && kinds.includes(kind));
  const title = values.name || values.company || values[shown[0]] || "";
  return [title, shown.map((kind) => values[kind]).filter((value) => value !== title).join(", ")];
}

PANELS.forms = {
  title: "Form details",
  sub: "Your name, address and other details, to fill in forms with one click",
  icon: PAGE_ICONS.person,
  count: (s) => s.profiles.length,
  uses: (s) => [s.profiles],
  render(body) {
    const { profiles } = appState;
    const edited = profiles.find((p) => p.id === editedProfile);
    const rows = profiles.map((profile) => {
      const [title, sub] = profileLines(profile);
      return item({ lead: h("span.lead", null, iconEl(PAGE_ICONS.person)), title, sub },
        iconButton(PAGE_ICONS.edit, "Change", () => { editedProfile = profile.id; forgetTyped("profile-"); focusNext = "profile-name"; renderDrawer(); }),
        sureButton(PAGE_ICONS.remove, "Delete details", "Delete", () => sendIpc({ type: "save_profile", profile: { id: profile.id, values: {} } })));
    });
    const inputs = PROFILE_FIELDS.map(([kind, label]) => [kind, field(label, { id: "profile-" + kind, keep: "profile-" + kind, value: edited ? edited.values[kind] || "" : "", onEnter: () => save() })]);
    const done = () => { editedProfile = null; forgetTyped("profile-"); };
    const save = () => {
      const values = Object.fromEntries(inputs.map(([kind, input]) => [kind, input.value.trim()]));
      if (!Object.values(values).some(Boolean)) return inputs[0][1].focus();
      const id = edited ? edited.id : 0;
      done();
      for (const [, input] of inputs) input.value = "";
      sendIpc({ type: "save_profile", profile: { id, values } });
    };
    body.append(
      group("Saved details", "Click a field of a form, such as the name or the address, and pick one of these. A website gets only what its form asks for, and only after you pick.",
        ...(rows.length ? rows : [empty("No details yet", "Add yours below.")])),
      group(edited ? "Change details" : "Add details", null, stack(null, null,
        h("div.profile-fields", null, inputs.map(([, input]) => input)),
        line(button("Save", save, "primary"), edited && button("Cancel", () => { done(); renderDrawer(); })))),
      group(null, null, row("Where they are kept", "Only on this computer. They are not encrypted, so do not put passwords, PINs or card numbers here.")));
  },
};

function passkeyList() {
  const local = !!appState.settings.virtualPasskeyEnabled;
  return group("Passkeys", null,
    row("Keep passkeys in Zivar", local ? "Zivar makes and stores new passkeys on this computer" : "Your system handles them, for example with Windows Hello or a security key",
      toggle("Keep passkeys in Zivar", local, () => sendIpc({ type: "toggle_virtual_passkey" }))),
    ...appState.passkeys.map((key) => item(
      { lead: h("span.lead", null, iconEl(PAGE_ICONS.key)), title: key.rpId, sub: `${key.userName}, used ${plural(key.signCount, "time")}` },
      sureButton(PAGE_ICONS.remove, "Delete passkey", "Delete", () => sendIpc({ type: "delete_passkey", id: key.id })))));
}

function choosePasswordFile() {
  const input = h("input", { type: "file", accept: ".csv" });
  input.addEventListener("change", async () => {
    const file = input.files[0];
    if (!file) return;
    if (file.size > 5000000) window.onToast("That file is too large to be a password export");
    else sendIpc({ type: "import_passwords", csv: await file.text() });
  });
  input.click();
}

// ---- Workspaces ----
const WORKSPACE_COLORS = ["#33b5e5", "#3fb97a", "#9b7bea", "#e8914a", "#e0679b", "#2fb3a6", "#e05a5a", "#7f8fa3"];
let editedWorkspace = null;

// The first letter of a workspace on its color.
function workspaceBadge(workspace) {
  return h("span.ws-badge", { style: `--ws: ${workspace.color}`, "aria-hidden": "true" }, [...workspace.name.trim()][0]?.toUpperCase() || "");
}

const tabsIn = (name) => appState.tabs.filter((t) => t.workspace === name).length;

PANELS.workspaces = {
  title: "Workspaces",
  sub: "Each workspace has its own tabs and its own sign-ins, so you can use one website with a different account in each",
  icon: PAGE_ICONS.workspaces,
  divider: true,
  uses: (s) => [s.workspaces, s.activeWorkspace, s.tabs.map((t) => t.workspace)],
  render(body) {
    const add = field("Name, such as Work or a client", { keep: "name", id: "ws-name", "aria-label": "Name of the new workspace", maxlength: "40", onEnter: () => create() });
    const create = () => {
      const name = add.value.trim();
      if (!name) return add.focus();
      if (!appState.workspaces.some((w) => w.name === name)) add.value = "";
      sendIpc({ type: "add_workspace", name });
    };
    body.append(
      group(null, null, ...appState.workspaces.map(workspaceRow)),
      group("New workspace", null, stack(null, null, line(add, button("Create", create, "primary")))),
      group("What is separate and what is shared", null,
        row("Separate in each workspace", "Tabs, tab groups, sign-ins, cookies and the other data of websites"),
        row("Shared by all workspaces", "Bookmarks, history, saved passwords, downloads and settings"),
        row("Containers", "A tab in a container uses the sign-ins of that container in every workspace"),
        row("Moving a tab", "A tab that you move to another workspace loads again with the sign-ins of that workspace")),
    );
  },
};

function workspaceRow(workspace) {
  if (editedWorkspace === workspace.name) return workspaceForm(workspace);
  const active = workspace.name === appState.activeWorkspace;
  const tabs = tabsIn(workspace.name);
  const state = [plural(tabs, "tab"), !workspace.jar && "main workspace"].filter(Boolean).join(", ");
  return item({ lead: workspaceBadge(workspace), title: workspace.name, sub: state },
    active ? h("span.set-state", null, iconEl(PAGE_ICONS.check, 16), "In use") : button("Switch", () => sendIpc({ type: "switch_workspace", name: workspace.name })),
    iconButton(PAGE_ICONS.edit, "Change name and color", () => { editedWorkspace = workspace.name; renderDrawer(); }),
    // The main workspace uses the browser's own profile, which has to stay.
    workspace.jar && sureButton(PAGE_ICONS.remove, "Delete workspace", tabs ? `Close ${plural(tabs, "tab")} and delete` : "Delete", () => sendIpc({ type: "delete_workspace", name: workspace.name })));
}

function workspaceForm(workspace) {
  let color = workspace.color;
  const name = field("Name", { value: workspace.name, maxlength: "40", onEnter: () => save() });
  const swatches = h("div.swatches", { role: "radiogroup", "aria-label": "Color" }, WORKSPACE_COLORS.map((c) =>
    h("button.swatch", { role: "radio", "aria-checked": String(c === color), "aria-label": "Color " + c, style: `--ws: ${c}`, onclick: (e) => {
      color = c;
      swatches.querySelectorAll(".swatch").forEach((s) => s.setAttribute("aria-checked", String(s === e.currentTarget)));
    } })));
  const close = () => { editedWorkspace = null; renderDrawer(); };
  const save = () => {
    const newName = name.value.trim();
    if (!newName) return name.focus();
    sendIpc({ type: "edit_workspace", name: workspace.name, new_name: newName, color });
    close();
  };
  setTimeout(() => name.focus());
  return h("div.set-row.stack", { onkeydown: (e) => { if (e.key === "Escape") close(); } }, line(name, swatches, h("span.grow"), button("Cancel", close), button("Save", save, "primary")));
}

// ---- Containers ----
PANELS.containers = {
  title: "Containers",
  sub: "A tab in a container has its own sign-ins, so one website can be open with several accounts side by side",
  icon: PAGE_ICONS.containers,
  uses: (s) => [s.containers, s.tabs.map((t) => t.container)],
  render(body) {
    const color = h("input.color", { type: "color", value: "#33b5e5", "aria-label": "Color", "data-keep": "color" });
    const name = field("Name, such as Client A", { keep: "name", "aria-label": "Name of the new container", maxlength: "40", onEnter: () => create() });
    const create = () => {
      const text = name.value.trim();
      if (!text) return name.focus();
      if (appState.containers.some((c) => c.name === text)) return window.onToast("A container with that name exists already");
      name.value = "";
      sendIpc({ type: "add_container", name: text, color: color.value });
    };
    const rows = appState.containers.map((c) => {
      const open = appState.tabs.filter((t) => t.container === c.name).length;
      return item({ lead: h("span.lead", null, h("span.dot", { style: `background: ${c.color}` })), title: c.name, sub: open ? plural(open, "open tab") : "No open tabs" },
        button("Open tab", () => sendIpc({ type: "new_container_tab", container: c.name })),
        sureButton(PAGE_ICONS.remove, "Delete container", "Delete", () => sendIpc({ type: "delete_container", name: c.name })));
    });
    body.append(
      group(null, null, ...(rows.length ? rows : [empty("No containers yet", "Make one below, then open a tab in it.")])),
      group("New container", null, stack(null, null, line(color, name, button("Create", create, "primary")))),
    );
  },
};

// ---- AI agents ----
PANELS.agents = {
  title: "AI agents",
  sub: "Programs such as Claude Code can use Zivar for you, over the Model Context Protocol (MCP)",
  icon: PAGE_ICONS.agents,
  uses: (s) => [s.settings.agentAccess, s.agents],
  render(body) {
    const on = appState.settings.agentAccess;
    const { supported, taken, sessions } = appState.agents;
    const inside = sessions.filter((a) => a.allowed);
    const access = toggle("Let AI agents use Zivar", on, () => sendIpc({ type: "toggle_agent_access" }));
    access.disabled = !supported;
    const note = !supported ? "Only on Windows for now"
      : on && taken ? "Another Zivar window already answers AI agents. Close it, then turn this off and on."
      : "Only programs on this computer, and only after you allow each one";
    const setup = agentSetup();
    const code = (text) => h("div.copy-block", null, h("pre", null, text), iconButton(PAGE_ICONS.copy, "Copy", () => copyText(text)));
    body.append(...[
      group(null, null, row("Let AI agents use Zivar", note, access)),
      inside.length && group("Connected now", null, ...inside.map((agent) =>
        item({ lead: h("span.lead", null, iconEl(PAGE_ICONS.agents)), title: agent.name }, button("Stop", () => sendIpc({ type: "stop_agent", session: agent.id }))))),
      on && group("Connect a program", null,
        stack("Claude Code", "Run this once in a terminal, then ask Claude Code to open a website in Zivar", code(setup.claude)),
        stack("Another program", "For Claude Desktop, Cursor and others that read an MCP settings file", code(setup.json))),
      group("What an agent can use", null,
        row("Its own tabs", "They are in the container “AI agent” and not signed in to your accounts. You can sign in there yourself, if you want an agent to use an account."),
        row("Tabs that you share", "To let it use a page where you are signed in, right-click that tab and choose “Let AI agents use this tab”. This counts for that website only, and ends when the agent leaves."),
        row("Never", "Your saved passwords, history, files and other tabs. A website can try to trick an agent, so watch what it does with accounts that matter.")),
    ].filter(Boolean));
  },
};

// ---- Developer ----
const DEVICES = [["desktop", "Full width"], ["laptop", "Laptop", "1280 × 800"], ["tablet", "Tablet", "768 × 1024"], ["mobile", "Phone", "390 × 844"]];
const CONNECTIONS = [["online", "Normal"], ["fast3g", "Fast 3G", "Waits 450 ms"], ["slow3g", "Slow 3G", "Waits 1.8 s"], ["offline", "Offline", "Every request fails"]];

const websiteTabs = () => appState.tabs.filter((t) => t.workspace === appState.activeWorkspace && ownPage(t.url) === "" && siteInfo(t.url).kind !== "internal");

// Which website the tools below it work on.
function websitePicker() {
  const sites = websiteTabs();
  if (!sites.length) return group(null, null, empty("No website open in this workspace", "Open one in another tab. The tools on this page work on it."));
  const current = sites.some((t) => t.id === appState.pageTabId);
  const pick = choice("Website", sites.map((t) => [String(t.id), `${t.title} (${hostOf(t.url)})`]), current ? String(appState.pageTabId) : "", (id) => sendIpc({ type: "set_page_tab", id: Number(id) }));
  if (!current) {
    pick.prepend(h("option", { value: "", disabled: true }, "Choose a tab"));
    pick.value = "";
  }
  return group(null, null, row("Website", "The tab that these tools work on", pick));
}

PANELS.developer = {
  title: "Developer",
  sub: "Try a website under other conditions, and change what it sends and shows",
  icon: PAGE_ICONS.developer,
  divider: true,
  sections: [["page", "Page"], ["console", "Console"], ["network", "Network rules"], ["scripts", "Scripts"], ["storage", "Storage"]],
  uses: (s) => [s.pageTabId, s.viewportPreset, s.netThrottle, s.mockRules, s.userscripts, s.siteLocalStorage, s.siteCookies, s.settings.agentAccess, websiteTabs().map((t) => [t.id, t.title, hostOf(t.url)])],
  live: () => renderDevLogs(),
  render(body, query, section) {
    DEVELOPER_SECTIONS[section](body);
  },
};

const DEVELOPER_SECTIONS = {
  page(body) {
    const tool = (id, name, note, run) => {
      const known = TOOLS.get(id);
      return h("button.tool-tile", { onclick: run || known.run }, iconEl(known.icon), h("span", null, h("b", null, name || known.name), h("small", null, note || known.note)));
    };
    const port = field("Port", { keep: "port", inputmode: "numeric", maxlength: "5", style: "width: 88px", onEnter: () => openPort(port.value) });
    const openPort = (value) => {
      const n = Number(value);
      if (n > 0 && n < 65536) sendIpc({ type: "new_tab", url: "http://localhost:" + n });
      else window.onToast("Enter a port between 1 and 65535");
    };
    body.append(
      websitePicker(),
      group("Test conditions", "They count for every tab until you change them back",
        row("Screen size", "Shows pages at the width of another device", segmented("Screen size", DEVICES, appState.viewportPreset || "desktop", (preset) => sendIpc({ type: "set_viewport", preset }))),
        row("Connection", "Slows down or stops the fetch and XHR requests of a page", segmented("Connection", CONNECTIONS, appState.netThrottle || "online", (mode) => sendIpc({ type: "set_net_throttle", mode })))),
      group("Inspect", null, h("div.tool-tiles", null,
        tool("devtools"), tool("dom"), tool("color"), tool("font"),
        tool("split", "Layout outlines", "Draws a line around every element", () => sendIpc({ type: "toggle_css_outlines" })),
        tool("markdown", "Format JSON", "Makes a JSON page readable", () => sendIpc({ type: "format_json_page" })))),
      group("Local servers", null, row("Open on this computer", "In a new tab",
        ...[3000, 5173, 8000, 8080].map((n) => button(String(n), () => openPort(n))), port, button("Open", () => openPort(port.value)))),
    );
  },

  console(body) {
    const code = textBox("document.title", { keep: "code", "aria-label": "Code to run" });
    const run = (type, key) => () => { if (code.value.trim()) sendIpc({ type, [key]: code.value }); };
    body.append(
      websitePicker(),
      group("Run code", null, stack("On the website above", "CSS stays until the page is loaded again", code,
        line(button("Run JavaScript", run("run_dev_js", "code"), "primary"), button("Add CSS", run("inject_dev_css", "css"))))),
      group("Messages", "What pages write to the console, and their fetch requests", h("div.set-row.stack", null,
        h("div.log-box", { id: "dev-log-box" }), line(button("Clear", () => sendIpc({ type: "clear_dev_logs" }))))),
    );
    renderDevLogs();
  },

  network(body) {
    const url = field("Address contains, such as /api/users (* for all)", { keep: "url", "aria-label": "Address contains" });
    const status = field("Status", { keep: "status", value: "200", inputmode: "numeric", maxlength: "3", style: "width: 80px; flex: none" });
    const key = field("Header, such as Authorization", { keep: "key", "aria-label": "Header" });
    const value = field("Value, such as Bearer token", { keep: "value", "aria-label": "Value of the header" });
    const answer = textBox('{"ok": true}', { keep: "body", "aria-label": "Answer" });
    const save = () => {
      const rule = { url_pattern: url.value.trim(), header_key: key.value.trim(), header_val: value.value, mock_status: Number(status.value) || 200, mock_body: answer.value };
      if (!rule.url_pattern || !(rule.header_key || rule.mock_body.trim())) {
        window.onToast("Fill in the address, and a header or an answer");
        return;
      }
      url.value = key.value = value.value = answer.value = "";
      sendIpc({ type: "add_mock_rule", ...rule });
    };
    const rules = appState.mockRules.map((rule) => item(
      { title: rule.urlPattern, sub: [rule.headerKey && `Adds ${rule.headerKey}: ${rule.headerVal}`, rule.mockBody && `Answers ${rule.mockStatus}: ${rule.mockBody.slice(0, 70)}`].filter(Boolean).join(". ") },
      toggle("Use this rule", rule.enabled, () => sendIpc({ type: "toggle_mock_rule", id: rule.id })),
      iconButton(PAGE_ICONS.remove, "Delete rule", () => sendIpc({ type: "delete_mock_rule", id: rule.id }))));
    body.append(
      group("Rules", "They add a header to fetch and XHR requests, or answer them without asking the server", ...(rules.length ? rules : [empty("No rules yet", "Add one below to test how a page handles an answer.")])),
      group("New rule", null,
        stack("Which requests", null, line(url)),
        stack("Add a header", "Optional", line(key, value)),
        stack("Answer with", "Optional. The page gets this text instead of the answer of the server.", answer, line(h("label.with-label", null, "Status", status), h("span.grow"), button("Save rule", save, "primary")))),
    );
  },

  scripts(body) {
    const domain = field("Website, such as github.com (* for all)", { keep: "domain", "aria-label": "Website" });
    let kind = PANELS.developer.scriptKind || "css";
    const code = textBox("body { font-size: 16px !important; }", { keep: "code", "aria-label": "Code" });
    const save = () => {
      if (!domain.value.trim() || !code.value.trim()) {
        window.onToast("Fill in the website and the code");
        return;
      }
      sendIpc({ type: "add_userscript", domain: domain.value.trim(), kind, code: code.value });
      domain.value = code.value = "";
    };
    const scripts = appState.userscripts.map((script) => item(
      { lead: h("span.tag", null, script.kind.toUpperCase()), title: script.domain, sub: script.code.slice(0, 100) },
      toggle("Use this script", script.enabled, () => sendIpc({ type: "toggle_userscript", id: script.id })),
      sureButton(PAGE_ICONS.remove, "Delete script", "Delete", () => sendIpc({ type: "delete_userscript", id: script.id }))));
    body.append(
      group("Scripts", "Zivar adds them to the website each time it loads", ...(scripts.length ? scripts : [empty("No scripts yet", "Add your own CSS or JavaScript to a website below.")])),
      group("New script", null, stack(null, null,
        line(domain, segmented("Kind", [["css", "CSS"], ["js", "JavaScript"]], kind, (k) => { PANELS.developer.scriptKind = k; renderDrawer(); })),
        code, line(button("Save script", save, "primary")))),
    );
  },

  storage(body) {
    const kinds = [["localStorage", "Local storage"], ["cookie", "Cookie"]];
    const kind = choice("Kind", kinds, "localStorage", () => {});
    kind.dataset.keep = "kind";
    const key = field("Name", { keep: "key" });
    const value = field("Value", { keep: "value" });
    const save = () => {
      if (key.value.trim()) sendIpc({ type: "set_site_storage", kind: kind.value, key: key.value.trim(), value: value.value });
    };
    const entries = [
      ...appState.siteLocalStorage.map(([k, v]) => ["localStorage", k, v]),
      ...appState.siteCookies.map(([k, v]) => ["cookie", k, v]),
    ];
    const rows = entries.map(([type, k, v]) => item(
      { lead: h("span.tag", null, type === "cookie" ? "Cookie" : "Local"), title: k, sub: v || "Empty", hint: "Change this value", onOpen: () => { kind.value = type; key.value = k; value.value = v; value.focus(); } },
      iconButton(PAGE_ICONS.remove, "Delete", () => sendIpc({ type: "delete_site_storage", kind: type, key: k }))));
    body.append(
      websitePicker(),
      group("Stored by this website", null,
        ...(rows.length ? rows : [empty("Nothing loaded", "Select Load to read the local storage and cookies of the website above.")]),
        stack(null, null, line(button(rows.length ? "Load again" : "Load", () => sendIpc({ type: "inspect_site_storage" }), rows.length ? "" : "primary"), h("span.grow"),
          sureButton(null, "Clear all data of this website", "Clear and load again", () => sendIpc({ type: "clear_site_data" }))))),
      group("Add or change", null, stack(null, null, line(kind, key, value, button("Save", save, "primary")))),
    );
  },
};

function renderDevLogs() {
  const box = document.getElementById("dev-log-box");
  if (!box) return;
  const logs = appState.devLogs || [];
  box.replaceChildren(...(logs.length
    ? logs.map((entry) => h("div.log-row", null, h("span.log-kind." + entry.kind.replace(/\W/g, ""), null, entry.kind), h("span", null, entry.message)))
    : [h("span.list-sub", null, "No messages yet.")]));
}

// ---- API client ----
PANELS.api = {
  title: "API client",
  icon: PAGE_ICONS.api,
  fill: true,
  render: (body) => ApiClient.mount(body),
};

// ---- Dev utilities ----
const decodeBase64 = (text) => new TextDecoder("utf-8", { fatal: true }).decode(Uint8Array.from(atob(text.replace(/-/g, "+").replace(/_/g, "/").replace(/\s/g, "")), (c) => c.charCodeAt(0)));
const encodeBase64 = (text) => btoa(Array.from(new TextEncoder().encode(text), (b) => String.fromCharCode(b)).join(""));

// A field that shows a result, with a button to copy it.
function result(label) {
  const pre = h("pre.api-res", { tabindex: "0", "aria-label": label });
  const el = h("div.result", null, line(h("span.list-title.grow", null, label), iconButton(PAGE_ICONS.copy, "Copy " + label.toLowerCase(), () => copyText(pre.textContent))), pre);
  el.set = (text) => { pre.textContent = text; el.hidden = !text; };
  el.set("");
  return el;
}

// Runs `update` after every change, and shows what went wrong.
function liveResult(inputs, output, update) {
  const run = () => {
    try { output.set(update()); } catch (err) { output.set(err.message); }
  };
  for (const input of inputs) input.addEventListener("input", run);
  run();
}

const UTILITY_SECTIONS = {
  jwt(body) {
    const input = textBox("Paste a token, such as eyJhbGciOi...", { keep: "jwt", "aria-label": "Token" });
    const header = result("Header");
    const payload = result("Payload");
    const note = h("p.set-note");
    input.addEventListener("input", () => {
      const parts = input.value.trim().split(".");
      header.set("");
      payload.set("");
      note.textContent = "";
      if (!parts[0]) return;
      try {
        header.set(JSON.stringify(JSON.parse(decodeBase64(parts[0])), null, 2));
        const claims = JSON.parse(decodeBase64(parts[1] || ""));
        payload.set(JSON.stringify(claims, null, 2));
        if (typeof claims.exp === "number") {
          const until = new Date(claims.exp * 1000);
          note.textContent = `${until < Date.now() ? "Expired on" : "Valid until"} ${until.toLocaleString()}`;
        }
      } catch (_) {
        note.textContent = "This is not a complete JWT.";
      }
    });
    body.append(group("Read a JSON Web Token", "The signature is not checked. Nothing leaves this computer.", stack(null, null, input, note, header, payload)));
  },

  encode(body) {
    let mode = PANELS.utilities.codec || "b64";
    let back = !!PANELS.utilities.codecBack;
    const input = textBox("Text", { keep: "codec" });
    const output = result("Result");
    liveResult([input], output, () => {
      const text = input.value;
      if (!text) return "";
      try {
        if (mode === "url") return back ? decodeURIComponent(text) : encodeURIComponent(text);
        return back ? decodeBase64(text.trim()) : encodeBase64(text);
      } catch (_) {
        throw new Error(mode === "url" ? "This text has a % that is not part of a code." : "This is not Base64 text.");
      }
    });
    const pick = (key) => (value) => { PANELS.utilities[key] = value; renderDrawer(); };
    body.append(group("Encode and decode", null, stack(null, null,
      line(segmented("Format", [["b64", "Base64"], ["url", "URL"]], mode, pick("codec")), segmented("Direction", [[false, "Encode"], [true, "Decode"]], back, pick("codecBack"))),
      input, output)));
  },

  time(body) {
    const input = field("Seconds or milliseconds since 1970", { keep: "time", inputmode: "numeric" });
    const local = result("Local time");
    const utc = result("UTC");
    const show = (format) => () => {
      const text = input.value.trim();
      if (!text) return "";
      const n = Number(text);
      const date = new Date(Math.abs(n) < 1e11 ? n * 1000 : n);
      if (Number.isNaN(date.getTime())) throw new Error("This is not a timestamp.");
      return format(date);
    };
    liveResult([input], local, show((d) => d.toLocaleString(undefined, { dateStyle: "full", timeStyle: "medium" })));
    liveResult([input], utc, show((d) => d.toISOString()));
    const now = () => {
      input.value = String(Math.floor(Date.now() / 1000));
      input.dispatchEvent(new Event("input"));
    };
    body.append(group("Unix timestamp", null, stack(null, null, line(input, button("Now", now)), local, utc)));
  },

  regex(body) {
    const pattern = field("Pattern, such as (\\w+)@(\\w+)", { keep: "pattern", "aria-label": "Pattern", style: "font-family: Consolas, monospace" });
    const flags = field("Flags", { keep: "flags", value: "gi", style: "width: 80px; flex: none; font-family: Consolas, monospace" });
    const text = textBox("Text to search", { keep: "text" });
    const output = result("Matches");
    liveResult([pattern, flags, text], output, () => {
      if (!pattern.value || !text.value) return "";
      const re = new RegExp(pattern.value, flags.value.includes("g") ? flags.value : flags.value + "g");
      const found = [];
      for (const m of text.value.matchAll(re)) {
        if (found.length === 200) break;
        const groups = m.slice(1).map((g, i) => `$${i + 1} = ${JSON.stringify(g ?? null)}`).join(", ");
        found.push(`${m.index}: ${JSON.stringify(m[0])}${groups && `  (${groups})`}`);
      }
      return found.length ? `${found.length === 200 ? "The first 200 matches" : plural(found.length, "match").replace("matchs", "matches")}\n${found.join("\n")}` : "No matches";
    });
    body.append(group("Test a regular expression", null, stack(null, null, line(pattern, flags), text, output)));
  },

  hash(body) {
    const input = textBox("Text", { keep: "hash" });
    const outputs = { "SHA-256": result("SHA-256"), "SHA-512": result("SHA-512") };
    // This page has no crypto.subtle, because it has no https address, so the app does it.
    window.onTextHashed = (algo, hex) => { if (outputs[algo] && input.value) outputs[algo].set(hex); };
    input.addEventListener("input", () => {
      for (const [algo, output] of Object.entries(outputs)) {
        if (input.value) sendIpc({ type: "hash_text", algo, text: input.value });
        else output.set("");
      }
    });
    body.append(group("Hash a text", null, stack(null, null, input, ...Object.values(outputs))));
  },

  diff(body) {
    const a = textBox('{"id": 1, "role": "user"}', { keep: "a", "aria-label": "First JSON" });
    const b = textBox('{"id": 1, "role": "admin"}', { keep: "b", "aria-label": "Second JSON" });
    const output = result("Differences");
    liveResult([a, b], output, () => {
      if (!a.value.trim() || !b.value.trim()) return "";
      const read = (box, name) => {
        try { return JSON.parse(box.value); } catch (err) { throw new Error(`${name} is not valid JSON: ${err.message}`); }
      };
      const lines = [];
      const isObject = (x) => x !== null && typeof x === "object" && !Array.isArray(x);
      const walk = (x, y, path) => {
        if (isObject(x) && isObject(y)) {
          for (const key of new Set([...Object.keys(x), ...Object.keys(y)])) {
            const at = path ? `${path}.${key}` : key;
            if (!(key in x)) lines.push(`+ ${at}: ${JSON.stringify(y[key])}`);
            else if (!(key in y)) lines.push(`- ${at}: ${JSON.stringify(x[key])}`);
            else walk(x[key], y[key], at);
          }
        } else if (JSON.stringify(x) !== JSON.stringify(y)) {
          lines.push(`~ ${path || "(all)"}: ${JSON.stringify(x)} became ${JSON.stringify(y)}`);
        }
      };
      walk(read(a, "The first text"), read(b, "The second text"), "");
      return lines.join("\n") || "Both are the same";
    });
    body.append(group("Compare two JSON texts", null, stack(null, null, h("div.set-line.halves", null, a, b), output)));
  },
};

PANELS.utilities = {
  title: "Dev utilities",
  sub: "They work without a connection. Nothing you enter leaves this computer.",
  icon: PAGE_ICONS.utilities,
  sections: [["jwt", "JWT"], ["encode", "Encode"], ["time", "Timestamp"], ["regex", "Regex"], ["hash", "Hash"], ["diff", "JSON diff"]],
  render(body, query, section) {
    UTILITY_SECTIONS[section](body);
  },
};

// ---- About ----
PANELS.about = {
  title: "About Zivar",
  icon: ICONS.info,
  divider: true,
  uses: (s) => s.version,
  render(body) {
    const logo = h("span.about-logo");
    logo.innerHTML = `<svg viewBox="0 0 32 32" fill="none" aria-hidden="true"><defs><linearGradient id="about-g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#45c4f2"/><stop offset="1" stop-color="#0878ab"/></linearGradient></defs><circle cx="16" cy="16" r="15" fill="url(#about-g)"/><ellipse cx="16" cy="16" rx="6.6" ry="14.2" stroke="#fff" stroke-opacity=".38" stroke-width="1.5"/><path stroke="#fff" stroke-width="3.6" stroke-linecap="round" stroke-linejoin="round" d="M5.2 10.6Q16 7.4 26.3 10.6L5.7 21.4Q16 24.6 26.8 21.4"/></svg>`;
    const website = "https://zivar.my.id/";
    body.append(
      group(null, null,
        h("div.set-row.about-app", null, logo,
          h("div.set-text", null,
            h("h2", null, "Zivar Browser"),
            h("div.list-sub", { id: "about-version" }, `Version ${appState.version}`),
            h("button.about-link", { title: website, onclick: () => sendIpc({ type: "new_tab", url: website }) }, "zivar.my.id")))),
      group("Updates", null,
        h("div.set-row.about-update", null,
          h("div.set-text", { role: "status" }, h("div.list-title", { id: "update-title" }), h("div.list-sub", { id: "update-note" })),
          button("", () => sendIpc({ type: updateView().action }), "primary", { id: "update-btn" }),
          h("progress", { id: "update-bar", max: 100, "aria-labelledby": "update-title" }))),
      h("div", { id: "about-tools" }));
    syncUpdate();
    drawTools();
    sendIpc({ type: "list_tools" });
  },
};

// The programs that Zivar uses for some videos. Null until the app has told about them.
let toolsState = null;
window.onTools = (state) => {
  toolsState = state;
  drawTools();
};

const TOOL_USES = {
  "yt-dlp": ["Finds and downloads the videos of websites", "https://github.com/yt-dlp/yt-dlp"],
  Deno: ["Runs the scripts that some video websites need", "https://deno.com/"],
  FFmpeg: ["Puts picture, sound and subtitles into one file", "https://ffmpeg.org/"],
};

function drawTools() {
  const box = document.getElementById("about-tools");
  if (!box || !toolsState) return;
  const { tools, canInstall, megabytes, percent, problem } = toolsState;
  const isBusy = percent !== null;
  const isThere = (tool) => tool.version !== null;
  const rows = tools.map((tool) => {
    const [use, website] = TOOL_USES[tool.name];
    return item({ title: tool.name, sub: use, hint: website, onOpen: () => sendIpc({ type: "new_tab", url: website }) },
      h("span.list-sub", null, isThere(tool) ? tool.version || "Installed" : "Not installed"));
  });
  const all = tools.every(isThere);
  const note = problem || (isBusy ? `${percent}% done. You can keep browsing.`
    : !canInstall ? "Install the missing ones with the package manager of your system. Deno is only needed for YouTube."
    : all ? "Zivar keeps them up to date. They run only while a video needs them." : `Downloads them once from GitHub, about ${megabytes} MB. Zivar also asks when a video needs them.`);
  const change = h("div.set-row.about-update", null,
    h("div.set-text", { role: "status" }, h("div.list-title", null, isBusy ? "Downloading additional tools" : all ? "All tools are installed" : "Not all tools are installed"), h("div.list-sub", null, note)),
    canInstall && !isBusy && (tools.some(isThere) && all
      ? sureButton(null, "Remove", "Remove the tools", () => sendIpc({ type: "remove_tools" }))
      : button("Download", () => { window.onTools({ ...toolsState, percent: 0, problem: null }); sendIpc({ type: "install_tools" }); })),
    isBusy && h("progress", { max: 100, value: percent, "aria-label": "Progress" }));
  box.replaceChildren(group("Additional tools", "Optional. They are only for videos that are not a plain file, such as YouTube. Everything else works without them.", ...rows, change));
}

// How far the update is. The app reports it; null until the person asks for an update.
let updateState = null;
window.onUpdateState = (state) => {
  updateState = state;
  syncUpdate();
};

// The words, the button and the progress for each step of an update.
function updateView() {
  const u = updateState || {};
  const mb = (bytes) => (bytes / 1048576).toFixed(1);
  switch (u.phase) {
    case "checking":
      return { title: "Checking for updates", note: "This takes a moment." };
    case "latest":
      return { title: "Zivar is up to date", note: `Version ${appState.version} is the newest version.`, button: "Check for updates", action: "update_install" };
    case "available":
      return { title: `Zivar ${u.version} is available`, note: "This copy of Zivar cannot update itself. Download the new version from its release page.", button: "Open release page", action: "open_releases" };
    case "downloading":
      return { title: `Downloading Zivar ${u.version}`, note: `${mb(u.received)} of ${mb(u.total)} MB. You can keep browsing.`, progress: (u.received / u.total) * 90 };
    case "installing":
      return { title: `Installing Zivar ${u.version}`, note: "Almost done. You can keep browsing.", progress: 90 + u.percent / 10 };
    case "ready":
      return { title: `Zivar ${u.version} is installed`, note: "Restart the browser to use it. Your tabs open again, except incognito tabs.", button: "Restart browser", action: "restart" };
    case "failed":
      return { title: "Zivar was not updated", note: u.message, button: "Try again", action: "update_install" };
    default:
      return { title: "Get the newest version", note: "Zivar downloads and installs it while you keep browsing.", button: "Check for updates", action: "update_install" };
  }
}

function syncUpdate() {
  const title = document.getElementById("update-title");
  if (!title) return;
  const view = updateView();
  const action = document.getElementById("update-btn");
  const bar = document.getElementById("update-bar");
  title.textContent = view.title;
  document.getElementById("update-note").textContent = view.note;
  action.hidden = !view.button;
  action.textContent = view.button || "";
  bar.hidden = view.progress === undefined;
  bar.value = view.progress || 0;
}

// ---- Drawing the page of the tab in front ----

// The name of one of Zivar's own pages, or "" for a website.
function ownPage(url) {
  const name = /^zivar:\/\/(\w+)/.exec(url);
  return !name ? "" : PANELS[name[1]] ? name[1] : "settings";
}

const drawerHead = document.getElementById("drawer-head");
const drawerSearch = document.getElementById("drawer-search");
const drawerActions = document.getElementById("drawer-actions");
const drawerSections = document.getElementById("drawer-sections");

// What a person typed and how far they scrolled, by page. It is still there after they looked at
// another tab. Passwords are never kept.
const pageMemory = new Map();
const memoryOf = (view) => {
  if (!pageMemory.has(view)) pageMemory.set(view, { typed: {}, scroll: 0, query: "" });
  return pageMemory.get(view);
};
const openSections = {};
let drawnView = "";
let drawnUses = "";
let focusNext = "";

const sectionOf = (page) => PANELS[page].sections ? openSections[page] || PANELS[page].sections[0][0] : "";

// Lets go of what was typed in the fields whose `keep` starts with `part`, once it is saved.
function forgetTyped(part, view = drawnView) {
  const { typed } = memoryOf(view);
  for (const key of Object.keys(typed)) if (key.startsWith(part)) delete typed[key];
  drawerBody.querySelectorAll(`[data-keep^="${part}"]`).forEach((el) => el.removeAttribute("data-keep"));
}

function rememberPage() {
  if (!drawnView) return;
  const memory = memoryOf(drawnView);
  memory.scroll = drawerBody.scrollTop;
  memory.query = drawerSearch.value;
  for (const el of drawerBody.querySelectorAll("[data-keep]")) memory.typed[el.dataset.keep] = el.value;
}

// Draws the page again. Nothing that was typed gets lost.
function renderDrawer() {
  if (!appState || !isDrawerOpen) return;
  const panel = PANELS[currentPanel];
  const section = sectionOf(currentPanel);
  const view = currentPanel + (section && "/" + section);
  rememberPage();
  const again = view === drawnView;
  const focused = again && drawerBody.contains(document.activeElement) ? document.activeElement : null;
  const focusedKey = focused && focused.dataset.keep;
  const cursor = focusedKey && focused.type !== "color" ? [focused.selectionStart, focused.selectionEnd] : null;
  const memory = memoryOf(view);
  drawnView = view;
  drawnUses = usesOf(panel);

  drawerHead.hidden = !!panel.fill;
  document.getElementById("drawer-panel-title").textContent = panel.title;
  document.getElementById("drawer-panel-sub").textContent = panel.sub || "";
  drawerActions.replaceChildren(...(panel.actions ? panel.actions() : []));
  drawerSearch.hidden = !panel.search;
  if (!again) {
    drawerSearch.value = memory.query;
    drawerSearch.placeholder = panel.search || "";
    drawerSearch.setAttribute("aria-label", panel.search || "");
  }
  drawerSections.replaceChildren(...(panel.sections || []).map(([id, name]) => h("button", { role: "tab", "aria-selected": String(id === section), onclick: () => {
    openSections[currentPanel] = id;
    renderDrawer();
  } }, name)));
  drawerSections.hidden = !panel.sections;

  drawerBody.className = "drawer-body" + (panel.fill ? " fill" : "");
  drawerBody.replaceChildren();
  panel.render(drawerBody, drawerSearch.value.trim().toLowerCase(), section);
  for (const el of drawerBody.querySelectorAll("[data-keep]")) {
    const text = memory.typed[el.dataset.keep];
    if (text === undefined || text === el.value) continue;
    // An empty field may have been emptied by saving it, so what the page offers stays.
    if (text === "" && el.value) continue;
    el.value = text;
    el.dispatchEvent(new Event("input"));
  }
  if (currentPanel === "settings") filterSettings();
  drawerBody.scrollTop = memory.scroll;
  const target = focusNext ? document.getElementById(focusNext) : focusedKey && drawerBody.querySelector(`[data-keep="${CSS.escape(focusedKey)}"]`);
  if (target) {
    target.focus();
    if (cursor && !focusNext && target.setSelectionRange) target.setSelectionRange(...cursor);
  }
  focusNext = "";
  renderRail();
}

const usesOf = (panel) => panel.uses ? JSON.stringify(panel.uses(appState)) : "";

// Hides the settings that do not match what was typed.
function filterSettings() {
  const query = drawerSearch.value.trim().toLowerCase();
  let shown = 0;
  for (const box of drawerBody.querySelectorAll(".set-group")) {
    const all = matches(query, box.querySelector("h2").textContent);
    let any = 0;
    for (const el of box.querySelectorAll(".set-row")) {
      const match = all || matches(query, el.textContent);
      el.classList.toggle("filtered", !match);
      if (match && !el.hidden) any++;
    }
    box.classList.toggle("filtered", !any);
    shown += any;
  }
  drawerBody.querySelector(".set-empty")?.remove();
  if (!shown) drawerBody.append(empty("No setting matches", "Try another word."));
}

drawerSearch.addEventListener("input", () => {
  if (currentPanel === "settings") {
    filterSettings();
    return;
  }
  drawerBody.scrollTop = 0;
  renderDrawer();
});
drawerSearch.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || !drawerSearch.value) return;
  drawerSearch.value = "";
  drawerSearch.dispatchEvent(new Event("input"));
});

// ---- The menu at the left ----
const railTabs = new Map();
document.getElementById("drawer-nav").append(...Object.entries(PANELS).map(([id, panel]) => {
  const count = h("span.drawer-nav-count");
  const el = h("button.drawer-tab" + (panel.divider ? ".divider" : ""), {
    title: panel.title,
    onclick: () => openPanel(id),
    onauxclick: (e) => { if (e.button === 1) sendIpc({ type: "new_tab", url: "zivar://" + id }); },
  }, iconEl(panel.icon), h("span", null, panel.title), count);
  railTabs.set(id, { el, count });
  return el;
}));

function renderRail() {
  for (const [id, { el, count }] of railTabs) {
    el.classList.toggle("active", id === currentPanel);
    el.toggleAttribute("aria-current", id === currentPanel);
    count.textContent = PANELS[id].count?.(appState) || "";
  }
}

// ---- Switching workspaces ----
const workspaceMenu = document.getElementById("workspace-menu");
const workspaceChip = document.getElementById("workspace-chip");
const workspaceCard = document.getElementById("workspace-card");

function renderWorkspaces() {
  const names = appState.workspaces;
  const current = names.find((w) => w.name === appState.activeWorkspace) || names[0];
  const key = JSON.stringify([names, appState.activeWorkspace, names.map((w) => tabsIn(w.name))]);
  if (workspaceMenu.dataset.drawn === key) return;
  workspaceMenu.dataset.drawn = key;
  workspaceChip.replaceChildren(workspaceBadge(current), h("span.ws-name", null, current.name));
  workspaceChip.title = `Workspace: ${current.name}`;
  workspaceCard.replaceChildren(workspaceBadge(current),
    h("span.set-text", null, h("span.list-title", null, current.name), h("span.list-sub", null, plural(tabsIn(current.name), "tab"))),
    iconEl('<path d="m8 10 4-4 4 4M8 14l4 4 4-4"/>', 16));
  const entry = (lead, text, note, onclick, props) => h("button.menu-item", { role: "menuitem", ...props, onclick: () => { closePop(); onclick(); } }, lead, h("span", null, text), note && h("em", null, note));
  workspaceMenu.replaceChildren(
    h("div.menu-note", null, "Each has its own tabs and sign-ins"),
    ...names.map((w) => {
      const active = w === current;
      return entry(workspaceBadge(w), w.name, active ? "In use" : plural(tabsIn(w.name), "tab"), () => { if (!active) sendIpc({ type: "switch_workspace", name: w.name }); }, { role: "menuitemradio", "aria-checked": String(active) });
    }),
    h("div.menu-sep"),
    entry(iconEl(PAGE_ICONS.plus, 16), "New workspace", null, () => { focusNext = "ws-name"; openPanel("workspaces"); if (isDrawerOpen && currentPanel === "workspaces") renderDrawer(); }),
    entry(iconEl(PAGE_ICONS.settings, 16), "Manage workspaces", null, () => openPanel("workspaces")),
  );
}
for (const anchor of [workspaceChip, workspaceCard]) anchor.addEventListener("click", () => togglePop(workspaceMenu, { anchor }));

// Shows or hides the page after every change in the app.
function syncPages(tab) {
  const page = tab ? ownPage(tab.url) : "";
  renderWorkspaces();
  if (page !== "" && isFindOpen) toggleFindBar(false);
  isDrawerOpen = page !== "";
  drawer.classList.toggle("open", isDrawerOpen);
  if (!isDrawerOpen) {
    if (drawnView) {
      // Nothing of a page stays behind, passwords least of all.
      rememberPage();
      drawnView = "";
      editedWorkspace = null;
      drawerBody.replaceChildren();
    }
    return;
  }
  drawer.style.setProperty("--zoom", tab.zoom || 1);
  currentPanel = page;
  const panel = PANELS[page];
  const drawn = drawnView.split("/")[0] === page;
  if (!drawn || usesOf(panel) !== drawnUses) {
    renderDrawer();
  } else {
    renderRail();
    if (panel.live) panel.live(appState);
  }
}
