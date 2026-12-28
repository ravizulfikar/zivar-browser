// The API client panel: collections, environments and history at the side, requests in tabs, and
// the answer below them. Saved through api_client.rs. Uses sendIpc, copyText and onToast of
// chrome.html, which calls ApiClient.mount and passes on the messages of the app.
const ApiClient = (() => {
  "use strict";
  const C = ApiCore;

  const CAN_PICK_FILES = navigator.userAgent.includes("Windows");
  const CAN_FIND = typeof Highlight === "function" && !!CSS.highlights;
  const MAX_LINES = 10000;
  const MAX_COLORED = 400000;
  const MAX_HISTORY = 100;
  const MAX_HISTORY_SIZE = 1000000;

  const ICONS = {
    add: '<path d="M12 5v14M5 12h14"/>',
    close: '<path d="M18 6 6 18M6 6l12 12"/>',
    more: '<path d="M12 5.5v.01M12 12v.01M12 18.5v.01" stroke-width="2.6"/>',
    open: '<path d="m9 6 6 6-6 6"/>',
    folder: '<path d="M3.5 7a1.5 1.5 0 0 1 1.5-1.5h4l2 2.5h8A1.5 1.5 0 0 1 20.5 9.5V17a1.5 1.5 0 0 1-1.5 1.5H5A1.5 1.5 0 0 1 3.5 17z"/>',
    import: '<path d="M12 4v11M8 11.5l4 4 4-4M5 19.5h14"/>',
    copy: '<rect x="8.5" y="8.5" width="11" height="11" rx="2"/><path d="M15.5 5.5a2 2 0 0 0-2-2h-7a3 3 0 0 0-3 3v7a2 2 0 0 0 2 2"/>',
    wrap: '<path d="M4 6h16M4 12h13a3 3 0 0 1 0 6h-5M14 15.5 11.5 18l2.5 2.5M4 18h4"/>',
    side: '<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><path d="M9.5 4.5v15"/>',
    beside: '<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><path d="M13 4.5v15"/>',
    below: '<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><path d="M3.5 13h17"/>',
    edit: '<path d="m4.5 19.5 1-4L16 5l3 3L8.5 18.5z"/>',
  };

  let store = null;
  let root = null;
  let ui = {};
  let section = "collections";
  let sideFilter = "";
  let undo = null;
  let saveTimer = 0;
  let nextNumber = 0;
  let onFilePicked = null;
  // In a narrow window the side lies over the requests, so it starts closed there.
  let overSide = false;
  // What each open tab is doing. Not saved.
  const live = new Map();

  const send = (command) => sendIpc({ type: "api", command });
  const toast = (text) => window.onToast(text);

  // ---- Small helpers for elements ----

  function h(tag, props, ...children) {
    const el = document.createElement(tag);
    for (const [name, value] of Object.entries(props || {})) {
      if (value === undefined || value === null || value === false) continue;
      if (name.startsWith("on")) el.addEventListener(name.slice(2), value);
      else if (name === "class") el.className = value;
      else if (name === "value" || name === "checked" || name === "disabled" || name === "spellcheck") el[name] = value;
      else el.setAttribute(name, value === true ? "" : value);
    }
    el.append(...children.flat().filter((c) => c !== null && c !== undefined && c !== false));
    if (props && "value" in props && tag === "select") el.value = props.value;
    return el;
  }

  function glyph(name, size = 16) {
    const holder = document.createElement("span");
    holder.className = "rq-glyph";
    holder.innerHTML = `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${ICONS[name]}</svg>`;
    return holder;
  }

  const iconButton = (name, label, onclick, props) =>
    h("button", { class: "rq-icon", type: "button", title: label, "aria-label": label, onclick, ...props }, glyph(name));
  const button = (label, onclick, props) => h("button", { class: "pill-btn", type: "button", onclick, ...props }, label);
  const method = (name) => h("span", { class: "rq-method", "data-method": name }, name === "DELETE" ? "DEL" : name === "OPTIONS" ? "OPT" : name);

  /** Buttons of which one is chosen. */
  function choices(kind, options, chosen, onpick) {
    return h("div", { class: kind, role: "tablist" }, options.filter(Boolean).map(([id, label, count]) =>
      h("button", {
        type: "button", role: "tab", "aria-selected": String(id === chosen), class: id === chosen ? "active" : "", "data-choice": id,
        onclick: () => {
          onpick(id);
          // The buttons were drawn again, and the keyboard should not have to start over.
          const again = root.querySelector(`.${kind} [data-choice="${id}"]`);
          if (again) again.focus();
        },
      }, label, count ? h("span", { class: "rq-count" }, count) : null)));
  }

  function openMenu(anchor, entries) {
    closeMenu();
    const menu = h("div", { class: "rq-menu", role: "menu" }, entries.filter(Boolean).map((entry) => (entry === "-"
      ? h("div", { class: "rq-menu-line" })
      : h("button", {
        type: "button", role: "menuitem", class: entry.danger ? "danger" : "",
        onclick: () => { closeMenu(); entry.run(); },
      }, entry.label))));
    root.append(menu);
    const at = anchor.getBoundingClientRect();
    menu.style.left = Math.max(8, Math.min(at.left, innerWidth - menu.offsetWidth - 8)) + "px";
    menu.style.top = (at.bottom + menu.offsetHeight + 8 > innerHeight ? Math.max(8, at.top - menu.offsetHeight - 4) : at.bottom + 4) + "px";
    menu.returnTo = anchor;
    menu.querySelector("button").focus();
  }

  function closeMenu() {
    const menu = root && root.querySelector(".rq-menu");
    if (!menu) return false;
    menu.remove();
    if (menu.returnTo.isConnected) menu.returnTo.focus();
    return true;
  }

  function openDialog(title, content, actionLabel, action) {
    const problem = h("div", { class: "rq-problem", role: "alert", hidden: true });
    const dialog = h("dialog", { class: "rq-dialog", "aria-label": title },
      h("form", {
        method: "dialog",
        onsubmit: (e) => {
          e.preventDefault();
          try {
            action();
            dialog.close();
          } catch (err) {
            problem.textContent = err.message;
            problem.hidden = false;
          }
        },
      },
      h("div", { class: "rq-dialog-title" }, title),
      content,
      problem,
      h("div", { class: "rq-dialog-buttons" },
        button(tr("Cancel"), () => dialog.close()),
        h("button", { class: "pill-btn primary", type: "submit" }, actionLabel))));
    dialog.addEventListener("close", () => dialog.remove());
    root.append(dialog);
    dialog.showModal();
    const first = dialog.querySelector("input, textarea");
    if (first) { first.focus(); if (first.select) first.select(); }
    return dialog;
  }

  function askName(title, name, actionLabel, done) {
    const input = h("input", { class: "rq-input", value: name, "aria-label": tr("Name"), spellcheck: false });
    openDialog(title, input, actionLabel, () => {
      if (!input.value.trim()) throw new Error(tr("Give it a name first."));
      done(input.value.trim());
    });
  }

  // ---- What is stored ----

  function changed() {
    clearTimeout(saveTimer);
    saveTimer = setTimeout(saveNow, 500);
  }

  function saveNow() {
    clearTimeout(saveTimer);
    saveTimer = 0;
    if (store) send({ do: "save", store });
  }

  function useStore(saved) {
    const list = (value) => (Array.isArray(value) ? value : []);
    saved = saved && typeof saved === "object" ? saved : {};
    store = {
      version: 1,
      collections: list(saved.collections),
      environments: list(saved.environments),
      environment: saved.environment || "",
      history: list(saved.history),
      tabs: list(saved.tabs),
      tab: saved.tab || "",
      layout: { side: true, beside: false, size: 50, wrap: true, ...saved.layout },
    };
    if (!store.tabs.length) store.tabs.push(blankTab());
    if (!store.tabs.some((t) => t.id === store.tab)) store.tab = store.tabs[0].id;
  }

  const blankTab = (rest = {}) => ({ id: C.newId(), kind: "request", ref: null, name: "", req: C.newRequest(), pane: "params", ...rest });
  const currentTab = () => store.tabs.find((t) => t.id === store.tab);

  /** Where an item of a collection is: the item, the list that holds it, and its collection. */
  function find(id) {
    const search = (items, collection, folders) => {
      for (const item of items) {
        if (item.id === id) return { item, items, collection, folders };
        const inside = item.kind === "folder" && search(item.items, collection, [...folders, item]);
        if (inside) return inside;
      }
      return null;
    };
    for (const collection of store.collections) {
      if (collection.id === id) return { item: collection, items: store.collections, collection, folders: [] };
      const found = search(collection.items, collection, []);
      if (found) return found;
    }
    return null;
  }

  const environment = () => store.environments.find((e) => e.id === store.environment);

  function context(tab) {
    const place = tab.ref ? find(tab.ref) : null;
    const collection = place && place.collection;
    const env = environment();
    return {
      place,
      collection,
      vars: C.variableMap(collection && collection.vars, env && env.vars),
      auth: collection && collection.auth,
    };
  }

  function isUnsaved(tab) {
    if (tab.kind !== "request") return false;
    const place = tab.ref && find(tab.ref);
    if (!place) return tab.req.url !== "" || tab.req.body.mode !== "none" || tab.req.headers.length > 0;
    return tab.name !== place.item.name || JSON.stringify(tab.req) !== JSON.stringify(place.item.req);
  }

  function tabTitle(tab) {
    if (tab.kind === "request") return tab.name || C.splitUrl(tab.req.url).base.replace(/^https?:\/\//, "") || tr("New request");
    const thing = subject(tab);
    return thing ? thing.name : "";
  }

  /** The collection or environment that a tab shows. */
  function subject(tab) {
    return (tab.kind === "environment" ? store.environments : store.collections).find((x) => x.id === tab.ref);
  }

  // ---- Tabs ----

  function openTab(tab) {
    overSide = false;
    const same = tab.ref && store.tabs.find((t) => t.kind === tab.kind && t.ref === tab.ref);
    if (same) store.tab = same.id;
    else {
      const current = currentTab();
      const isBlank = current && current.kind === "request" && !current.ref && !isUnsaved(current) && !live.has(current.id);
      if (isBlank && tab.kind === "request" && (tab.ref || tab.req.url)) store.tabs.splice(store.tabs.indexOf(current), 1, tab);
      else store.tabs.push(tab);
      store.tab = tab.id;
    }
    changed();
    drawAll();
  }

  function openRequest(item) {
    openTab(blankTab({ ref: item.id, name: item.name, req: C.clone(item.req) }));
  }

  function newTab() {
    openTab(blankTab());
    focusUrl();
  }

  function focusUrl() {
    const input = ui.pane && ui.pane.querySelector(".rq-url input");
    if (input) input.focus();
  }

  function closeTab(tab) {
    const at = store.tabs.indexOf(tab);
    const wasUnsaved = isUnsaved(tab);
    store.tabs.splice(at, 1);
    if (!store.tabs.length) store.tabs.push(blankTab());
    if (store.tab === tab.id) store.tab = store.tabs[Math.min(at, store.tabs.length - 1)].id;
    const work = live.get(tab.id);
    if (work) { stopClock(work); send({ do: "drop", tab: work.number }); live.delete(tab.id); }
    if (wasUnsaved) {
      offerUndo(tr("Closed \"{0}\" without saving", tabTitle(tab)), () => {
        store.tabs.splice(at, 0, tab);
        store.tab = tab.id;
      });
    }
    changed();
    drawAll();
  }

  /** Closes the tabs of things that are gone. Requests stay open as unsaved ones. */
  function forgetMissing() {
    store.tabs = store.tabs.filter((t) => t.kind === "request" || subject(t));
    if (!store.tabs.length) store.tabs.push(blankTab());
    if (!currentTab()) store.tab = store.tabs[store.tabs.length - 1].id;
  }

  function offerUndo(text, run) {
    if (undo) clearTimeout(undo.timer);
    undo = { text, run, timer: setTimeout(() => { undo = null; drawUndo(); }, 9000) };
    drawUndo();
  }

  // ---- Saving requests ----

  function saveTab() {
    const tab = store && currentTab();
    if (!tab || !root.isConnected) return;
    if (tab.kind !== "request") return saveNow();
    const place = tab.ref && find(tab.ref);
    if (!place) { askPlace(tr("Save request"), tab.name || tabTitle(tab), tr("Save"), (name, items) => {
      const item = { id: C.newId(), kind: "request", name, req: C.clone(tab.req) };
      items.push(item);
      tab.ref = item.id;
      tab.name = name;
      saveNow();
      drawAll();
    }); return; }
    place.item.name = tab.name || place.item.name;
    tab.name = place.item.name;
    place.item.req = C.clone(tab.req);
    saveNow();
    drawSide();
    drawTabs();
    const save = ui.pane.querySelector("[data-save]");
    save.textContent = tr("Saved");
    setTimeout(() => { save.textContent = tr("Save"); }, 1200);
  }

  /** Asks for a name, unless it is null, and for the collection or folder to put something in. */
  function askPlace(title, name, actionLabel, done, without) {
    const places = [];
    const collect = (item, depth) => {
      if (item.id === without || item.kind === "request") return;
      places.push([item, depth]);
      for (const inner of item.items) collect(inner, depth + 1);
    };
    for (const c of store.collections) collect(c, 0);
    const current = currentTab();
    const nearby = current.ref && find(current.ref);
    let chosen = nearby && places.some(([p]) => p === nearby.collection) ? nearby.collection : places.length ? places[0][0] : null;
    const input = name === null ? null : h("input", { class: "rq-input", value: name, "aria-label": tr("Name"), spellcheck: false });
    const fresh = h("input", { class: "rq-input", placeholder: tr("Name of the new collection"), "aria-label": tr("Name of the new collection"), spellcheck: false });
    const list = h("div", { class: "rq-places" });
    const drawPlaces = () => {
      list.replaceChildren(...places.map(([item, depth]) => h("button", {
        type: "button", "aria-pressed": String(chosen === item), style: `padding-left:${10 + depth * 18}px`,
        onclick: () => { chosen = item; drawPlaces(); },
      }, glyph("folder"), h("span", {}, item.name))),
      h("button", {
        type: "button", "aria-pressed": String(chosen === null),
        onclick: () => { chosen = null; drawPlaces(); fresh.focus(); },
      }, glyph("add"), h("span", {}, tr("New collection"))));
      fresh.hidden = chosen !== null;
    };
    drawPlaces();
    openDialog(title, h("div", { class: "rq-dialog-body" }, input, h("div", { class: "rq-label" }, tr("Where")), list, fresh), actionLabel, () => {
      if (input && !input.value.trim()) throw new Error(tr("Give the request a name first."));
      if (!chosen) {
        chosen = newCollection(fresh.value.trim() || tr("My collection"));
        store.collections.push(chosen);
      }
      chosen.open = true;
      done(input ? input.value.trim() : null, chosen.items);
    });
  }

  const newCollection = (name) => ({ id: C.newId(), kind: "collection", name, open: true, auth: { type: "none" }, vars: [], items: [] });

  // ---- Sending ----

  function work(tab) {
    if (!live.has(tab.id)) live.set(tab.id, { number: ++nextNumber, run: 0, state: "idle", view: "body", shape: "pretty", find: "" });
    return live.get(tab.id);
  }

  function stopClock(w) {
    clearInterval(w.clock);
  }

  function sendRequest() {
    const tab = store && currentTab();
    if (!tab || tab.kind !== "request") return;
    const w = work(tab);
    const { vars, auth } = context(tab);
    const fail = (error) => { stopClock(w); w.state = "done"; w.answer = { error }; drawAnswer(); };
    if (!tab.req.url.trim()) { focusUrl(); return; }
    const missing = C.missingVariables(tab.req.url, vars);
    if (missing.length) {
      const names = missing.map((name) => `{{${name}}}`).join(", ");
      return fail(missing.length > 1 ? tr("These have no value: {0}. Choose an environment that has them, or add them to one.", names) : tr("{0} has no value. Choose an environment that has it, or add it to one.", names));
    }
    let request;
    try { request = C.build(tab.req, vars, auth); } catch (err) { return fail(err.message); }
    w.run++;
    w.state = "sending";
    w.answer = null;
    w.sent = C.clone(tab.req);
    w.startedAt = performance.now();
    stopClock(w);
    w.clock = setInterval(() => {
      const el = root.querySelector("[data-clock]");
      if (el && currentTab() === tab) el.textContent = duration(performance.now() - w.startedAt);
    }, 100);
    send({ do: "send", tab: w.number, run: w.run, request });
    drawAnswer();
    drawTabs();
  }

  function cancelRequest(tab) {
    const w = work(tab);
    stopClock(w);
    send({ do: "drop", tab: w.number });
    w.state = "idle";
    drawAnswer();
    drawTabs();
  }

  function gotAnswer(message) {
    const entry = [...live].find(([, w]) => w.number === message.tab);
    if (!entry || entry[1].run !== message.run || entry[1].state !== "sending") return;
    const [id, w] = entry;
    stopClock(w);
    w.state = "done";
    w.answer = message;
    const tab = store.tabs.find((t) => t.id === id);
    store.history.unshift({
      id: C.newId(), at: Date.now(), name: tab ? tab.name : "", req: w.sent,
      status: message.status || 0, ms: message.totalMs,
    });
    store.history.length = Math.min(store.history.length, MAX_HISTORY);
    while (store.history.length > 1 && JSON.stringify(store.history).length > MAX_HISTORY_SIZE) {
      store.history.length = Math.floor(store.history.length / 2);
    }
    changed();
    if (store.tab === id) drawAnswer();
    drawTabs();
    if (section === "history") drawSide();
  }

  function receive(message) {
    if (message.type === "store") {
      if (!store) { useStore(message.store); drawAll(); }
    } else if (message.type === "response") gotAnswer(message);
    else if (message.type === "notice") toast(message.text);
    else if (message.type === "save_failed") toast(tr("Could not save your collections: ") + say(message.error));
    else if (message.type === "file" && onFilePicked) {
      onFilePicked(message.path);
      onFilePicked = null;
    }
  }

  // ---- Drawing: the side ----

  const isNarrow = () => root.clientWidth <= 820;
  const showsSide = () => (isNarrow() ? overSide : store.layout.side);

  function toggleSide() {
    if (isNarrow()) overSide = !overSide;
    else { store.layout.side = !store.layout.side; changed(); }
    drawAll();
  }

  function drawAll() {
    if (!root || !store) return;
    root.classList.toggle("no-side", !showsSide());
    root.classList.toggle("beside", store.layout.beside);
    root.style.setProperty("--rq-size", store.layout.size + "%");
    drawSide();
    drawTabs();
    drawPane();
  }

  function drawUndo() {
    ui.undo.hidden = !undo;
    if (!undo) return;
    ui.undo.replaceChildren(h("span", {}, undo.text), h("button", {
      type: "button",
      onclick: () => {
        const { run, timer } = undo;
        clearTimeout(timer);
        undo = null;
        run();
        changed();
        drawUndo();
        drawAll();
      },
    }, tr("Undo")));
  }

  function drawSide() {
    const add = {
      collections: [tr("New collection"), () => askName(tr("New collection"), tr("My collection"), tr("Create"), (name) => {
        store.collections.push(newCollection(name));
        changed();
        drawSide();
      })],
      environments: [tr("New environment"), () => askName(tr("New environment"), tr("Local"), tr("Create"), (name) => {
        const env = { id: C.newId(), name, vars: [] };
        store.environments.push(env);
        if (!environment()) store.environment = env.id;
        openTab({ id: C.newId(), kind: "environment", ref: env.id });
      })],
    }[section];
    const list = h("div", { class: "rq-list" });
    const isFirst = !ui.sideHead;
    if (isFirst || ui.sideHead.dataset.section !== section) {
      const head = h("div", { class: "rq-side-head", "data-section": section },
        choices("rq-switch", [["collections", tr("Collections")], ["environments", tr("Environments")], ["history", tr("History")]], section, (id) => {
          section = id;
          sideFilter = "";
          drawSide();
        }),
        h("div", { class: "rq-side-tools" },
          h("input", {
            class: "rq-input", type: "search", placeholder: tr("Filter"), "aria-label": tr("Filter ") + section, spellcheck: false,
            oninput: (e) => { sideFilter = e.target.value; drawSide(); },
          }),
          add ? iconButton("add", add[0], add[1]) : null,
          section === "history"
            ? button(tr("Clear"), () => {
              const old = store.history;
              if (!old.length) return;
              store.history = [];
              changed();
              drawSide();
              offerUndo(tr("Cleared the history"), () => { store.history = old; });
            })
            : iconButton("import", tr("Import a cURL command, collection or environment"), askImport)));
      if (isFirst) ui.side.prepend(head);
      else ui.sideHead.replaceWith(head);
      ui.sideHead = head;
    }
    const q = sideFilter.trim().toLowerCase();
    if (section === "collections") drawCollections(list, q);
    else if (section === "environments") drawEnvironments(list, q);
    else drawHistory(list, q);
    const top = ui.list ? ui.list.scrollTop : 0;
    if (ui.list) ui.list.replaceWith(list);
    else ui.sideHead.after(list);
    ui.list = list;
    list.scrollTop = top;
  }

  const empty = (text, ...actions) => h("div", { class: "rq-empty" }, h("p", {}, text), ...actions);

  function sideRow({ depth = 0, lead, label, title, active, onclick, menu, expanded }) {
    return h("div", { class: "rq-row" + (active ? " active" : ""), style: `--depth:${depth}` },
      h("button", { type: "button", class: "rq-row-main", title: title || label, onclick, "aria-expanded": expanded === undefined ? null : String(expanded) },
        lead, h("span", { class: "rq-row-label" }, label)),
      menu ? iconButton("more", tr("More actions for ") + label, (e) => openMenu(e.currentTarget, menu())) : null);
  }

  function drawCollections(list, q) {
    if (!store.collections.length) {
      list.append(empty(tr("Collections keep the requests you use again. Save a request here, or bring in a collection you already have."),
        button(tr("Import"), askImport)));
      return;
    }
    const tab = currentTab();
    const matches = (item) => !q || item.name.toLowerCase().includes(q)
      || (item.kind === "request" ? item.req.url.toLowerCase().includes(q) : item.items.some(matches));
    const draw = (item, depth, shown) => {
      if (!shown && !matches(item)) return;
      if (item.kind === "request") {
        list.append(sideRow({
          depth, lead: method(item.req.method), label: item.name, title: item.name + "\n" + item.req.url,
          active: tab.ref === item.id, onclick: () => openRequest(item), menu: () => requestMenu(item),
        }));
        return;
      }
      const isOpen = item.open || q !== "";
      list.append(sideRow({
        depth, label: item.name, expanded: isOpen, active: tab.ref === item.id,
        lead: h("span", { class: "rq-fold" + (isOpen ? " open" : "") }, glyph("open", 14)),
        onclick: () => { item.open = !item.open; changed(); drawSide(); },
        menu: () => groupMenu(item),
      }));
      if (!isOpen) return;
      const all = shown || (q && item.name.toLowerCase().includes(q));
      for (const inner of item.items) draw(inner, depth + 1, all);
      if (!item.items.length) list.append(h("div", { class: "rq-row-empty", style: `--depth:${depth + 1}` }, tr("Empty")));
    };
    for (const c of store.collections) draw(c, 0, false);
    if (!list.children.length) list.append(empty(tr("Nothing has this in its name or address.")));
  }

  function remove(id, name) {
    const { items } = find(id);
    const at = items.findIndex((x) => x.id === id);
    const [gone] = items.splice(at, 1);
    const tabs = store.tabs;
    const tab = store.tab;
    forgetMissing();
    offerUndo(tr("Deleted \"{0}\"", name), () => { items.splice(at, 0, gone); store.tabs = [...new Set([...tabs, ...store.tabs])]; store.tab = tab; });
    changed();
    drawAll();
  }

  /** A copy with ids of its own. */
  function duplicate(item) {
    const copy = C.clone(item);
    const renew = (x) => { x.id = C.newId(); (x.items || []).forEach(renew); };
    renew(copy);
    copy.name += tr(" copy");
    const { items } = find(item.id);
    items.splice(items.indexOf(item) + 1, 0, copy);
    changed();
    drawSide();
  }

  function rename(item) {
    askName(tr("Rename"), item.name, tr("Rename"), (name) => {
      for (const t of store.tabs) if (t.kind === "request" && t.ref === item.id && t.name === item.name) t.name = name;
      item.name = name;
      changed();
      drawAll();
    });
  }

  function move(item) {
    askPlace(tr("Move ") + item.name, null, tr("Move"), (_, target) => {
      const { items } = find(item.id);
      items.splice(items.indexOf(item), 1);
      target.push(item);
      changed();
      drawAll();
    }, item.id);
  }

  const requestMenu = (item) => [
    { label: tr("Rename"), run: () => rename(item) },
    { label: tr("Duplicate"), run: () => duplicate(item) },
    { label: tr("Move to"), run: () => move(item) },
    { label: tr("Copy as cURL"), run: () => copyCode("curl", item.req, context({ ref: item.id })) },
    "-",
    { label: tr("Delete"), danger: true, run: () => remove(item.id, item.name) },
  ];

  const groupMenu = (item) => [
    { label: tr("Add request"), run: () => {
      const request = { id: C.newId(), kind: "request", name: tr("New request"), req: C.newRequest() };
      item.items.push(request);
      item.open = true;
      openRequest(request);
      focusUrl();
    } },
    { label: tr("Add folder"), run: () => askName(tr("New folder"), tr("New folder"), tr("Create"), (name) => {
      item.items.push({ id: C.newId(), kind: "folder", name, open: true, items: [] });
      item.open = true;
      changed();
      drawSide();
    }) },
    item.kind === "collection" && { label: tr("Authorization and variables"), run: () => openTab({ id: C.newId(), kind: "collection", ref: item.id }) },
    "-",
    { label: tr("Rename"), run: () => rename(item) },
    { label: tr("Duplicate"), run: () => duplicate(item) },
    item.kind === "folder"
      ? { label: tr("Move to"), run: () => move(item) }
      : { label: tr("Export without secrets"), run: () => send({ do: "export", name: item.name + ".collection.json", text: C.exportCollection(C.withoutSecrets(item)) }) },
    item.kind === "collection" && { label: tr("Export with secrets"), run: () => send({ do: "export", name: item.name + ".collection.json", text: C.exportCollection(item) }) },
    "-",
    { label: tr("Delete"), danger: true, run: () => remove(item.id, item.name) },
  ];

  function drawEnvironments(list, q) {
    if (!store.environments.length) {
      list.append(empty(tr("An environment holds values such as {{baseUrl}} or {{token}}. Switch it to send the same request to another server.")));
      return;
    }
    const tab = currentTab();
    for (const env of store.environments.filter((e) => e.name.toLowerCase().includes(q))) {
      const isUsed = env.id === store.environment;
      list.append(sideRow({
        lead: h("span", { class: "rq-dot" + (isUsed ? " on" : ""), title: isUsed ? tr("In use") : "" }), label: env.name, active: tab.ref === env.id,
        onclick: () => openTab({ id: C.newId(), kind: "environment", ref: env.id }),
        menu: () => [
          { label: isUsed ? tr("Stop using") : tr("Use"), run: () => { store.environment = isUsed ? "" : env.id; changed(); drawAll(); } },
          { label: tr("Rename"), run: () => rename(env) },
          { label: tr("Duplicate"), run: () => {
            store.environments.splice(store.environments.indexOf(env) + 1, 0, { ...C.clone(env), id: C.newId(), name: env.name + tr(" copy") });
            changed();
            drawAll();
          } },
          { label: tr("Export without secrets"), run: () => send({ do: "export", name: env.name + ".environment.json", text: C.exportEnvironment(C.withoutSecrets(env)) }) },
          { label: tr("Export with secrets"), run: () => send({ do: "export", name: env.name + ".environment.json", text: C.exportEnvironment(env) }) },
          "-",
          { label: tr("Delete"), danger: true, run: () => {
            const at = store.environments.indexOf(env);
            const used = store.environment;
            store.environments.splice(at, 1);
            if (isUsed) store.environment = "";
            forgetMissing();
            offerUndo(tr("Deleted \"{0}\"", env.name), () => { store.environments.splice(at, 0, env); store.environment = used; });
            changed();
            drawAll();
          } },
        ],
      }));
    }
  }

  function drawHistory(list, q) {
    if (!store.history.length) {
      list.append(empty(tr("Requests you send are listed here, so you can send them again.")));
      return;
    }
    let day = "";
    for (const entry of store.history) {
      if (q && !(entry.name + " " + entry.req.url).toLowerCase().includes(q)) continue;
      const when = new Date(entry.at);
      const today = new Date().toDateString() === when.toDateString();
      const label = today ? tr("Today") : when.toLocaleDateString(LOCALE, { weekday: "long", day: "numeric", month: "long" });
      if (label !== day) { day = label; list.append(h("div", { class: "rq-day" }, label)); }
      const address = entry.req.url.replace(/^https?:\/\//, "");
      list.append(sideRow({
        lead: method(entry.req.method), label: address,
        title: `${entry.req.url}\n${when.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}, ${entry.status || tr("no answer")}, ${duration(entry.ms)}`,
        onclick: () => openTab(blankTab({ name: entry.name, req: C.clone(entry.req) })),
      }));
    }
    if (!list.children.length) list.append(empty(tr("Nothing in the history has this in its address.")));
  }

  function askImport() {
    const text = h("textarea", {
      class: "rq-input rq-code-input", rows: 9, spellcheck: false, "aria-label": tr("Text to import"),
      placeholder: tr("Paste a cURL command, or the JSON of a collection or environment"),
    });
    const file = h("input", {
      type: "file", accept: ".json,.txt,.sh,application/json", hidden: true,
      onchange: async () => { if (file.files[0]) text.value = await file.files[0].text(); },
    });
    openDialog(tr("Import"), h("div", { class: "rq-dialog-body" }, text, h("div", {}, button(tr("Choose a file"), () => file.click()), file),
      h("p", { class: "rq-hint" }, tr("Collections exported from Postman (version 2.0 and 2.1) work. Their scripts are left out, and files have to be chosen again."))), tr("Import"), () => {
      if (!text.value.trim()) throw new Error(tr("Paste something or choose a file first."));
      const found = C.parseImport(text.value);
      if (found.kind === "request") { openTab(blankTab({ req: found.req })); return; }
      if (found.kind === "collection") { store.collections.push(found.collection); section = "collections"; }
      else {
        store.environments.push(found.environment);
        if (!environment()) store.environment = found.environment.id;
        section = "environments";
      }
      changed();
      drawAll();
      toast(tr("Imported ") + (found.collection || found.environment).name);
    });
  }

  // ---- Drawing: tabs ----

  function drawTabs() {
    const strip = h("div", { class: "rq-tabs", role: "tablist" }, store.tabs.map((tab) => {
      const isActive = tab.id === store.tab;
      const w = live.get(tab.id);
      const lead = tab.kind === "request" ? method(tab.req.method) : h("span", { class: "rq-kind" }, tab.kind === "environment" ? "ENV" : "SET");
      return h("div", {
        class: "rq-tab" + (isActive ? " active" : "") + (isUnsaved(tab) ? " unsaved" : "") + (w && w.state === "sending" ? " sending" : ""),
        onauxclick: (e) => { if (e.button === 1) closeTab(tab); },
      },
      h("button", {
        type: "button", role: "tab", "aria-selected": String(isActive), title: tabTitle(tab) + (isUnsaved(tab) ? tr(" (not saved)") : ""),
        onclick: () => { if (store.tab === tab.id) return; store.tab = tab.id; changed(); drawAll(); },
      }, lead, h("span", { class: "rq-tab-name" }, tabTitle(tab))),
      h("button", { type: "button", class: "rq-tab-close", title: tr("Close"), "aria-label": tr("Close ") + tabTitle(tab), onclick: () => closeTab(tab) }, glyph("close", 12)));
    }), iconButton("add", tr("New request"), newTab));
    const env = environment();
    const bar = h("div", { class: "rq-bar" },
      iconButton("side", showsSide() ? tr("Hide collections") : tr("Show collections"), toggleSide),
      strip,
      h("select", {
        class: "rq-env", "aria-label": tr("Environment"), title: tr("Environment"), value: env ? env.id : "",
        onchange: (e) => { store.environment = e.target.value; changed(); drawAll(); },
      }, h("option", { value: "" }, tr("No environment")), store.environments.map((e) => h("option", { value: e.id }, e.name))),
      env ? iconButton("edit", tr("Edit ") + env.name, () => openTab({ id: C.newId(), kind: "environment", ref: env.id })) : null);
    const left = ui.bar.querySelector(".rq-tabs");
    const scrolled = left ? left.scrollLeft : 0;
    ui.bar.replaceWith(bar);
    ui.bar = bar;
    strip.scrollLeft = scrolled;
    const active = strip.querySelector(".active");
    if (active) active.scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  /** Called while typing, so it touches only the current tab. */
  function requestChanged(tab) {
    changed();
    const el = ui.bar.querySelector(".rq-tab.active");
    if (!el) return;
    el.classList.toggle("unsaved", isUnsaved(tab));
    el.querySelector(".rq-tab-name").textContent = tabTitle(tab);
  }

  // ---- Drawing: fields ----

  function markVariables(input, vars) {
    const names = input.value.includes("{{") ? [...input.value.matchAll(C.VARIABLE)].map((m) => m[1]) : [];
    const missing = C.missingVariables(input.value, vars);
    input.classList.toggle("has-variable", names.length > 0 && !missing.length);
    input.classList.toggle("no-value", missing.length > 0);
    input.title = missing.length ? tr("No value for ") + missing.join(", ") : names.length ? C.fill(input.value, vars) : "";
  }

  /** The text of a field with its variables marked, to lie behind the field itself. */
  function markedText(text, vars) {
    return text.split(/(\{\{[^{}]*\}\})/).filter(Boolean).map((part) => {
      if (!/^\{\{\s*[^{}\s]/.test(part)) return part;
      return h("span", { class: C.missingVariables(part, vars).length ? "no-value" : "has-variable" }, part);
    });
  }

  /** Rows of name and value. The last row is always an empty one to type in. */
  function table(rows, { names, vars, onchange, files, fixed }) {
    const body = h("div", { class: "rq-table" + (fixed ? " fixed" : "") });
    body.append(h("div", { class: "rq-tr rq-th" }, fixed ? null : h("span"), names.map((n) => h("span", {}, n)), fixed ? null : h("span")));
    const addRow = (r, isNew) => {
      const field = (name, label, isValue) => {
        const input = h("input", {
          class: "rq-td", value: r[name], placeholder: isNew ? label : "", "aria-label": label, spellcheck: false,
          readonly: fixed && name === "key",
          oninput: () => {
            r[name] = input.value;
            if (isNew) {
              isNew = false;
              rows.push(r);
              el.classList.remove("new");
              el.querySelectorAll("input").forEach((i) => { i.placeholder = ""; });
              addRow(C.row(), true);
            }
            if (isValue) markVariables(input, vars);
            onchange();
          },
        });
        if (isValue) markVariables(input, vars);
        return input;
      };
      let value;
      if (r.file) value = h("div", { class: "rq-td rq-file" }, fileField(r.value, (path) => { r.value = path; onchange(); }));
      else value = field("value", names[1], true);
      const el = h("div", { class: "rq-tr" + (isNew ? " new" : "") + (r.on ? "" : " off") },
        fixed ? null : h("input", {
          type: "checkbox", checked: r.on, "aria-label": tr("Use this row"),
          onchange: (e) => { r.on = e.target.checked; el.classList.toggle("off", !r.on); onchange(); },
        }),
        field("key", names[0]),
        files ? h("div", { class: "rq-with-kind" }, value, h("select", {
          "aria-label": tr("Kind of value"), value: r.file ? "file" : "text",
          onchange: (e) => {
            r.file = e.target.value === "file";
            r.value = "";
            if (isNew) { isNew = false; rows.push(r); addRow(C.row(), true); }
            const fresh = addRow(r, false);
            el.replaceWith(fresh);
            onchange();
          },
        }, h("option", { value: "text" }, tr("Text")), h("option", { value: "file" }, tr("File")))) : value,
        field("note", names[2]),
        fixed ? null : iconButton("close", tr("Remove"), () => { rows.splice(rows.indexOf(r), 1); el.remove(); onchange(); }, { class: "rq-icon rq-remove" }));
      body.append(el);
      return el;
    };
    for (const r of rows) addRow(r, false);
    if (!fixed) addRow(C.row(), true);
    return body;
  }

  function fileField(path, onpick) {
    const input = h("input", {
      value: path, placeholder: CAN_PICK_FILES ? tr("No file chosen") : tr("Path of the file"), "aria-label": tr("File"), title: path, spellcheck: false,
      oninput: () => onpick(input.value),
    });
    return [CAN_PICK_FILES ? button(tr("Choose"), () => {
      onFilePicked = (picked) => { input.value = picked; input.title = picked; onpick(picked); };
      send({ do: "pick_file", target: "body" });
    }) : null, input];
  }

  /** A table that can also be edited as lines of text. */
  function editableTable(tab, key, rows, setRows, options) {
    const holder = h("div", { class: "rq-editable" });
    const draw = () => {
      const isText = tab.asText === key;
      holder.replaceChildren(
        h("div", { class: "rq-pane-tools" }, options.lead || h("span"), h("button", {
          type: "button", class: "rq-link", onclick: () => { tab.asText = isText ? "" : key; draw(); },
        }, isText ? tr("Edit as table") : tr("Edit as text"))),
        isText
          ? h("textarea", {
            class: "rq-input rq-code-input", rows: 9, spellcheck: false, "aria-label": tr("One per line, name: value"),
            placeholder: tr("One per line, such as\nAccept: application/json\n// Lines like this one are switched off: yes"),
            value: C.toLines(rows()),
            oninput: (e) => {
              const old = rows();
              const next = C.parseLines(e.target.value);
              next.forEach((r) => { const same = old.find((o) => o.key === r.key); if (same) r.note = same.note; });
              setRows(next);
              options.onchange();
            },
          })
          : table(rows(), options));
    };
    draw();
    return holder;
  }

  /** A text area whose text is colored: a colored copy lies behind it and gives it its height. */
  function codeEditor(value, lang, vars, label, onchange, placeholder) {
    const back = h("pre", { "aria-hidden": "true" });
    const paint = (text) => {
      const colors = lang === "json" && text.length < MAX_COLORED / 4;
      back.replaceChildren(...(colors
        ? C.jsonTokens(text).map(([type, part]) => (type === "string" && part.includes("{{")
          ? h("span", { class: "t-string" }, markedText(part, vars))
          : type === "variable" ? h("span", {}, markedText(part, vars))
          : type ? h("span", { class: "t-" + type }, part) : part))
        : markedText(text, vars)), "\n");
    };
    const area = h("textarea", {
      value, spellcheck: false, "aria-label": label, placeholder,
      oninput: () => { paint(area.value); onchange(area.value); },
      onkeydown: (e) => {
        if (e.key === "Tab" && !e.shiftKey && !e.ctrlKey && !e.altKey) {
          e.preventDefault();
          document.execCommand("insertText", false, "  ");
        }
      },
    });
    paint(value);
    const el = h("div", { class: "rq-editor" }, back, area);
    el.set = (text) => { area.value = text; paint(text); onchange(text); };
    return el;
  }

  // ---- Drawing: the request ----

  function drawPane() {
    const tab = currentTab();
    if (tab.kind === "environment") return drawSettingsPane(environmentPane(tab));
    if (tab.kind === "collection") return drawSettingsPane(collectionPane(tab));
    const { place, vars } = context(tab);
    const req = tab.req;

    const name = h("input", {
      class: "rq-name", value: tab.name, placeholder: tr("New request"), "aria-label": tr("Name of the request"), spellcheck: false,
      oninput: () => { tab.name = name.value; requestChanged(tab); },
    });
    const path = place ? [place.collection, ...place.folders].map((x) => x.name + " /") : [];

    const back = h("div", { "aria-hidden": "true" }, h("span"));
    const url = h("input", {
      value: req.url, placeholder: tr("Enter an address, or paste a cURL command"), "aria-label": tr("Address"), spellcheck: false,
      oninput: () => {
        req.url = url.value;
        C.readParams(req);
        paintUrl();
        if (tab.pane === "params") drawRequestPane(tab);
        requestChanged(tab);
      },
      onscroll: () => { back.firstChild.style.transform = `translateX(${-url.scrollLeft}px)`; },
      onkeydown: (e) => { if (e.key === "Enter" && !e.ctrlKey) sendRequest(); },
      onpaste: (e) => {
        const text = e.clipboardData.getData("text");
        if (!C.isCurl(text)) return;
        e.preventDefault();
        try { openTab(blankTab({ req: C.fromCurl(text) })); } catch (err) { toast(err.message); }
      },
    });
    const paintUrl = () => {
      back.firstChild.replaceChildren(...markedText(url.value, vars));
      back.firstChild.style.transform = `translateX(${-url.scrollLeft}px)`;
      url.title = url.value.includes("{{") ? C.fill(url.value, vars) : "";
    };
    paintUrl();
    ui.showUrl = () => { url.value = req.url; paintUrl(); };

    const methods = C.METHODS.includes(req.method) ? C.METHODS : [...C.METHODS, req.method];
    const pick = h("select", {
      class: "rq-pick-method", "aria-label": tr("Method"), "data-method": req.method, value: req.method,
      onchange: () => {
        if (pick.value === "") {
          pick.value = req.method;
          return askName(tr("Other method"), "", tr("Use"), (text) => {
            req.method = text.toUpperCase().replace(/[^A-Z\d_-]/g, "");
            requestChanged(tab);
            drawTabs();
            drawPane();
          });
        }
        req.method = pick.value;
        pick.dataset.method = req.method;
        requestChanged(tab);
        drawTabs();
      },
    }, methods.map((m) => h("option", { value: m }, m)), h("option", { value: "" }, tr("Other")));

    ui.sendSlot = h("div", { class: "rq-send" });
    ui.request = h("section", { class: "rq-request", "aria-label": tr("Request") });
    ui.answer = h("section", { class: "rq-answer", "aria-label": tr("Response") });
    const pane = h("div", { class: "rq-pane" },
      h("div", { class: "rq-title" }, path.length ? h("span", { class: "rq-path" }, path.join(" ")) : null, name,
        button(tr("Save"), saveTab, { title: tr("Save (Ctrl+S)"), "data-save": "" })),
      h("div", { class: "rq-address" }, pick, h("div", { class: "rq-url" }, back, url), ui.sendSlot),
      h("div", { class: "rq-split" }, ui.request, splitter(), ui.answer));
    ui.pane.replaceWith(pane);
    ui.pane = pane;
    drawRequestPane(tab);
    drawAnswer();
  }

  function splitter() {
    const bar = h("div", {
      class: "rq-splitter", role: "separator", tabindex: "0", "aria-label": tr("Size of the response"),
      onkeydown: (e) => {
        const step = { ArrowUp: -4, ArrowLeft: -4, ArrowDown: 4, ArrowRight: 4 }[e.key];
        if (step) { e.preventDefault(); resize(store.layout.size + step); }
      },
      onpointerdown: (e) => { bar.setPointerCapture(e.pointerId); e.preventDefault(); },
      onpointermove: (e) => {
        if (!bar.hasPointerCapture(e.pointerId)) return;
        const box = bar.parentElement.getBoundingClientRect();
        resize(store.layout.beside ? (e.clientX - box.left) / box.width * 100 : (e.clientY - box.top) / box.height * 100);
      },
    });
    const resize = (size) => {
      store.layout.size = Math.round(Math.min(80, Math.max(20, size)) * 10) / 10;
      root.style.setProperty("--rq-size", store.layout.size + "%");
      changed();
    };
    return bar;
  }

  function drawRequestPane(tab) {
    const { req } = tab;
    const { vars, collection, auth } = context(tab);
    const onchange = () => { requestChanged(tab); drawRequestTabs(); };
    const count = (rows) => rows.filter(C.isUsed).length || "";
    const shows = ["params", "auth", "headers", "body", "settings", "code"].includes(tab.pane) ? tab.pane : "params";
    let tabs;
    const drawRequestTabs = () => {
      const fresh = choices("rq-subtabs", [
        ["params", "Params", count(req.params) || count(req.path)],
        ["auth", tr("Authorization")],
        ["headers", tr("Headers"), count(req.headers)],
        ["body", "Body", req.body.mode !== "none" ? "•" : ""],
        ["settings", tr("Settings")],
        ["code", tr("Code")],
      ], shows, (id) => { tab.pane = id; changed(); drawRequestPane(tab); });
      if (tabs) tabs.replaceWith(fresh);
      tabs = fresh;
    };
    drawRequestTabs();

    let content;
    if (shows === "params") {
      const paramsChanged = () => { C.writeParams(req); ui.showUrl(); onchange(); };
      content = [
        req.path.length ? [h("div", { class: "rq-label" }, tr("In the path")),
          table(req.path, { names: [tr("Name"), tr("Value"), tr("Description")], vars, onchange, fixed: true })] : null,
        editableTable(tab, "params", () => req.params, (rows) => { req.params = rows; }, {
          names: [tr("Name"), tr("Value"), tr("Description")], vars, onchange: paramsChanged,
          lead: h("div", { class: "rq-label" }, tr("After the ? in the address")),
        }),
      ].flat();
    } else if (shows === "headers") {
      content = [editableTable(tab, "headers", () => req.headers, (rows) => { req.headers = rows; }, {
        names: [tr("Name"), tr("Value"), tr("Description")], vars, onchange,
        lead: h("span", { class: "rq-hint" }, tr("Host, User-Agent, Accept and the length of the body are added for you.")),
      })];
    } else if (shows === "auth") {
      content = [authFields(req.auth, vars, (next) => { req.auth = next; onchange(); drawRequestPane(tab); }, onchange,
        collection ? { name: collection.name, auth } : { name: "", auth: null })];
    } else if (shows === "body") content = bodyPane(tab, vars, onchange);
    else if (shows === "settings") content = [settingsPane(req.settings, onchange)];
    else content = [codePane(tab)];
    ui.request.replaceChildren(tabs, h("div", { class: "rq-content" }, content.filter(Boolean)));
  }

  const field = (label, control, note) => h("label", { class: "rq-field" }, h("span", {}, label), h("div", {}, control, note ? h("p", { class: "rq-hint" }, note) : null));

  const AUTH_NAMES = { inherit: tr("Same as collection"), none: tr("None"), bearer: "Bearer token", basic: "Basic", apikey: "API key" };

  function authFields(auth, vars, replace, onchange, parent) {
    const text = (name, label, type = "text") => {
      const input = h("input", {
        class: "rq-input", type, value: auth[name] || "", spellcheck: false, autocomplete: "off",
        oninput: () => { auth[name] = input.value; markVariables(input, vars); onchange(); },
      });
      markVariables(input, vars);
      return field(label, input);
    };
    const kinds = Object.keys(AUTH_NAMES).filter((kind) => kind !== "inherit" || parent);
    const rows = [field(tr("Type"), h("select", {
      class: "rq-input", value: auth.type, onchange: (e) => replace({ ...auth, type: e.target.value, place: auth.place || "header" }),
    }, kinds.map((kind) => h("option", { value: kind }, AUTH_NAMES[kind]))))];
    if (auth.type === "inherit") {
      const inherited = parent.auth && parent.auth.type !== "none";
      rows.push(h("p", { class: "rq-hint rq-field-note" }, !parent.name
        ? tr("This request is not in a collection yet, so nothing is added.")
        : inherited ? tr("{0}, from {1}.", AUTH_NAMES[parent.auth.type], parent.name)
        : tr("{0} has no authorization. Set it for the whole collection with \"Authorization and variables\" in its menu.", parent.name)));
    } else if (auth.type === "bearer") rows.push(text("token", "Token"));
    else if (auth.type === "basic") rows.push(text("user", tr("Username")), text("password", tr("Password"), "password"));
    else if (auth.type === "apikey") {
      rows.push(text("key", tr("Name")), text("value", tr("Value")), field(tr("Add to"), h("select", {
        class: "rq-input", value: auth.place || "header", onchange: (e) => { auth.place = e.target.value; onchange(); },
      }, h("option", { value: "header" }, tr("Headers")), h("option", { value: "query" }, tr("Address")))));
    }
    return h("div", { class: "rq-fields" }, rows);
  }

  function bodyPane(tab, vars, onchange) {
    const body = tab.req.body;
    const redraw = () => { onchange(); drawRequestPane(tab); };
    const modes = choices("rq-switch", [
      ["none", tr("None")], ["raw", "Raw"], ["form", "Form data"], ["fields", "URL encoded"], ["graphql", "GraphQL"], ["file", tr("File")],
    ], body.mode, (id) => { body.mode = id; redraw(); });
    const tools = h("div", { class: "rq-pane-tools" }, modes);
    const names = [tr("Name"), tr("Value"), tr("Description")];
    if (body.mode === "raw") {
      const editor = codeEditor(body.raw, body.lang, vars, "Body", (text) => { body.raw = text; onchange(); },
        body.lang === "json" ? '{\n  "name": "value"\n}' : "");
      tools.append(h("div", { class: "rq-tools" },
        body.lang === "json" ? h("button", {
          type: "button", class: "rq-link",
          onclick: () => {
            const text = C.formatJson(body.raw);
            if (text === null) toast(tr("This is not valid JSON yet"));
            else editor.set(text);
          },
        }, tr("Format")) : null,
        h("select", { "aria-label": tr("Kind of text"), value: body.lang, onchange: (e) => { body.lang = e.target.value; redraw(); } },
          Object.entries({ json: "JSON", text: tr("Text"), xml: "XML", html: "HTML", javascript: "JavaScript" }).map(([id, label]) => h("option", { value: id }, label)))));
      return [tools, editor];
    }
    if (body.mode === "form") return [tools, table(body.form, { names, vars, onchange, files: true })];
    if (body.mode === "fields") return [tools, editableTable(tab, "fields", () => body.fields, (rows) => { body.fields = rows; }, { names, vars, onchange })];
    if (body.mode === "graphql") {
      return [tools, h("div", { class: "rq-columns" },
        h("div", {}, h("div", { class: "rq-label" }, "Query"), codeEditor(body.query, "text", vars, "Query", (text) => { body.query = text; onchange(); })),
        h("div", {}, h("div", { class: "rq-label" }, tr("Variables")), codeEditor(body.variables, "json", vars, tr("Variables"), (text) => { body.variables = text; onchange(); })))];
    }
    if (body.mode === "file") return [tools, h("div", { class: "rq-file rq-file-body" }, fileField(body.file, (path) => { body.file = path; onchange(); }))];
    return [tools, h("p", { class: "rq-hint" }, tr("This request has no body."))];
  }

  function settingsPane(settings, onchange) {
    const toggle = (name, label) => {
      const el = h("button", {
        type: "button", class: "switch", role: "switch", "aria-checked": String(settings[name]), "aria-label": label,
        onclick: () => { settings[name] = !settings[name]; el.setAttribute("aria-checked", String(settings[name])); onchange(); },
      });
      return el;
    };
    return h("div", { class: "rq-fields" },
      field(tr("Time limit"), h("div", { class: "rq-unit" }, h("input", {
        class: "rq-input", type: "number", min: "0", value: settings.timeout,
        oninput: (e) => { settings.timeout = Number(e.target.value) || 0; onchange(); },
      }), tr("seconds")), tr("0 waits as long as it takes.")),
      field(tr("Follow redirects"), toggle("redirects", tr("Follow redirects"))),
      field(tr("Check certificates"), toggle("verify", tr("Check certificates")), tr("Turn this off only for a server of your own with a certificate that this computer does not trust.")),
      field("Cookies", button(tr("Clear cookies"), () => send({ do: "clear_cookies" })), tr("Cookies from responses are sent back until you close Zivar. They are separate from those of your tabs.")));
  }

  function codeFor(lang, req, { vars, auth }) {
    return C.CODE[lang][1](C.build(req, vars, auth));
  }

  function copyCode(lang, req, where) {
    try { copyText(codeFor(lang, req, where), tr("Copied")); } catch (err) { toast(err.message); }
  }

  function codePane(tab) {
    const lang = C.CODE[store.layout.code] ? store.layout.code : "curl";
    let text;
    try { text = codeFor(lang, tab.req, context(tab)); } catch (err) { text = err.message; }
    return h("div", { class: "rq-editable" },
      h("div", { class: "rq-pane-tools" }, h("select", {
        "aria-label": tr("Language"), value: lang,
        onchange: (e) => { store.layout.code = e.target.value; changed(); drawRequestPane(tab); },
      }, Object.entries(C.CODE).map(([id, [label]]) => h("option", { value: id }, label))),
      h("div", { class: "rq-tools" }, iconButton("copy", tr("Copy"), () => copyText(text)))),
      h("pre", { class: "rq-sample", tabindex: "0" }, text));
  }

  // ---- Drawing: collections and environments ----

  function drawSettingsPane(content) {
    const pane = h("div", { class: "rq-pane rq-pane-plain" }, content);
    ui.pane.replaceWith(pane);
    ui.pane = pane;
  }

  function thingTitle(thing, hint) {
    const name = h("input", {
      class: "rq-name", value: thing.name, "aria-label": tr("Name"), spellcheck: false,
      onchange: () => { thing.name = name.value.trim() || thing.name; name.value = thing.name; changed(); drawSide(); drawTabs(); },
    });
    return [h("div", { class: "rq-title" }, name), h("p", { class: "rq-hint" }, hint)];
  }

  const VARIABLE_NAMES = [tr("Variable"), tr("Value"), tr("Description")];

  function environmentPane(tab) {
    const env = subject(tab);
    const isUsed = env.id === store.environment;
    return [
      ...thingTitle(env, tr("Write {{name}} in an address, header or body to use a value from here. Changes are saved as you type.")),
      h("div", {}, button(isUsed ? tr("In use") : tr("Use this environment"), () => { store.environment = env.id; changed(); drawAll(); }, { class: "pill-btn" + (isUsed ? "" : " primary"), disabled: isUsed })),
      table(env.vars, { names: VARIABLE_NAMES, vars: C.variableMap(env.vars), onchange: changed }),
    ];
  }

  function collectionPane(tab) {
    const collection = subject(tab);
    const env = environment();
    const vars = C.variableMap(collection.vars, env && env.vars);
    return [
      ...thingTitle(collection, tr("Applies to every request in this collection. Changes are saved as you type.")),
      h("div", { class: "rq-heading" }, tr("Authorization")),
      authFields(collection.auth, vars, (next) => { collection.auth = next; changed(); drawPane(); }, changed, null),
      h("div", { class: "rq-heading" }, tr("Variables")),
      h("p", { class: "rq-hint" }, tr("The environment in use wins when it has a variable with the same name.")),
      table(collection.vars, { names: VARIABLE_NAMES, vars, onchange: changed }),
    ];
  }

  // ---- Drawing: the answer ----

  function duration(ms) {
    return ms < 1000 ? Math.round(ms) + " ms" : (ms / 1000).toFixed(ms < 10000 ? 2 : 1) + " s";
  }

  function drawAnswer() {
    const tab = store && currentTab();
    if (!tab || tab.kind !== "request" || !ui.answer) return;
    const w = live.get(tab.id) || { state: "idle" };
    const isSending = w.state === "sending";
    ui.sendSlot.replaceChildren(isSending
      ? button(tr("Cancel"), () => cancelRequest(tab))
      : button(tr("Send"), sendRequest, { class: "pill-btn primary", title: tr("Send (Ctrl+Enter)") }));
    ui.answer.classList.toggle("sending", isSending);
    if (CAN_FIND) { CSS.highlights.delete("rq-found"); CSS.highlights.delete("rq-found-now"); }

    const a = w.answer;
    const placement = iconButton(store.layout.beside ? "below" : "beside", store.layout.beside ? tr("Put the response below") : tr("Put the response beside the request"), () => {
      store.layout.beside = !store.layout.beside;
      changed();
      drawAll();
    });
    placement.classList.add("rq-placement");
    if (isSending || !a || a.error) {
      ui.answer.replaceChildren(
        h("div", { class: "rq-answer-bar" }, h("span", { class: "rq-heading" }, tr("Response")), h("div", { class: "rq-tools" }, placement)),
        isSending ? h("div", { class: "rq-wait" }, tr("Waiting for the response "), h("span", { "data-clock": "" }, duration(performance.now() - w.startedAt)))
        : a ? h("div", { class: "rq-failed", role: "alert" }, h("strong", {}, tr("No response")), h("p", {}, say(a.error)))
        : h("div", { class: "rq-wait" }, tr("Send the request to see the response here. "), h("kbd", {}, "Ctrl"), " ", h("kbd", {}, "Enter")));
      return;
    }

    const cookies = C.parseCookies(a.headers);
    const kind = a.status < 300 ? "good" : a.status < 400 ? "moved" : "bad";
    const type = (a.headers.find(([k]) => k === "content-type") || [])[1] || "";
    const size = formatBytes(a.size);
    const bar = h("div", { class: "rq-answer-bar" },
      choices("rq-subtabs", [["body", "Body"], ["headers", tr("Headers"), a.headers.length], cookies.length && ["cookies", "Cookies", cookies.length]], w.view, (id) => { w.view = id; drawAnswer(); }),
      h("div", { class: "rq-status" },
        h("span", { class: "rq-status-code " + kind }, tr("{0} {1}", a.status, a.statusText)),
        h("span", { title: tr("{0} until the first byte, {1} for the body", duration(a.waitMs), duration(a.totalMs - a.waitMs)) }, duration(a.totalMs)),
        h("span", {}, size),
        placement));
    const notes = [
      a.brokeOff ? tr("The connection broke off, so this response is not complete: ") + a.brokeOff : "",
      a.cutOff ? tr("Zivar stopped reading after ") + size + "." : "",
      a.shownPart ? tr("Only the first 2 MB is shown. Save it as a file to get all of it.") : "",
    ].filter(Boolean).map((text) => h("div", { class: "rq-note" }, text));
    ui.answer.replaceChildren(bar, ...notes, ...(w.view === "headers" && a.headers.length ? pairs(a.headers)
      : w.view === "cookies" && cookies.length ? pairs(cookies.map((c) => [c.name, c.value, c.details]))
      : answerBody(tab, w, a, type)));
  }

  function pairs(rows) {
    return [h("div", { class: "rq-pairs" }, rows.map(([name, value, details]) =>
      h("div", {}, h("span", {}, name), h("span", {}, value, details ? h("small", {}, details) : null)))),
    h("div", { class: "rq-pairs-foot" }, button(tr("Copy all"), () => copyText(rows.map(([k, v]) => k + ": " + v).join("\n"))))];
  }

  function fileNameFor(a, type) {
    const given = /filename="?([^";]+)"?/i.exec((a.headers.find(([k]) => k === "content-disposition") || [])[1] || "");
    if (given) return given[1];
    let last = "";
    try { last = decodeURIComponent(new URL(a.url).pathname.split("/").filter(Boolean).pop() || ""); } catch (_) {}
    last = last || "response";
    if (/\.[A-Za-z\d]{1,5}$/.test(last)) return last;
    const ext = (/json|html|xml|csv|pdf|png|jpeg|gif|webp|svg|zip|javascript|css/.exec(type) || ["txt"])[0];
    return last + "." + (ext === "javascript" ? "js" : ext === "jpeg" ? "jpg" : ext);
  }

  function answerBody(tab, w, a, type) {
    const { body } = a;
    const save = button(tr("Save as file"), () => send({ do: "save_body", tab: w.number, name: fileNameFor(a, type) }));
    if (body.kind === "image") {
      return [h("div", { class: "rq-pane-tools" }, h("span", { class: "rq-hint" }, body.mime), save),
        h("div", { class: "rq-picture" }, h("img", { src: `data:${body.mime};base64,${body.data}`, alt: tr("The picture in the response") }))];
    }
    if (body.kind === "binary") return [h("div", { class: "rq-wait" }, tr("This response is a file{0}, not text. ", type ? tr(" of type ") + type.split(";")[0] : ""), save)];
    if (!body.text) return [h("div", { class: "rq-wait" }, tr("The response has no body."))];

    const text = body.text;
    const isHtml = /html/i.test(type) || /^\s*<!doctype html/i.test(text);
    const isMarkup = isHtml || /xml|svg/i.test(type);
    const shape = w.shape === "preview" && !isHtml ? "pretty" : w.shape;
    // A part of a long answer is not valid by itself, but reads the same way.
    const isJson = !isMarkup && (a.shownPart ? /json/i.test(type) : C.isJson(text));
    let lines = null;
    if (shape !== "preview") {
      lines = shape === "raw" || text.length > MAX_COLORED && !isJson ? C.plainLines(text)
        : isJson ? C.jsonLines(text) : isMarkup ? C.markupLines(text) : C.plainLines(text);
    }
    const shown = () => (lines && shape === "pretty" && isJson ? lines.map((line) => line.map(([, part]) => part).join("")).join("\n") : text);
    const view = shape === "preview"
      // An empty sandbox: the page cannot run scripts, send forms or reach the app.
      ? h("iframe", { class: "rq-preview", sandbox: "", srcdoc: text, title: tr("Preview of the response") })
      : lines.length > MAX_LINES
        ? plainView(shown())
        : lineView(lines, shape === "pretty" && isJson, text.length < MAX_COLORED);
    const finder = shape === "preview" || !CAN_FIND ? null : findBox(view, w);
    const tools = h("div", { class: "rq-pane-tools" },
      choices("rq-switch", [["pretty", tr("Pretty")], ["raw", "Raw"], isHtml && ["preview", tr("Preview")]], shape, (id) => { w.shape = id; drawAnswer(); }),
      h("div", { class: "rq-tools" }, finder,
        shape === "preview" ? null : iconButton("wrap", tr("Wrap long lines"), (e) => {
          store.layout.wrap = !store.layout.wrap;
          e.currentTarget.setAttribute("aria-pressed", String(store.layout.wrap));
          view.classList.toggle("wrap", store.layout.wrap);
          changed();
        }, { "aria-pressed": String(store.layout.wrap) }),
        iconButton("copy", tr("Copy the response"), () => copyText(shown())), save));
    return [tools, view];
  }

  /** In parts, so that the browser only lays out the ones in sight. */
  function plainView(text) {
    const view = h("div", { class: "rq-lines rq-plain" + (store.layout.wrap ? " wrap" : ""), tabindex: "0" });
    const lines = text.split("\n");
    for (let i = 0; i < lines.length; i += 200) view.append(h("pre", {}, lines.slice(i, i + 200).join("\n")));
    return view;
  }

  function lineView(lines, canFold, colors) {
    const holder = h("div", { class: "rq-lines" + (store.layout.wrap ? " wrap" : ""), tabindex: "0", style: `--digits:${String(lines.length).length}ch` });
    const indentOf = (line) => (line[0] && /^ +$/.test(line[0][1]) ? line[0][1].length : 0);
    lines.forEach((line, i) => {
      const code = h("span", {}, line.map(([kind, part]) => (kind && colors ? h("span", { class: "t-" + kind }, part) : part)));
      const el = h("div", { "data-n": i + 1 }, code);
      const last = line.length ? line[line.length - 1][1] : "";
      if (canFold && (last === "{" || last === "[")) {
        const fold = h("button", { type: "button", class: "rq-fold open", tabindex: "-1", title: tr("Fold"), "aria-label": tr("Fold"), onclick: () => setFold(el, !el.classList.contains("folded")) }, glyph("open", 12));
        el.prepend(fold);
      }
      holder.append(el);
    });
    const setFold = (el, isFolded) => {
      const start = Number(el.dataset.n) - 1;
      const depth = indentOf(lines[start]);
      let end = start + 1;
      while (end < lines.length && indentOf(lines[end]) > depth) end++;
      el.classList.toggle("folded", isFolded);
      el.querySelector(".rq-fold").classList.toggle("open", !isFolded);
      for (let i = start + 1; i < end; i++) {
        const inner = holder.children[i];
        inner.hidden = isFolded;
        // What was folded inside stays folded.
        if (!isFolded && inner.classList.contains("folded")) {
          const innerDepth = indentOf(lines[i]);
          while (i + 1 < end && indentOf(lines[i + 1]) > innerDepth) i++;
        }
      }
    };
    holder.unfold = () => holder.querySelectorAll(".folded").forEach((el) => setFold(el, false));
    return holder;
  }

  /** Marks what is found without changing the text itself. */
  function findBox(view, w) {
    let found = [];
    let at = 0;
    const count = h("span", { class: "rq-found-count", "aria-live": "polite" });
    const show = (scroll) => {
      CSS.highlights.set("rq-found", new Highlight(...found));
      CSS.highlights.set("rq-found-now", new Highlight(...(found[at] ? [found[at]] : [])));
      count.textContent = !w.find ? "" : found.length ? tr("{0} of {1}{2}", at + 1, found.length, found.length === 1000 ? "+" : "") : tr("None");
      if (!scroll || !found[at]) return;
      const box = found[at].getBoundingClientRect();
      const frame = view.getBoundingClientRect();
      if (box.top < frame.top || box.bottom > frame.bottom) view.scrollTop += box.top - frame.top - frame.height / 3;
    };
    const look = (scroll) => {
      found = [];
      at = 0;
      const q = w.find.toLowerCase();
      if (q) {
        if (view.unfold) view.unfold();
        for (const block of view.children) {
          const nodes = [];
          const walker = document.createTreeWalker(block, NodeFilter.SHOW_TEXT);
          let text = "";
          while (walker.nextNode()) { nodes.push([walker.currentNode, text.length]); text += walker.currentNode.data; }
          text = text.toLowerCase();
          const place = (offset) => {
            let i = nodes.length - 1;
            while (i > 0 && nodes[i][1] > offset) i--;
            return [nodes[i][0], Math.min(offset - nodes[i][1], nodes[i][0].length)];
          };
          for (let i = text.indexOf(q); i >= 0 && found.length < 1000; i = text.indexOf(q, i + q.length)) {
            const range = new Range();
            range.setStart(...place(i));
            range.setEnd(...place(i + q.length));
            found.push(range);
          }
          if (found.length >= 1000) break;
        }
      }
      show(scroll);
    };
    const input = h("input", {
      class: "rq-input", type: "search", placeholder: tr("Find in response"), "aria-label": tr("Find in response"), value: w.find, spellcheck: false,
      oninput: () => { w.find = input.value; look(true); },
      onkeydown: (e) => {
        if (e.key !== "Enter" || e.ctrlKey || !found.length) return;
        e.preventDefault();
        at = (at + (e.shiftKey ? found.length - 1 : 1)) % found.length;
        show(true);
      },
    });
    if (w.find) requestAnimationFrame(() => { if (view.isConnected) look(false); });
    return h("div", { class: "rq-find" }, input, count);
  }

  // ---- Start ----

  function onKey(e) {
    // Drawing again can leave nothing focused, which should not switch the shortcuts off.
    if (!root.offsetParent || e.target !== document.body && !root.contains(e.target)) return;
    const hasDialog = root.querySelector("dialog[open]");
    const menu = root.querySelector(".rq-menu");
    if (e.key === "Escape") {
      if (closeMenu() || hasDialog) e.stopImmediatePropagation();
    } else if (e.ctrlKey || e.metaKey) {
      if (hasDialog) return;
      if (e.key === "Enter") { e.preventDefault(); sendRequest(); }
      if (e.key.toLowerCase() === "s") { e.preventDefault(); saveTab(); }
    } else if (menu && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
      e.preventDefault();
      const items = [...menu.querySelectorAll("button")];
      const next = items.indexOf(document.activeElement) + (e.key === "ArrowDown" ? 1 : -1);
      items[(next + items.length) % items.length].focus();
    }
  }

  function create() {
    ui = {
      side: h("aside", { class: "rq-side", "aria-label": tr("Collections, environments and history") }),
      bar: h("div", { class: "rq-bar" }),
      pane: h("div", { class: "rq-pane" }),
      undo: h("div", { class: "rq-undo", role: "status", hidden: true }),
    };
    root = h("div", { class: "rq" }, ui.side, h("div", { class: "rq-main" }, ui.bar, ui.pane), ui.undo);
    document.addEventListener("keydown", onKey);
    document.addEventListener("pointerdown", (e) => {
      const menu = root.querySelector(".rq-menu");
      if (menu && !menu.contains(e.target)) menu.remove();
    });
    let wasNarrow = null;
    new ResizeObserver(() => {
      if (!root.clientWidth || !store || wasNarrow === isNarrow()) return;
      wasNarrow = isNarrow();
      root.classList.toggle("no-side", !showsSide());
      drawTabs();
    }).observe(root);
    window.addEventListener("pagehide", () => { if (saveTimer) saveNow(); });
  }

  /** Puts the panel in `container`. It keeps its state between visits. */
  function mount(container) {
    if (!root) create();
    container.append(root);
    if (!store) return send({ do: "load" });
    if (saveTimer) saveNow();
    drawAll();
  }

  return { mount, receive, save: saveTab };
})();
window.onApiClient = (message) => ApiClient.receive(message);
