// Runs in a world of its own on the page, so the page cannot see or change it.
// Called with a step and its arguments. Answers with plain data, or `{ error }`.
(function (step, args) {
  const MAX_NAME = 160;
  const CLICKABLE_ROLES = new Set(["button", "link", "checkbox", "radio", "tab", "menuitem", "menuitemcheckbox",
    "menuitemradio", "option", "switch", "combobox", "textbox", "searchbox", "slider", "spinbutton", "treeitem"]);
  const SKIP = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "HEAD", "META", "LINK", "OBJECT", "EMBED"]);
  const SET_BY_VALUE = new Set(["date", "time", "datetime-local", "month", "week", "color", "range"]);
  const NOT_TEXT = new Set(["checkbox", "radio", "button", "submit", "reset", "image", "file", "hidden"]);

  // Refs carry a mark of this document, so one from an earlier page never hits another element.
  const state = (globalThis.zivarAgent ??= {
    mark: Math.random().toString(36).slice(2, 5).padEnd(3, "0"),
    next: 1,
    byRef: new Map(),
    byElement: new WeakMap(),
  });

  const clean = (text) => (text || "").replace(/\s+/g, " ").trim();
  const short = (text, max = MAX_NAME) => {
    text = clean(text);
    return text.length > max ? text.slice(0, max - 1) + "…" : text;
  };
  const fail = (error) => { throw { zivar: error }; };

  function refOf(el) {
    let ref = state.byElement.get(el);
    if (!ref) {
      ref = state.mark + state.next++;
      state.byElement.set(el, ref);
      state.byRef.set(ref, new WeakRef(el));
    }
    return ref;
  }

  function find(ref) {
    const el = state.byRef.get(String(ref))?.deref();
    if (!el || !el.isConnected) fail(`Nothing on this page has the ref "${ref}" now. Read the page again to get new refs.`);
    return el;
  }

  const styleOf = (el) => el.ownerDocument.defaultView.getComputedStyle(el);
  const parentOf = (node) => node.assignedSlot || node.parentNode || node.host || null;

  function isShown(el) {
    if (el.checkVisibility({ visibilityProperty: true })) return true;
    return styleOf(el).display === "contents";
  }

  const isEditable = (el) => el.isContentEditable && !(el.parentElement && el.parentElement.isContentEditable);

  function roleOf(el) {
    const role = (el.getAttribute("role") || "").trim().split(/\s+/)[0];
    if (CLICKABLE_ROLES.has(role)) return role;
    switch (el.tagName) {
      case "A": return el.hasAttribute("href") ? "link" : "";
      case "BUTTON": case "SUMMARY": return "button";
      case "SELECT": return "select";
      case "TEXTAREA": return "textbox";
      case "INPUT":
        if (el.type === "hidden") return "";
        if (["button", "submit", "reset", "image"].includes(el.type)) return "button";
        if (["checkbox", "radio"].includes(el.type)) return el.type;
        if (el.type === "file") return "file picker";
        return SET_BY_VALUE.has(el.type) ? `${el.type} field` : "textbox";
    }
    if (isEditable(el)) return "textbox";
    return "";
  }

  // Many pages make plain elements clickable. The hand cursor gives them away.
  function isPlainClickable(el) {
    if (el.tagName === "LABEL" || el.tagName === "BODY" || el.tagName === "HTML") return false;
    if (el.hasAttribute("onclick")) return true;
    if (styleOf(el).cursor !== "pointer") return false;
    const parent = el.parentElement;
    return !parent || styleOf(parent).cursor !== "pointer";
  }

  // The words of a label, without what is in the field that it holds.
  function textAround(node, field) {
    if (node === field) return "";
    if (node.nodeType === 3) return node.data;
    if (!node.contains(field)) return node.innerText || "";
    return [...node.childNodes].map((child) => textAround(child, field)).join(" ");
  }

  function nameOf(el) {
    const labelledBy = (el.getAttribute("aria-labelledby") || "").split(/\s+/).filter(Boolean)
      .map((id) => el.getRootNode().getElementById?.(id)?.textContent || "").join(" ");
    const labels = el.labels ? [...el.labels].map((l) => textAround(l, el)).join(" ") : "";
    const isButton = el.tagName === "INPUT" && ["button", "submit", "reset"].includes(el.type);
    const isField = ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName) || isEditable(el);
    const images = () => [...el.querySelectorAll("img[alt], svg[aria-label], svg title")]
      .map((i) => i.getAttribute("alt") || i.getAttribute("aria-label") || i.textContent).join(" ");
    for (const text of [
      labelledBy, el.getAttribute("aria-label"), labels, isButton ? el.value : "", el.getAttribute("alt"),
      isField ? "" : el.innerText, isField ? "" : images(),
      el.getAttribute("placeholder"), el.getAttribute("aria-placeholder"), el.getAttribute("title"), el.getAttribute("name"),
    ]) {
      if (clean(text)) return short(text);
    }
    return "";
  }

  // Never tells what is typed into fields for passwords and payment cards.
  const isSecret = (el) => el.type === "password" || /\bcc-(number|csc|exp)|one-time-code|password/.test(el.autocomplete || "");

  function valueOf(el) {
    if (el.tagName === "SELECT") return [...el.selectedOptions].map((o) => clean(o.label)).join(", ");
    const text = "value" in el ? el.value : el.innerText;
    if (isSecret(el)) return text ? "(filled in, hidden)" : "";
    return short(text, 300);
  }

  function describe(el, role) {
    let line = `[${refOf(el)}] ${role}`;
    const name = nameOf(el);
    if (name) line += ` ${JSON.stringify(name)}`;
    const facts = [];
    if (/textbox|searchbox|field|select|spinbutton|slider|combobox/.test(role)) {
      const value = valueOf(el);
      if (value) facts.push(`value ${JSON.stringify(value)}`);
    }
    if (el.checked || el.getAttribute("aria-checked") === "true") facts.push("checked");
    if (el.getAttribute("aria-selected") === "true") facts.push("selected");
    if (el.getAttribute("aria-expanded") === "true") facts.push("open");
    if (el.getAttribute("aria-expanded") === "false") facts.push("closed");
    if (el.matches(":disabled") || el.getAttribute("aria-disabled") === "true") facts.push("disabled");
    if (el.required) facts.push("required");
    if (role === "link" && el.href) {
      const url = el.href.startsWith(location.origin + "/") ? el.href.slice(location.origin.length) : el.href;
      if (!url.startsWith("javascript:")) facts.push(short(url, 200));
    }
    if (el.tagName === "SELECT") {
      const options = [...el.options].slice(0, 30).map((o) => clean(o.label));
      facts.push(`options: ${options.join("; ")}${el.options.length > 30 ? "; …" : ""}`);
    }
    return facts.length ? `${line} (${facts.join(", ")})` : line;
  }

  function readPage(root) {
    const lines = [];
    let line = "";
    const flush = () => {
      const text = line.replace(/\s+/g, " ").replace(/^[\s|]+$/, "").trim();
      if (text) lines.push(text);
      line = "";
    };
    const children = (node) => {
      if (node.tagName === "SLOT") {
        const assigned = node.assignedNodes();
        if (assigned.length) return assigned;
      }
      return (node.shadowRoot || node).childNodes;
    };
    const walkAll = (node) => { for (const child of children(node)) walk(child); };

    function walk(node) {
      if (node.nodeType === 3) {
        line += node.data;
        return;
      }
      if (node.nodeType !== 1 || SKIP.has(node.tagName) || !isShown(node)) return;
      const tag = node.tagName.toUpperCase();
      if (tag === "SVG") return;
      if (tag === "BR" || tag === "HR") return flush();
      if (tag === "IMG") {
        const alt = short(node.alt);
        if (alt) line += ` image ${JSON.stringify(alt)} `;
        return;
      }
      if (tag === "CANVAS" || tag === "VIDEO") {
        line += ` [${refOf(node)}] ${tag.toLowerCase()} `;
        return;
      }
      if (tag === "IFRAME" || tag === "FRAME") {
        const r = node.getBoundingClientRect();
        if (r.width < 10 || r.height < 10) return;
        flush();
        let body = null;
        try { body = node.contentDocument?.body; } catch (_) {}
        if (body) {
          walkAll(body);
        } else {
          line += `[${refOf(node)}] frame from another site ${JSON.stringify(short(node.title || node.src))} (its text cannot be read; use a screenshot and click by position)`;
        }
        return flush();
      }

      const role = roleOf(node);
      if (role) {
        // Things that sit in a line of text stay in that line.
        const inline = styleOf(node).display.startsWith("inline");
        if (!inline) flush();
        line += ` ${describe(node, role)} `;
        if (!inline) flush();
        return;
      }
      const display = styleOf(node).display;
      const isCell = display === "table-cell";
      const isBlock = !isCell && !display.startsWith("inline") && display !== "contents";
      if (isBlock) flush();
      if (/^H[1-6]$/.test(tag)) line += "#".repeat(Number(tag[1])) + " ";
      else if (tag === "LI") line += "- ";
      if (isPlainClickable(node)) {
        const inner = node.querySelector("a[href], button, input, select, textarea, [role]");
        if (!inner) {
          line += ` ${describe(node, "clickable")} `;
          if (isBlock) flush();
          return;
        }
        line += ` [${refOf(node)}] clickable `;
      }
      walkAll(node);
      if (isCell) line += " | ";
      if (isBlock) flush();
    }

    if (root) walk(root);
    else if (document.body) walkAll(document.body);
    flush();
    return lines.join("\n");
  }

  // Where the element is in the window, through any frames around it.
  function boxOf(el) {
    const r = el.getBoundingClientRect();
    let [x, y] = [r.left, r.top];
    for (let view = el.ownerDocument.defaultView; view !== globalThis.window && view.frameElement; view = view.parent) {
      const frame = view.frameElement;
      const f = frame.getBoundingClientRect();
      x += f.left + frame.clientLeft;
      y += f.top + frame.clientTop;
    }
    return { x, y, width: r.width, height: r.height, dx: x - r.left, dy: y - r.top };
  }

  const holds = (outer, inner) => {
    for (let n = inner; n; n = parentOf(n)) if (n === outer) return true;
    return false;
  };

  function hitAt(el, x, y) {
    let hit = el.ownerDocument.elementFromPoint(x, y);
    while (hit && hit.shadowRoot) {
      const inner = hit.shadowRoot.elementFromPoint(x, y);
      if (!inner || inner === hit) break;
      hit = inner;
    }
    return hit;
  }

  // Scrolls to the element and gives a point on it that a click would really reach.
  function pointOn(el) {
    if (el.matches(":disabled")) fail("This is disabled right now.");
    // Styled checkboxes hide the real one and show their label instead.
    const small = () => { const r = el.getBoundingClientRect(); return r.width < 3 || r.height < 3 || !isShown(el); };
    if (small() && el.labels && el.labels.length) el = el.labels[0];
    if (small()) fail("This is on the page but not visible right now.");
    el.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
    const box = boxOf(el);
    const view = el.ownerDocument.defaultView;
    let cover = null;
    // A link that wraps over two lines has a middle that is not part of it.
    const rects = [el.getBoundingClientRect(), ...el.getClientRects()];
    for (const r of rects.slice(0, 6)) {
      for (const [fx, fy] of [[0.5, 0.5], [0.2, 0.5], [0.8, 0.5], [0.5, 0.2], [0.5, 0.8]]) {
        const x = r.left + r.width * fx;
        const y = r.top + r.height * fy;
        if (x < 0 || y < 0 || x >= view.innerWidth || y >= view.innerHeight) continue;
        const hit = hitAt(el, x, y);
        if (!hit) continue;
        const label = hit.closest?.("label");
        if (holds(el, hit) || holds(hit, el) || (label && label.control === el)) {
          return { x: x + box.dx, y: y + box.dy };
        }
        cover = hit;
      }
    }
    if (cover) fail(`Something covers it: ${cover.tagName.toLowerCase()} ${JSON.stringify(short(cover.innerText || cover.id || "", 80))}. Close or scroll past that first.`);
    fail("It is outside the visible part of the page.");
  }

  function editableIn(el) {
    const canType = (e) => e.tagName === "TEXTAREA" || (e.tagName === "INPUT" && !NOT_TEXT.has(e.type)) || e.isContentEditable;
    if (el.tagName === "LABEL" && el.control) el = el.control;
    if (!canType(el)) el = [...el.querySelectorAll("input, textarea, [contenteditable]")].find((e) => canType(e) && isShown(e)) || el;
    if (el.type === "file") fail("Choosing a file is something only the person can do. Ask them to do it in Zivar.");
    if (!canType(el)) fail("Text cannot be typed here. Pick a textbox.");
    if (el.matches(":disabled") || el.readOnly) fail("This field does not accept text right now.");
    return el;
  }

  function change(el, value) {
    const proto = Object.getPrototypeOf(el);
    Object.getOwnPropertyDescriptor(proto, "value").set.call(el, value);
    el.dispatchEvent(new Event("input", { bubbles: true, composed: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  }

  function scrollerAt(el) {
    for (let n = el; n; n = parentOf(n)) {
      if (n.nodeType !== 1 || n === document.body || n === document.documentElement) continue;
      const s = styleOf(n);
      if ((n.scrollHeight > n.clientHeight + 4 && /auto|scroll/.test(s.overflowY))
        || (n.scrollWidth > n.clientWidth + 4 && /auto|scroll/.test(s.overflowX))) return n;
    }
    return document.scrollingElement || document.documentElement;
  }

  const position = (el) => {
    const room = el.scrollHeight - el.clientHeight;
    return room < 4 ? "everything is visible" : `at ${Math.round((el.scrollTop / room) * 100)}% from the top`;
  };

  const steps = {
    read({ ref }) {
      const text = readPage(ref ? find(ref) : null);
      return { title: document.title, url: location.href, text, scroll: position(document.scrollingElement || document.documentElement) };
    },
    point({ ref }) {
      const el = find(ref);
      if (el.tagName === "SELECT") fail("Use select_option for this list.");
      if (el.type === "file") fail("Choosing a file is something only the person can do. Ask them to do it in Zivar.");
      const name = roleOf(el) || "element";
      return { ...pointOn(el), what: `${name} ${JSON.stringify(nameOf(el))}` };
    },
    // Puts the cursor in a field, with its old text selected when that must go.
    focus({ ref, clear }) {
      const el = editableIn(find(ref));
      el.focus();
      if (!holds(el, el.getRootNode().activeElement)) fail("The field did not take the cursor. Click it first, then try again.");
      if (el.isContentEditable) {
        const selection = el.ownerDocument.getSelection();
        selection.selectAllChildren(el);
        if (!clear) selection.collapseToEnd();
      } else if (clear) {
        el.select();
      } else {
        try { el.setSelectionRange(el.value.length, el.value.length); } catch (_) {}
      }
      return { empty: !(el.isContentEditable ? el.textContent : el.value) };
    },
    // Fields with a picker, such as dates, take a whole value instead of keys.
    set({ ref, text }) {
      const el = editableIn(find(ref));
      if (el.tagName !== "INPUT" || !SET_BY_VALUE.has(el.type)) return { set: false };
      change(el, text);
      if (el.value !== text && el.type !== "range") fail(`A ${el.type} field needs another format, for example 2026-12-31 for a date or 14:30 for a time.`);
      return { set: true };
    },
    value({ ref }) {
      return { value: valueOf(editableIn(find(ref))) };
    },
    select({ ref, option }) {
      const el = find(ref);
      if (el.tagName !== "SELECT") fail("This is not a select list. Click it, read the page again, then click the option.");
      if (el.matches(":disabled")) fail("This is disabled right now.");
      const wanted = clean(option).toLowerCase();
      const options = [...el.options];
      const match = options.find((o) => clean(o.label).toLowerCase() === wanted) || options.find((o) => o.value === option)
        || options.find((o) => clean(o.label).toLowerCase().includes(wanted));
      if (!match || !wanted) fail(`There is no such option. The options are: ${options.slice(0, 50).map((o) => clean(o.label)).join("; ")}`);
      if (match.disabled) fail("That option is disabled.");
      el.focus();
      change(el, match.value);
      match.selected = true;
      return { value: valueOf(el) };
    },
    scroll({ ref, direction }) {
      const from = ref ? find(ref) : document.elementFromPoint(innerWidth / 2, innerHeight / 2);
      const page = document.scrollingElement || document.documentElement;
      const el = !ref && page.scrollHeight > page.clientHeight + 4 ? page : scrollerAt(from);
      const [w, h] = [el.clientWidth * 0.85, el.clientHeight * 0.85];
      const [left, top] = { up: [0, -h], down: [0, h], left: [-w, 0], right: [w, 0], top: [0, -1e9], bottom: [0, 1e9] }[direction];
      el.scrollBy({ left, top, behavior: "instant" });
      return { scroll: position(el) };
    },
    has({ text }) {
      return { found: clean(document.body?.innerText).toLowerCase().includes(clean(text).toLowerCase()) };
    },
    view() {
      return { width: innerWidth, height: innerHeight, left: scrollX, top: scrollY, ratio: devicePixelRatio };
    },
  };

  try {
    if (args.site && args.site !== location.host) fail("This tab moved to another website that was not shared with you.");
    return steps[step](args);
  } catch (e) {
    return { error: e && e.zivar ? e.zivar : `The page could not do this: ${e}` };
  }
})
