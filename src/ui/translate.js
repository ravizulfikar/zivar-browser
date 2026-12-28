// Puts the translation of a page in the place of its text, and the text back again.
// It runs in the page only after the person asked for a translation. Zivar translates on this
// computer: the texts go to Zivar's own window and never to a server.
(() => {
  "use strict";
  const { token, to } = OPTIONS;
  window.__zvTranslate?.stop();

  const SKIP = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "CODE", "PRE", "KBD", "SAMP", "VAR", "TEXTAREA", "SELECT", "SVG", "MATH", "CANVAS", "VIDEO", "AUDIO", "IFRAME", "OBJECT", "EMBED"]);
  // The engine knows these as tags without an end.
  const ALONE = { BR: "br", WBR: "wbr" };
  const BATCH = 1500;
  const LONGEST = 5000;
  const AT_ONCE = 3;
  // A text that the page changes again and again, such as a clock, is left alone after this.
  const PATIENCE = 5;

  /** The unit that a text node belongs to. */
  const unitOf = new Map();
  /** The units near the edge of the screen are translated once they come closer. */
  const waiting = new Map();
  const changes = new WeakMap();
  const units = new Set();
  const asked = new Map();
  let queue = [];
  let lastBatch = 0;
  let stopped = false;
  let timer = 0;
  const roots = new Set();
  const oldLang = document.documentElement.getAttribute("lang");

  const hasWords = (text) => /\p{L}{2}|[\p{Script=Han}\p{Script=Hangul}\p{Script=Hiragana}\p{Script=Katakana}]/u.test(text);
  const isLeftOut = (el) => SKIP.has(el.tagName.toUpperCase()) || el.translate === false || el.isContentEditable
    || /(^|\s)(notranslate|material-icons|material-symbols)/.test(el.getAttribute("class") || "");
  const isInline = (el) => el.tagName in ALONE || el.tagName === "IMG" || getComputedStyle(el).display === "inline";

  /** Whether everything in it is part of one line of text. */
  function isLine(node) {
    if (node.nodeType !== 1) return true;
    if (!isInline(node) || node.shadowRoot) return false;
    if (isLeftOut(node)) return true;
    for (const child of node.childNodes) if (!isLine(child)) return false;
    return true;
  }

  const wordsIn = (node) => node.nodeType === 3 ? hasWords(node.data)
    : node.nodeType === 1 && !isLeftOut(node) && [...node.childNodes].some(wordsIn);

  function texts(node, list = []) {
    if (node.nodeType === 3) list.push(node);
    else if (node.nodeType === 1 && !isLeftOut(node)) for (const child of node.childNodes) texts(child, list);
    return list;
  }

  // ---- Finding what to translate ----
  function collect(el) {
    if (isLeftOut(el)) return;
    if (el.shadowRoot) {
      watch(el.shadowRoot);
      collectIn(el.shadowRoot);
    }
    if (el.tagName === "INPUT") {
      const isButton = ["submit", "button", "reset"].includes(el.type);
      // The value of a button with a name goes to the website.
      if (isButton && !el.name) addAttribute(el, "value");
    }
    if (el.getAttribute("placeholder")) addAttribute(el, "placeholder");
    collectIn(el);
  }

  function collectIn(parent) {
    let run = [];
    const finish = () => {
      while (run.length && !wordsIn(run[0])) run.shift();
      while (run.length && !wordsIn(run[run.length - 1])) run.pop();
      if (run.length) addRun(parent, run);
      run = [];
    };
    for (const child of [...parent.childNodes]) {
      if (child.nodeType === 3) run.push(child);
      else if (child.nodeType !== 1) finish();
      else if (isLine(child)) run.push(child);
      else {
        finish();
        collect(child);
      }
    }
    finish();
  }

  function addRun(parent, nodes) {
    const all = nodes.flatMap((node) => texts(node));
    const known = new Set(all.map((text) => unitOf.get(text)));
    if (known.size === 1 && !known.has(undefined)) return;
    // Something new came into a line that was already translated.
    for (const unit of known) if (unit) undo(unit);
    if (all.some((text) => (changes.get(text) || 0) >= PATIENCE)) return;
    const unit = { parent, nodes, texts: new Map(all.map((text) => [text, text.data])) };
    for (const text of all) unitOf.set(text, unit);
    wait(unit, parent instanceof ShadowRoot ? parent.host : parent);
  }

  function addAttribute(el, name) {
    const text = el.getAttribute(name) || "";
    const key = name + ":";
    const units = waitingAttributes.get(el) || waitingAttributes.set(el, {}).get(el);
    if (units[key] || !hasWords(text)) return;
    units[key] = { el, name, old: text };
    wait(units[key], el);
  }
  const waitingAttributes = new WeakMap();

  function wait(unit, el) {
    units.add(unit);
    // An element without a box of its own never comes into view.
    while (el.parentElement && getComputedStyle(el).display === "contents") el = el.parentElement;
    unit.seenBy = el;
    if (!waiting.has(el)) waiting.set(el, new Set());
    waiting.get(el).add(unit);
    view.observe(el);
  }

  const view = new IntersectionObserver((entries) => {
    for (const { isIntersecting, target } of entries) {
      if (!isIntersecting) continue;
      view.unobserve(target);
      queue.push(...(waiting.get(target) || []));
      waiting.delete(target);
    }
    send();
  }, { rootMargin: "800px" });

  // ---- Asking for a translation ----
  const escape = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  const unescape = (text) => text.replace(/&(lt|gt|quot|apos|nbsp|amp|#(\d+));/g, (_, name, code) =>
    code ? String.fromCodePoint(code) : { lt: "<", gt: ">", quot: '"', apos: "'", nbsp: "\u00a0", amp: "&" }[name]);

  /** The line as HTML that only has numbers for its elements. */
  function write(unit) {
    if (unit.el) return escape(unit.old);
    unit.elements = [];
    const inner = (node) => {
      if (node.nodeType === 3) return escape(node.data.replace(/\s+/g, " "));
      if (node.nodeType !== 1) return "";
      const number = unit.elements.push(node) - 1;
      if (node.tagName in ALONE) return `<${ALONE[node.tagName]} i="${number}">`;
      if (!wordsIn(node)) return `<img i="${number}">`;
      return `<b i="${number}">${[...node.childNodes].map(inner).join("")}</b>`;
    };
    return unit.nodes.map(inner).join("");
  }

  function send() {
    while (!stopped && queue.length && asked.size < AT_ONCE) {
      const batch = [];
      const lines = [];
      for (let length = 0; queue.length && length < BATCH;) {
        const unit = queue.shift();
        if (!units.has(unit)) continue;
        const line = write(unit).trim();
        if (line.length > LONGEST) continue;
        batch.push(unit);
        lines.push(line);
        length += line.length;
      }
      if (!batch.length) return;
      asked.set(++lastBatch, batch);
      window.ipc.postMessage(JSON.stringify({ type: "translate", token, batch: lastBatch, lines }));
    }
  }

  // ---- Putting it in ----
  /** The answer as a tree: strings, and `[number, children]` for elements. */
  function read(html) {
    const top = [];
    const open = [top];
    for (const [, tag, text] of html.matchAll(/(<[^>]*>)|([^<]+)/g)) {
      const list = open[open.length - 1];
      if (text) list.push(unescape(text));
      else if (tag.startsWith("</")) {
        if (open.length > 1) open.pop();
      } else {
        const item = [Number(/i="(\d+)"/.exec(tag)?.[1] ?? -1), []];
        list.push(item);
        if (/^<b[ >]/.test(tag)) open.push(item[1]);
      }
    }
    return top;
  }

  const textIn = (list) => list.map((item) => typeof item === "string" ? item : textIn(item[1])).join("");

  /** The engine sometimes leaves a link empty and puts its words right after it. */
  function fillEmpty(list, unit) {
    list.forEach((item, at) => {
      if (typeof item === "string") return;
      const el = unit.elements[item[0]];
      if (!el || !wordsIn(el)) return;
      fillEmpty(item[1], unit);
      if (textIn(item[1]).trim()) return;
      const after = list[at + 1];
      const word = typeof after === "string" && /^(\s*)([\p{L}\p{N}'’-]+)/u.exec(after);
      if (!word) return;
      list[at + 1] = after.slice(word[0].length);
      if (word[1] && at > 0 && typeof list[at - 1] === "string") list[at - 1] += word[1];
      item[1] = [word[2]];
    });
  }

  function put(unit, html) {
    if (unit.el) {
      unit.now = unescape(html);
      unit.el.setAttribute(unit.name, unit.now);
      return;
    }
    if (!unit.nodes.every((node) => node.parentNode === unit.parent)) return;
    const first = [...unit.texts.values()][0];
    const last = [...unit.texts.values()].at(-1);
    const tree = read(html.trim());
    fillEmpty(tree, unit);
    if (/^\s/.test(first) && unit.nodes[0].nodeType === 3) tree.unshift(" ");
    if (/\s$/.test(last) && unit.nodes.at(-1).nodeType === 3) tree.push(" ");

    unit.now = new Map();
    unit.added = [];
    unit.order = new Map();
    const used = new Set();
    // All nodes of the page stay where its own scripts expect them. Only their order can change.
    const build = (parent, old, items, end) => {
      unit.order.set(parent, old);
      const spare = old.filter((node) => node.nodeType === 3);
      const now = [];
      for (const item of items) {
        if (typeof item === "string") {
          if (typeof now.at(-1) === "string") now.push(now.pop() + item);
          else now.push(item);
          continue;
        }
        let el = unit.elements[item[0]];
        if (!el) {
          now.push(textIn(item[1]));
          continue;
        }
        if (used.has(el)) {
          // One element became two parts of the sentence.
          el = el.cloneNode(false);
          el.removeAttribute("id");
          unit.added.push(el);
          el.append(textIn(item[1]));
        } else {
          used.add(el);
          if (wordsIn(el)) build(el, [...el.childNodes], item[1], null);
        }
        now.push(el);
      }
      const nodes = now.map((part) => {
        if (typeof part !== "string") return part;
        let text = spare.shift();
        if (!text) {
          text = document.createTextNode("");
          unit.added.push(text);
        }
        unit.now.set(text, part);
        return text;
      });
      for (const text of spare) unit.now.set(text, "");
      // What the answer does not have stays at the end, so that nothing of the page gets lost.
      const rest = old.filter((node) => !nodes.includes(node) && !(node.nodeType === 1 && used.has(node)));
      for (const node of rest) if (node.nodeType === 1 && !used.has(node)) for (const text of texts(node)) unit.now.set(text, "");
      arrange(parent, [...nodes, ...rest], end);
    };
    build(unit.parent, unit.nodes, tree, unit.nodes.at(-1).nextSibling);
    for (const [text, data] of unit.now) if (text.data !== data) text.data = data;
  }

  /** Moves only what is not in its place yet, because moving restarts what is inside. */
  function arrange(parent, nodes, end) {
    const own = new Set(nodes);
    let at = nodes.find((node) => node.parentNode === parent) || end;
    while (at && at !== end && own.has(at.previousSibling)) at = at.previousSibling;
    for (const node of nodes) {
      if (node === at) at = at.nextSibling;
      else parent.insertBefore(node, at);
    }
  }

  function undo(unit) {
    if (!units.delete(unit)) return;
    waiting.get(unit.seenBy)?.delete(unit);
    if (unit.el) {
      delete waitingAttributes.get(unit.el)?.[unit.name + ":"];
      if (unit.now !== undefined && unit.el.getAttribute(unit.name) === unit.now) unit.el.setAttribute(unit.name, unit.old);
      return;
    }
    for (const text of unit.texts.keys()) unitOf.delete(text);
    if (!unit.now) return;
    for (const node of unit.added) node.remove();
    // The page may have changed or removed some of it in the meantime. That stays.
    for (const [text, old] of unit.texts) if (text.data === unit.now.get(text)) text.data = old;
    for (const [parent, nodes] of unit.order) {
      const left = nodes.filter((node) => node.parentNode === parent);
      if (left.length === nodes.length) arrange(parent, left, parent === unit.parent ? afterAll(left) : null);
    }
  }

  function afterAll(nodes) {
    const own = new Set(nodes);
    let last = nodes[0];
    for (let at = last; at; at = at.nextSibling) if (own.has(at)) last = at;
    return last.nextSibling;
  }

  // ---- Following the page ----
  const watcher = new MutationObserver(notice);
  const watch = (root) => watcher.observe(root, { childList: true, characterData: true, subtree: true, attributes: true, attributeFilter: ["placeholder"] });

  function notice(records) {
    for (const { type, target, addedNodes } of records) {
      if (type === "characterData") {
        const unit = unitOf.get(target);
        if (unit?.now && target.data === unit.now.get(target)) continue;
        changes.set(target, (changes.get(target) || 0) + 1);
        if (unit) {
          unit.texts.set(target, target.data);
          undo(unit);
        }
        if (target.parentNode) roots.add(unit?.parent || target.parentNode);
      } else if (type === "attributes") {
        const unit = waitingAttributes.get(target)?.["placeholder:"];
        if (unit && target.getAttribute("placeholder") === unit.now) continue;
        if (unit) {
          units.delete(unit);
          delete waitingAttributes.get(target)["placeholder:"];
        }
        roots.add(target);
      } else if (addedNodes.length) roots.add(target);
    }
    if (roots.size && !timer) timer = setTimeout(look, 150);
  }

  function look() {
    timer = 0;
    const found = [...roots];
    roots.clear();
    for (let root of found) {
      if (!root.isConnected || stopped) continue;
      // A new word belongs to the whole line around it.
      while (root.parentElement && root.nodeType === 1 && isInline(root)) root = root.parentElement;
      if (root.nodeType === 1 && root.closest("pre, code, [translate=no], .notranslate")) continue;
      if (root.nodeType === 1) collect(root);
      else collectIn(root);
    }
  }

  /** Changes the page without noticing it as a change of the page itself. */
  function quietly(change) {
    notice(watcher.takeRecords());
    change();
    watcher.takeRecords();
  }

  const done = (batch, lines) => {
    const list = asked.get(batch);
    asked.delete(batch);
    if (stopped || !list) return;
    quietly(() => list.forEach((unit, at) => {
      if (units.has(unit) && lines[at]) put(unit, lines[at]);
    }));
    send();
  };

  const stop = () => {
    if (stopped) return;
    stopped = true;
    clearTimeout(timer);
    view.disconnect();
    watcher.disconnect();
    for (const unit of [...units].reverse()) undo(unit);
    if (oldLang === null) document.documentElement.removeAttribute("lang");
    else document.documentElement.setAttribute("lang", oldLang);
    delete window.__zvTranslate;
  };

  Object.defineProperty(window, "__zvTranslate", { value: { token, done, stop }, configurable: true });
  document.documentElement.setAttribute("lang", to);
  if (document.body) collect(document.body);
  watch(document.documentElement);
})();
