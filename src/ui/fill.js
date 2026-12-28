// Runs in every page. Tells the browser when a page asks for a login, when the person sends one, and
// when they click a field that Zivar can fill in. It never learns what is saved: the list of logins
// and details is drawn by the toolbar, and only what the person picked comes here.
(function () {
  if (window !== window.top || window.__zivarFill || !/^https?:$/.test(location.protocol) || location.hostname.startsWith("rustbrowser.")) return;

  const TEXT_TYPES = new Set(["text", "email", "tel", "url", "number", "search", ""]);
  const MAX_TRIES = 12;
  const SENDS = "button:not([type=button]):not([type=reset]), input[type=submit], input[type=image]";
  const setText = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
  const setArea = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set;
  const setPick = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set;
  const post = window.ipc.postMessage.bind(window.ipc);
  const send = (what, more) => post(JSON.stringify({ type: "fill", what, ...more }));

  /** Fields for passwords, also after a button of the page made what is in them readable. */
  const secrets = new WeakSet();
  const reported = new WeakSet();
  /** The field with a list, and the form that it is in. */
  let current = null;
  let watched = 0;

  // ---- Reading a form ----

  function isShown(el) {
    const box = el.getBoundingClientRect();
    return box.width > 8 && box.height > 8 && getComputedStyle(el).visibility === "visible";
  }

  const isInput = (el) => el instanceof HTMLInputElement;
  const isUsable = (el) => !el.disabled && !el.readOnly && isShown(el);
  const tokens = (el) => (el.getAttribute("autocomplete") || "").toLowerCase().split(/\s+/).filter(Boolean);

  function isPassword(el) {
    if (!isInput(el)) return false;
    if (el.type === "password") secrets.add(el);
    if (!secrets.has(el)) return false;
    return !tokens(el).some((t) => t === "one-time-code" || t.startsWith("cc-")) && !/\b(cvv|cvc|csc|otp|pin)\b/i.test(words(el.name + " " + el.id));
  }

  /** The form around a field, or the page when it has none. */
  const scopeOf = (el) => el.form || el.getRootNode();

  function fieldsOf(scope) {
    const all = scope instanceof HTMLFormElement ? [...scope.elements] : [...scope.querySelectorAll("input, select, textarea")].filter((el) => !el.form);
    return all.filter((el) => el instanceof HTMLInputElement || el instanceof HTMLSelectElement || el instanceof HTMLTextAreaElement);
  }

  const isNameField = (el) => /^(user ?(name|id)?|login( ?(id|name|email))?|e ?mail( ?address)?|identifier|account( ?name)?|nama pengguna)$/.test(words(el.name)) || /^(user ?(name|id)?|login|identifier|e ?mail)$/.test(words(el.id));

  /** What the form asks for, when it is about a login: `{ form, username, password }`. */
  function loginOf(scope) {
    const inputs = fieldsOf(scope).filter(isInput);
    const passwords = inputs.filter((el) => isPassword(el) && isShown(el));
    const texts = inputs.filter((el) => TEXT_TYPES.has(el.type) && !secrets.has(el) && !tokens(el).some((t) => t === "one-time-code" || t.startsWith("cc-")));
    const marked = texts.find((el) => tokens(el).includes("username"));
    if (!passwords.length) {
      const shown = texts.filter(isUsable);
      const isLoginPage = /log-?in|sign-?in|masuk|auth|account|sso/i.test(location.pathname + location.hostname);
      const username = shown.find((el) => el === marked) || (isLoginPage && shown.length === 1 && isNameField(shown[0]) ? shown[0] : null);
      return username && { form: "user", username, password: null };
    }
    const before = texts.filter((el) => el.compareDocumentPosition(passwords[0]) & Node.DOCUMENT_POSITION_FOLLOWING);
    const shown = before.filter(isShown);
    const username = marked || [...shown].reverse().find((el) => el.type === "email" || isNameField(el)) || shown[shown.length - 1] || null;
    const isNew = passwords.length > 1 || tokens(passwords[0]).includes("new-password") || texts.filter(isShown).length > 3;
    return { form: isNew ? "new" : "login", username, password: passwordOf(passwords) };
  }

  /** The password that counts from now on, in a form that may ask for the old one and twice for the new one. */
  function passwordOf(passwords) {
    const fresh = passwords.find((el) => tokens(el).includes("new-password"));
    if (fresh || passwords.length === 1) return fresh || passwords[0];
    const [first, second] = passwords;
    return passwords.length === 2 && first.value === second.value ? first : second;
  }

  // ---- Reading what a field is for ----

  const BY_TOKEN = {
    name: "name", "given-name": "given", "family-name": "family", email: "email", tel: "phone", "tel-national": "phone",
    organization: "company", "street-address": "street", "address-line1": "street", "address-level4": "village", "address-level3": "district",
    "address-level2": "city", "address-level1": "province", "postal-code": "postal", country: "country", "country-name": "country",
  };
  const NEVER = /search|\bcari\b|captcha|\botp\b|verif|coupon|voucher|promo|kupon|\bcard\b|\bkartu\b|\bcvv\b|\bcvc\b|user ?name|nama pengguna|pass|sandi|\burl\b|website|subject|subjek|judul|message|pesan|quantity|jumlah/;
  // The first one that fits counts, so the narrow ones come first.
  const BY_WORDS = [
    ["email", /\be ?mail\b|\bsurel\b/],
    ["phone", /phone|\bmobile\b|\btelp?\b|telepon|\bno ?hp\b|\bhp\b|handphone|ponsel|whats ?app|\bwa\b/],
    ["postal", /post(al)? ?code|\bzip\b|zip ?code|kode ?pos/],
    ["country", /country|\bnegara\b/],
    ["province", /provinsi|province|\bpropinsi\b|^state$|state province/],
    ["village", /kelurahan|\bdesa\b|village/],
    ["district", /kecamatan|sub ?district|\bdistrict\b/],
    ["city", /\bkota\b|kabupaten|\bcity\b|\btown\b/],
    ["company", /company|perusahaan|organi[sz]ation|\binstansi\b/],
    ["given", /(first|given) ?name|nama depan/],
    ["family", /(last|family) ?name|surname|nama belakang/],
    ["street", /^(?!.*(line ?2|address ?2|alamat ?2|\bip\b)).*(address|alamat|\bstreet\b|\bjalan\b)/],
    ["name", /full ?name|your ?name|nama (lengkap|anda|penerima|pemesan|pelanggan)|recipient|penerima|customer ?name|^(nama|name)$/],
  ];

  /** Text as words: `billing_firstName` becomes `billing first name`. */
  function words(text) {
    return (text || "").replace(/([a-z])([A-Z])/g, "$1 $2").replace(/[^\p{L}\p{N}]+/gu, " ").trim().toLowerCase();
  }

  /** `{ kind, isSure }` for a field about the person, or `null`. */
  function kindOf(el) {
    if (isInput(el) && (!TEXT_TYPES.has(el.type) || el.type === "search" || secrets.has(el))) return null;
    const own = tokens(el).filter((t) => t !== "on" && t !== "off");
    if (own.length) {
      const known = own.find((t) => Object.hasOwn(BY_TOKEN, t));
      if (known) return { kind: BY_TOKEN[known], isSure: true };
      // The page says that it is something else, such as a card number.
      if (own.some((t) => /^(cc-|one-time|username|new-pass|current-pass|bday|sex|transaction|additional-name|address-line|honorific|nickname|url|photo|impp|language)/.test(t))) return null;
    }
    const label = el.labels && el.labels.length ? el.labels[0].innerText.slice(0, 80) : "";
    const texts = [el.name, el.id, label, el.getAttribute("aria-label"), el.getAttribute("placeholder")].map(words).filter(Boolean);
    if (el.type === "email") return { kind: "email", isSure: false };
    if (texts.some((text) => NEVER.test(text))) return null;
    for (const text of texts) {
      const found = BY_WORDS.find(([, pattern]) => pattern.test(text));
      if (found) return { kind: found[0], isSure: false };
    }
    return el.type === "tel" ? { kind: "phone", isSure: false } : null;
  }

  function detailsOf(scope) {
    return fieldsOf(scope).filter(isUsable).map((el) => ({ el, ...kindOf(el) })).filter((field) => field.kind);
  }

  /** Both parts of a name come from the whole one. */
  const savedAs = (kind) => kind === "given" || kind === "family" ? "name" : kind;

  // ---- Noticing logins ----

  function look() {
    for (const el of document.querySelectorAll("input[type=password]")) {
      if (reported.has(el) || !isPassword(el) || !isShown(el)) continue;
      const login = loginOf(scopeOf(el));
      if (!login || !login.password) continue;
      for (const field of fieldsOf(scopeOf(el))) if (secrets.has(field)) reported.add(field);
      send("form", { form: login.form });
      return;
    }
    // A page that asks for the name first says so itself, which is cheap to find.
    const name = document.querySelector("input[autocomplete~=username]");
    if (name && !reported.has(name) && isUsable(name)) {
      const login = loginOf(scopeOf(name));
      if (login && login.form === "user") {
        reported.add(name);
        send("form", { form: "user" });
      }
    }
  }

  let lookTimer = 0;
  function lookSoon() {
    if (!lookTimer) lookTimer = setTimeout(() => { lookTimer = 0; look(); }, 300);
  }

  function remember(scope) {
    const login = loginOf(scope);
    if (!login) return;
    const { form, username, password } = login;
    const typed = { form, username: username ? username.value : "", password: password ? password.value : "" };
    if (!typed.password && (form !== "user" || !typed.username)) return;
    send("typed", typed);
    if (password) watch(password);
  }

  /** Pages that never load another one just take the form away when the login worked. */
  function watch(password) {
    clearInterval(watched);
    const until = Date.now() + 20000;
    watched = setInterval(() => {
      const isGone = !password.isConnected || !isShown(password);
      if (isGone) send("done");
      if (isGone || Date.now() > until) clearInterval(watched);
    }, 500);
  }

  const targetOf = (event) => event.composedPath()[0];

  document.addEventListener("submit", (event) => remember(targetOf(event)), true);

  document.addEventListener("click", (event) => {
    const path = event.composedPath();
    const button = path.find((el) => el instanceof Element && el.matches("button, input[type=submit], input[type=button], input[type=image], [role=button], a"));
    if (button && !button.matches("a[href]:not([href^='#']):not([href^='javascript'])")) {
      const form = button.form || path.find((el) => el instanceof HTMLFormElement);
      const isPlain = button.type === "button" && form && form.querySelector(SENDS);
      const label = words([button.innerText, button.value, button.getAttribute("aria-label"), button.title].join(" "));
      // Others show the password or clear a field.
      if (!isPlain && label && !/^(show|hide|tampil|lihat|sembunyi)/.test(label)) remember(form || button.getRootNode());
    }
    const el = path[0];
    if (event.isTrusted && el instanceof HTMLElement && el.matches("input, textarea")) open(el, false);
  }, true);

  document.addEventListener("keydown", (event) => {
    if (!event.isTrusted) return;
    const el = targetOf(event);
    if (!(el instanceof HTMLElement) || !el.matches("input, textarea")) return;
    if (event.key === "Enter" && isInput(el)) remember(scopeOf(el));
    if (event.key === "ArrowDown" && !event.altKey && !event.ctrlKey && isInput(el) && open(el, true)) event.preventDefault();
    if (event.key === "Escape") close();
  }, true);

  // ---- The list under a field ----

  function open(el, byKey) {
    if (!isInput(el) && !(el instanceof HTMLTextAreaElement) || el.disabled || el.readOnly) return false;
    const scope = scopeOf(el);
    const login = loginOf(scope);
    let kinds = null;
    if (login && login.form !== "new" && (el === login.username || el === login.password)) kinds = [];
    else {
      const details = detailsOf(scope);
      const own = details.find((field) => field.el === el);
      const all = new Set(details.map((field) => savedAs(field.kind)));
      // One field alone is often a newsletter or a filter.
      if (own && (own.isSure || all.size > 1)) kinds = [...all];
    }
    if (!kinds) {
      close();
      return false;
    }
    current = { el, scope };
    const box = el.getBoundingClientRect();
    send("field", { x: box.left, y: box.top, width: box.width, height: box.height, kinds, by_key: byKey });
    return true;
  }

  function close() {
    if (!current) return;
    current = null;
    send("left");
  }

  // Going to the list itself also takes the focus, but then the page as a whole loses it.
  document.addEventListener("focusout", () => setTimeout(() => {
    if (current && document.hasFocus() && !current.el.matches(":focus")) close();
  }), true);
  document.addEventListener("input", (event) => { if (event.isTrusted) close(); }, true);
  window.addEventListener("scroll", close, { capture: true, passive: true });
  window.addEventListener("resize", close, { passive: true });

  // ---- Filling in ----

  function tell(el) {
    for (const type of ["input", "change"]) el.dispatchEvent(new Event(type, { bubbles: true, composed: true }));
  }

  function put(el, value) {
    if (el.maxLength > 0 && value.length > el.maxLength) return;
    (el instanceof HTMLTextAreaElement ? setArea : setText).call(el, value);
    tell(el);
  }

  const countryNames = (code) => ["en", "id"].map((language) => {
    try { return words(new Intl.DisplayNames([language], { type: "region" }).of(code)); } catch { return ""; }
  });

  /** Picks the choice that means the same. `false` when there is none, perhaps not yet. */
  function pick(el, kind, value) {
    const wanted = words(value);
    const plain = (text) => words(text).replace(/^(provinsi|kota|kabupaten|kab|kecamatan|kec|kelurahan|kel|desa|daerah khusus ibukota|dki) /, "");
    const options = [...el.options].filter((option) => option.value && !option.disabled);
    const option = options.find((o) => words(o.text) === wanted || words(o.value) === wanted)
      || kind === "country" && options.find((o) => /^[A-Za-z]{2}$/.test(o.value) && countryNames(o.value.toUpperCase()).includes(wanted))
      || options.find((o) => plain(o.text) === plain(value));
    if (!option) return false;
    if (el.value !== option.value) {
      setPick.call(el, option.value);
      tell(el);
    }
    return true;
  }

  // Lists of cities often load only after the province was picked.
  function pickLater(fields, values, tries) {
    const left = fields.filter(({ el, kind }) => el.isConnected && !pick(el, kind, values[kind]));
    if (left.length && tries) setTimeout(() => pickLater(left, values, tries - 1), 500);
  }

  function login({ username, password, byItself }) {
    const scope = !byItself && current ? current.scope : null;
    const forms = scope ? [scope] : [...document.querySelectorAll("input[type=password], input[autocomplete~=username]")].filter(isUsable).map(scopeOf);
    const found = forms.map(loginOf).find((form) => form && (form.form !== "new" || !byItself));
    if (!byItself) current = null;
    if (!found) return;
    const name = found.username;
    const isOther = name && name.value && name.value.trim().toLowerCase() !== username.toLowerCase();
    // What the person or the site already put there stays, unless the person picked a login.
    if (byItself && (isOther || found.password && found.password.value)) return;
    if (name && username && !name.readOnly && !name.disabled && name.value !== username) put(name, username);
    if (found.password) put(found.password, password);
  }

  function form(values) {
    if (!current) return;
    const { el: clicked, scope } = current;
    current = null;
    const parts = (values.name || "").split(/\s+/).filter(Boolean);
    const all = { ...values, given: parts.length > 1 ? parts.slice(0, -1).join(" ") : parts[0], family: parts.length > 1 ? parts[parts.length - 1] : "" };
    const lists = [];
    for (const field of detailsOf(scope)) {
      const { el, kind } = field;
      if (!all[kind]) continue;
      if (el instanceof HTMLSelectElement) {
        if (kind === "country" || el.selectedIndex <= 0 || !el.value) lists.push(field);
      } else if (el === clicked || !el.value.trim()) put(el, all[kind]);
    }
    pickLater(lists, all, MAX_TRIES);
  }

  Object.defineProperty(window, "__zivarFill", { value: Object.freeze({ login, form }) });

  function start() {
    look();
    new MutationObserver(lookSoon).observe(document.documentElement, { childList: true, subtree: true });
    document.addEventListener("focusin", lookSoon, true);
  }
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start, { once: true });
  else start();
})();
