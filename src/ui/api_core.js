// The parts of the API client that need no page: addresses, variables, code samples, imports and
// the JSON layout. api_client.js draws the panel.
const ApiCore = (() => {
  "use strict";

  const METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
  const RAW_TYPES = {
    json: "application/json",
    text: "text/plain",
    xml: "application/xml",
    html: "text/html",
    javascript: "application/javascript",
  };

  let lastId = 0;
  const newId = () => Date.now().toString(36) + (++lastId).toString(36) + Math.floor(Math.random() * 1e6).toString(36);
  const clone = (value) => JSON.parse(JSON.stringify(value));

  /** Rows of name and value: `on` says whether the row is used. */
  const row = (key = "", value = "", rest = {}) => ({ on: true, key, value, note: "", ...rest });

  function newRequest(rest = {}) {
    return {
      method: "GET",
      url: "",
      params: [],
      path: [],
      headers: [],
      auth: { type: "inherit" },
      body: { mode: "none", lang: "json", raw: "", form: [], fields: [], file: "", query: "", variables: "" },
      settings: { timeout: 60, redirects: true, verify: true },
      ...rest,
    };
  }

  const isUsed = (r) => r.on && r.key.trim() !== "";

  // ---- Variables ----

  const VARIABLE = /\{\{\s*([^{}\s][^{}]*?)\s*\}\}/g;

  function builtIn(name) {
    if (name === "$timestamp") return String(Math.floor(Date.now() / 1000));
    if (name === "$isoTimestamp") return new Date().toISOString();
    if (name === "$randomInt") return String(Math.floor(Math.random() * 1000));
    if (name === "$guid" || name === "$randomUUID") {
      const b = crypto.getRandomValues(new Uint8Array(16));
      b[6] = (b[6] & 15) | 64;
      b[8] = (b[8] & 63) | 128;
      const hex = Array.from(b, (n) => n.toString(16).padStart(2, "0")).join("");
      return hex.replace(/^(.{8})(.{4})(.{4})(.{4})/, "$1-$2-$3-$4-");
    }
    return undefined;
  }

  /** Later lists win over earlier ones. */
  function variableMap(...lists) {
    const map = new Map();
    for (const list of lists) for (const r of list || []) if (isUsed(r)) map.set(r.key.trim(), r.value);
    return map;
  }

  /** The value of a name. A value may itself use other variables. */
  function lookUp(name, vars, depth = 0) {
    if (!vars.has(name)) return builtIn(name);
    return depth > 8 ? vars.get(name) : fill(vars.get(name), vars, undefined, depth + 1);
  }

  /** Puts the values in. Names without a value stay as they are. */
  function fill(text, vars, encode = (value) => value, depth = 0) {
    return String(text ?? "").replace(VARIABLE, (whole, name) => {
      const value = lookUp(name, vars, depth);
      return value === undefined ? whole : encode(value);
    });
  }

  function missingVariables(text, vars) {
    const names = new Set();
    for (const [, name] of String(text ?? "").matchAll(VARIABLE)) {
      if (lookUp(name, vars) === undefined) names.add(name);
    }
    return [...names];
  }

  // ---- Addresses ----

  const outsideVariables = (text, change) =>
    text.split(/(\{\{[^{}]*\}\})/).map((part, i) => (i % 2 ? part : change(part))).join("");

  /** Encodes only what would change the meaning, so the address stays readable. */
  const encodePart = (text, isKey) =>
    outsideVariables(text, (part) => part.replace(isKey ? /[%&#+= ]/g : /[%&#+ ]/g, encodeURIComponent));

  function decodePart(text) {
    return outsideVariables(text, (part) => {
      const spaced = part.replace(/\+/g, " ");
      try { return decodeURIComponent(spaced); } catch (_) { return spaced; }
    });
  }

  function splitUrl(url) {
    const hashAt = url.indexOf("#");
    const hash = hashAt < 0 ? "" : url.slice(hashAt);
    const rest = hashAt < 0 ? url : url.slice(0, hashAt);
    const queryAt = rest.indexOf("?");
    return {
      base: queryAt < 0 ? rest : rest.slice(0, queryAt),
      query: queryAt < 0 ? null : rest.slice(queryAt + 1),
      hash,
    };
  }

  /** The address was edited: reads its parameters. Rows that are switched off stay in place. */
  function readParams(req) {
    const { base, query } = splitUrl(req.url);
    const found = (query || "").split("&").filter(Boolean).map((part) => {
      const at = part.indexOf("=");
      return at < 0 ? [decodePart(part), ""] : [decodePart(part.slice(0, at)), decodePart(part.slice(at + 1))];
    });
    const rows = [];
    let next = 0;
    for (const old of req.params) {
      if (!old.on) { rows.push(old); continue; }
      if (next < found.length) {
        rows.push({ ...old, key: found[next][0], value: found[next][1] });
        next++;
      }
    }
    for (; next < found.length; next++) rows.push(row(...found[next]));
    req.params = rows;

    const names = [...base.matchAll(/\/:([A-Za-z_][\w-]*)/g)].map((m) => m[1]);
    req.path = [...new Set(names)].map((name) => req.path.find((r) => r.key === name) || row(name));
  }

  /** The table was edited: writes the parameters into the address. */
  function writeParams(req) {
    const { base, hash } = splitUrl(req.url);
    const query = req.params
      .filter((r) => r.on && (r.key !== "" || r.value !== ""))
      .map((r) => encodePart(r.key, true) + (r.value !== "" ? "=" + encodePart(r.value) : ""))
      .join("&");
    req.url = base + (query ? "?" + query : "") + hash;
  }

  function finalUrl(req, vars, extraQuery = []) {
    let { base, query } = splitUrl(req.url.trim());
    for (const r of req.path) {
      const value = encodeURIComponent(fill(r.value, vars));
      if (value) base = base.replace(new RegExp("/:" + r.key + "(?![\\w-])", "g"), () => "/" + value);
    }
    base = fill(base, vars);
    // A variable can hold a whole address with its own query.
    const parts = query ? query.split("&").filter(Boolean) : [];
    const filled = parts.map((part) => {
      const isWhole = /^\{\{[^{}]*\}\}$/.test(part);
      return isWhole ? fill(part, vars) : fill(part, vars, encodeURIComponent);
    });
    for (const [key, value] of extraQuery) filled.push(encodeURIComponent(key) + "=" + encodeURIComponent(value));
    if (!/^[a-z][a-z\d+.-]*:\/\//i.test(base)) base = "http://" + base;
    const url = base + (filled.length ? (base.includes("?") ? "&" : "?") + filled.join("&") : "");
    try { return new URL(url).href; } catch (_) { return url; }
  }

  // ---- The request as it is sent ----

  const toBase64 = (text) => btoa(String.fromCharCode(...new TextEncoder().encode(text)));

  /** `inherited` is what the collection says about signing in. */
  function build(req, vars, inherited) {
    const auth = (req.auth.type === "inherit" ? inherited : req.auth) || { type: "none" };
    const value = (name) => fill(auth[name], vars);
    let headers = req.headers.filter(isUsed).map((r) => [fill(r.key, vars).trim(), fill(r.value, vars)]);
    const setHeader = (name, text) => {
      headers = headers.filter(([k]) => k.toLowerCase() !== name.toLowerCase());
      headers.push([name, text]);
    };
    const extraQuery = [];
    if (auth.type === "bearer" && value("token")) setHeader("Authorization", "Bearer " + value("token").trim());
    if (auth.type === "basic") setHeader("Authorization", "Basic " + toBase64(value("user") + ":" + value("password")));
    if (auth.type === "apikey" && value("key")) {
      if (auth.place === "query") extraQuery.push([value("key"), value("value")]);
      else setHeader(value("key").trim(), value("value"));
    }

    let body = { kind: "none" };
    let type = "";
    const b = req.body;
    if (b.mode === "raw") {
      body = { kind: "text", text: fill(b.raw, vars) };
      type = RAW_TYPES[b.lang] || "text/plain";
    } else if (b.mode === "fields") {
      const pairs = b.fields.filter(isUsed).map((r) => [fill(r.key, vars), fill(r.value, vars)]);
      body = { kind: "text", text: new URLSearchParams(pairs).toString() };
      type = "application/x-www-form-urlencoded";
    } else if (b.mode === "graphql") {
      let variables = {};
      const text = fill(b.variables, vars).trim();
      if (text) {
        try { variables = JSON.parse(text); } catch (err) { throw new Error(tr("The GraphQL variables are not valid JSON: ") + err.message); }
      }
      body = { kind: "text", text: JSON.stringify({ query: fill(b.query, vars), variables }) };
      type = "application/json";
    } else if (b.mode === "form") {
      body = {
        kind: "multipart",
        parts: b.form.filter(isUsed).map((r) => (r.file
          ? { name: fill(r.key, vars), path: r.value }
          : { name: fill(r.key, vars), value: fill(r.value, vars) })),
      };
    } else if (b.mode === "file") {
      body = { kind: "file", path: b.file };
      type = "application/octet-stream";
    }
    if (type && !headers.some(([k]) => k.toLowerCase() === "content-type")) headers.push(["Content-Type", type]);

    return {
      method: req.method,
      url: finalUrl(req, vars, extraQuery),
      headers,
      body,
      timeout_ms: Math.max(0, Math.round((Number(req.settings.timeout) || 0) * 1000)),
      follow_redirects: req.settings.redirects,
      verify_certificates: req.settings.verify,
    };
  }

  // ---- Code samples ----

  const shell = (text) => "'" + String(text).replace(/'/g, "'\\''") + "'";
  const php = (text) => "'" + String(text).replace(/\\/g, "\\\\").replace(/'/g, "\\'") + "'";
  const js = JSON.stringify;
  const fileName = (path) => path.split(/[\\/]/).pop() || "file";
  const indent = (text, by) => text.replace(/\n/g, "\n" + " ".repeat(by));

  function asJson(sent) {
    const isJson = sent.headers.some(([k, v]) => k.toLowerCase() === "content-type" && /json/i.test(v));
    if (!isJson || sent.body.kind !== "text") return undefined;
    try { return JSON.parse(sent.body.text); } catch (_) { return undefined; }
  }

  function phpValue(value, by = 0) {
    const pad = " ".repeat(by + 4);
    if (value === null) return "null";
    if (Array.isArray(value)) {
      return value.length ? "[\n" + value.map((v) => pad + phpValue(v, by + 4) + ",\n").join("") + " ".repeat(by) + "]" : "[]";
    }
    if (typeof value === "object") {
      const pairs = Object.entries(value);
      if (!pairs.length) return "(object) []";
      return "[\n" + pairs.map(([k, v]) => pad + php(k) + " => " + phpValue(v, by + 4) + ",\n").join("") + " ".repeat(by) + "]";
    }
    return typeof value === "string" ? php(value) : String(value);
  }

  const CODE = {
    curl: ["cURL", (s) => {
      const out = [`curl -X ${s.method} ${shell(s.url)}`];
      for (const [k, v] of s.headers) out.push(`-H ${shell(k + ": " + v)}`);
      if (s.body.kind === "text") out.push(`--data-raw ${shell(s.body.text)}`);
      if (s.body.kind === "file") out.push(`--data-binary ${shell("@" + s.body.path)}`);
      if (s.body.kind === "multipart") {
        for (const p of s.body.parts) out.push(p.path !== undefined ? `-F ${shell(p.name + "=@" + p.path)}` : `--form-string ${shell(p.name + "=" + p.value)}`);
      }
      if (!s.verify_certificates) out.push("--insecure");
      if (s.follow_redirects) out.push("--location");
      return out.join(" \\\n  ");
    }],
    fetch: ["JavaScript fetch", (s) => {
      let before = "";
      const options = [`method: ${js(s.method)}`];
      if (s.headers.length) options.push("headers: " + indent(js(Object.fromEntries(s.headers), null, 2), 2));
      const json = asJson(s);
      if (json !== undefined) options.push("body: JSON.stringify(" + indent(js(json, null, 2), 2) + ")");
      else if (s.body.kind === "text") options.push("body: " + js(s.body.text));
      else if (s.body.kind === "file") options.push("body: file, // a File from an <input type=\"file\">");
      else if (s.body.kind === "multipart") {
        before = "const form = new FormData();\n" + s.body.parts.map((p) => (p.path !== undefined
          ? `form.append(${js(p.name)}, file, ${js(fileName(p.path))}); // a File from an <input type="file">\n`
          : `form.append(${js(p.name)}, ${js(p.value)});\n`)).join("") + "\n";
        options.push("body: form");
      }
      return `${before}const response = await fetch(${js(s.url)}, {\n  ${options.join(",\n  ")},\n});\nconsole.log(response.status, await response.text());`.replace(/(\/\/[^\n]*),\n\}/, "$1\n}");
    }],
    axios: ["JavaScript axios", (s) => {
      let before = "";
      const options = [`method: ${js(s.method.toLowerCase())}`, `url: ${js(s.url)}`];
      if (s.headers.length) options.push("headers: " + indent(js(Object.fromEntries(s.headers), null, 2), 2));
      const json = asJson(s);
      if (json !== undefined) options.push("data: " + indent(js(json, null, 2), 2));
      else if (s.body.kind === "text") options.push("data: " + js(s.body.text));
      else if (s.body.kind === "file") options.push(`data: fs.createReadStream(${js(s.body.path)})`);
      else if (s.body.kind === "multipart") {
        before = "const form = new FormData();\n" + s.body.parts.map((p) =>
          `form.append(${js(p.name)}, ${p.path !== undefined ? `await fs.openAsBlob(${js(p.path)}), ${js(fileName(p.path))}` : js(p.value)});\n`).join("") + "\n";
        options.push("data: form");
      }
      const fs = /\bfs\./.test(before + options.join()) ? 'import fs from "node:fs";\n' : "";
      return `import axios from "axios";\n${fs}\n${before}const { data } = await axios({\n  ${options.join(",\n  ")},\n});\nconsole.log(data);`;
    }],
    laravel: ["PHP Laravel", (s) => {
      const headers = s.headers.filter(([k]) => k.toLowerCase() !== "content-type");
      const type = (s.headers.find(([k]) => k.toLowerCase() === "content-type") || [])[1];
      const json = asJson(s);
      const chain = [];
      if (headers.length) chain.push("withHeaders(" + phpValue(Object.fromEntries(headers)) + ")");
      if (!s.verify_certificates) chain.push("withoutVerifying()");
      let options = "";
      if (json !== undefined && json !== null && typeof json === "object" && Object.keys(json).length) options = ", [\n    'json' => " + phpValue(json, 4) + ",\n]";
      else if (s.body.kind === "text") chain.push(`withBody(${php(s.body.text)}, ${php(type || "text/plain")})`);
      else if (s.body.kind === "file") chain.push(`withBody(file_get_contents(${php(s.body.path)}), ${php(type || "application/octet-stream")})`);
      else if (s.body.kind === "multipart") {
        const parts = s.body.parts.map((p) => (p.path !== undefined
          ? { name: p.name, contents: `\0fopen(${php(p.path)}, 'r')\0`, filename: fileName(p.path) }
          : { name: p.name, contents: p.value }));
        options = ", [\n    'multipart' => " + parts.reduce(
          (text) => text.replace(/'\0([\s\S]*?)\0'/, (_, code) => code.replace(/\\(['\\])/g, "$1")),
          phpValue(parts, 4),
        ) + ",\n]";
      }
      chain.push(`send(${php(s.method)}, ${php(s.url)}${options})`);
      return "use Illuminate\\Support\\Facades\\Http;\n\n$response = Http::" + chain.join("\n    ->") + ";\n\n$response->status();\n$response->body();";
    }],
    php: ["PHP cURL", (s) => {
      const options = [
        "CURLOPT_RETURNTRANSFER => true",
        `CURLOPT_CUSTOMREQUEST => ${php(s.method)}`,
      ];
      if (s.headers.length) options.push("CURLOPT_HTTPHEADER => " + phpValue(s.headers.map(([k, v]) => k + ": " + v), 4));
      if (s.body.kind === "text") options.push(`CURLOPT_POSTFIELDS => ${php(s.body.text)}`);
      if (s.body.kind === "file") options.push(`CURLOPT_POSTFIELDS => file_get_contents(${php(s.body.path)})`);
      if (s.body.kind === "multipart") {
        options.push("CURLOPT_POSTFIELDS => [\n" + s.body.parts.map((p) =>
          `        ${php(p.name)} => ${p.path !== undefined ? `new CURLFile(${php(p.path)})` : php(p.value)},\n`).join("") + "    ]");
      }
      if (s.follow_redirects) options.push("CURLOPT_FOLLOWLOCATION => true");
      if (!s.verify_certificates) options.push("CURLOPT_SSL_VERIFYPEER => false", "CURLOPT_SSL_VERIFYHOST => 0");
      return `$curl = curl_init(${php(s.url)});\ncurl_setopt_array($curl, [\n    ${options.join(",\n    ")},\n]);\n\n$response = curl_exec($curl);\n$status = curl_getinfo($curl, CURLINFO_RESPONSE_CODE);\ncurl_close($curl);\n\necho $status, "\\n", $response;`;
    }],
    python: ["Python requests", (s) => {
      // A JSON string is a Python string too, apart from pairs that make up one character.
      const py = (text) => js(text).replace(/[\ud800-\udbff][\udc00-\udfff]/g, (c) => "\\U" + c.codePointAt(0).toString(16).padStart(8, "0"));
      const args = [py(s.method), py(s.url)];
      if (s.headers.length) args.push("headers={\n" + s.headers.map(([k, v]) => `        ${py(k)}: ${py(v)},\n`).join("") + "    }");
      if (s.body.kind === "text") args.push(`data=${py(s.body.text)}.encode()`);
      if (s.body.kind === "file") args.push(`data=open(${py(s.body.path)}, "rb")`);
      if (s.body.kind === "multipart") {
        args.push("files=[\n" + s.body.parts.map((p) => (p.path !== undefined
          ? `        (${py(p.name)}, open(${py(p.path)}, "rb")),\n`
          : `        (${py(p.name)}, (None, ${py(p.value)})),\n`)).join("") + "    ]");
      }
      if (!s.follow_redirects) args.push("allow_redirects=False");
      if (!s.verify_certificates) args.push("verify=False");
      return `import requests\n\nresponse = requests.request(\n    ${args.join(",\n    ")},\n)\nprint(response.status_code, response.text)`;
    }],
  };

  // ---- Imports ----

  /** Splits a command the way a shell does. Reads bash quotes, and ^ of the Windows prompt. */
  function shellWords(text) {
    const isCmd = /\^\r?\n|\^"/.test(text);
    if (isCmd) text = text.replace(/\^\r?\n/g, " ").replace(/\^([\s\S])/g, "$1");
    else text = text.replace(/\\\r?\n/g, " ").replace(/`\r?\n/g, " ");
    const words = [];
    let word = null;
    for (let i = 0; i < text.length; i++) {
      const c = text[i];
      if (/\s/.test(c)) {
        if (word !== null) words.push(word);
        word = null;
      } else if (c === "$" && text[i + 1] === "'") {
        word ??= "";
        const escapes = { n: "\n", r: "\r", t: "\t" };
        for (i += 2; i < text.length && text[i] !== "'"; i++) {
          if (text[i] !== "\\") { word += text[i]; continue; }
          i++;
          const code = /^(?:u([\da-f]{4})|x([\da-f]{2}))/i.exec(text.slice(i, i + 5));
          if (code) { word += String.fromCharCode(parseInt(code[1] || code[2], 16)); i += code[0].length - 1; }
          else word += escapes[text[i]] ?? text[i];
        }
      } else if (c === "'") {
        word ??= "";
        for (i++; i < text.length && text[i] !== "'"; i++) word += text[i];
      } else if (c === '"') {
        word ??= "";
        for (i++; i < text.length && text[i] !== '"'; i++) {
          if (text[i] === "\\" && /["\\$`]/.test(text[i + 1] || "")) i++;
          word += text[i];
        }
      } else if (c === "\\" && !isCmd && i + 1 < text.length) {
        word = (word ?? "") + text[++i];
      } else {
        word = (word ?? "") + c;
      }
    }
    if (word !== null) words.push(word);
    return words;
  }

  const isCurl = (text) => /^\s*(?:\$\s+)?curl(?:\.exe)?\s/i.test(text);

  function fromCurl(text) {
    const words = shellWords(text.trim().replace(/^\$\s+/, ""));
    const req = newRequest({ auth: { type: "none" } });
    const data = [];
    const encoded = [];
    let method = "";
    let asQuery = false;
    // Options with a value that mean nothing here. Their value must not be taken for the address.
    const skipped = /^(-o|--output|-w|--write-out|-x|--proxy|--connect-timeout|--cacert|--cert|--key|-E|--retry|-c|--cookie-jar|-D|--dump-header|--resolve|-T|--upload-file|--limit-rate|-K|--config|-r|--range|--tls-max|-C|-Y|-y|-z)$/;
    for (let i = 1; i < words.length; i++) {
      let word = words[i];
      let attached;
      if (/^--[^=]+=/.test(word)) [word, attached] = [word.slice(0, word.indexOf("=")), word.slice(word.indexOf("=") + 1)];
      else if (/^-[XHdFuAbem]./.test(word)) [word, attached] = [word.slice(0, 2), word.slice(2)];
      const next = () => attached ?? words[++i] ?? "";
      if (word === "-X" || word === "--request") method = next().toUpperCase();
      else if (word === "-H" || word === "--header") {
        const header = next();
        const at = header.indexOf(":");
        if (at > 0) req.headers.push(row(header.slice(0, at).trim(), header.slice(at + 1).trim()));
      } else if (/^(-d|--data|--data-raw|--data-ascii|--data-binary)$/.test(word)) {
        const value = next();
        if (value.startsWith("@") && word !== "--data-raw") { req.body.mode = "file"; }
        else data.push(value);
      } else if (word === "--data-urlencode") encoded.push(next());
      else if (word === "--json") {
        data.push(next());
        for (const name of ["Content-Type", "Accept"]) req.headers.push(row(name, "application/json"));
      } else if (word === "-F" || word === "--form" || word === "--form-string") {
        const field = next();
        const at = field.indexOf("=");
        const value = field.slice(at + 1);
        // The path came with the text, not from the person, so the file has to be chosen again.
        const isFile = word !== "--form-string" && /^[@<]/.test(value);
        req.body.form.push(row(field.slice(0, at), isFile ? "" : value.replace(/^"([\s\S]*)"$/, "$1"), { file: isFile }));
      } else if (word === "-u" || word === "--user") {
        const [user, ...rest] = next().split(":");
        req.auth = { type: "basic", user, password: rest.join(":") };
      } else if (word === "-A" || word === "--user-agent") req.headers.push(row("User-Agent", next()));
      else if (word === "-e" || word === "--referer") req.headers.push(row("Referer", next()));
      else if (word === "-b" || word === "--cookie") req.headers.push(row("Cookie", next()));
      else if (word === "-m" || word === "--max-time") req.settings.timeout = Number(next()) || 0;
      else if (word === "-k" || word === "--insecure") req.settings.verify = false;
      else if (word === "-G" || word === "--get") asQuery = true;
      else if (word === "-I" || word === "--head") method ||= "HEAD";
      else if (word === "--url") req.url = next();
      else if (skipped.test(word)) next();
      else if (!word.startsWith("-") && !req.url) req.url = word;
    }
    if (!req.url) throw new Error(tr("This cURL command has no address."));
    const text_ = [...data, ...encoded.map((e) => {
      const at = e.indexOf("=");
      return at < 0 ? encodeURIComponent(e) : (at ? e.slice(0, at) + "=" : "") + encodeURIComponent(e.slice(at + 1));
    })].join("&");
    if (asQuery && text_) req.url += (req.url.includes("?") ? "&" : "?") + text_;
    else if (text_) setBodyText(req, text_);
    else if (req.body.form.length) req.body.mode = "form";
    // The form has its own boundary each time.
    if (req.body.mode === "form") req.headers = req.headers.filter((r) => r.key.toLowerCase() !== "content-type");
    req.method = method || (req.body.mode !== "none" ? "POST" : "GET");
    readParams(req);
    return req;
  }

  function setBodyText(req, text) {
    const header = req.headers.find((r) => r.key.toLowerCase() === "content-type");
    const type = header ? header.value.toLowerCase() : "";
    const looksLikeJson = /^\s*[[{]/.test(text);
    if (type.includes("x-www-form-urlencoded") || (!type && !looksLikeJson)) {
      req.body.mode = "fields";
      req.body.fields = [...new URLSearchParams(text)].map(([k, v]) => row(k, v));
      req.headers = req.headers.filter((r) => r !== header);
      return;
    }
    req.body.mode = "raw";
    req.body.raw = text;
    req.body.lang = Object.keys(RAW_TYPES).find((lang) => lang !== "text" && type.includes(lang))
      || (looksLikeJson ? "json" : "text");
  }

  const textOf = (value) => (value === null || value === undefined ? "" : typeof value === "string" ? value : typeof value === "object" ? (value.content ?? "") : String(value));
  const importedRows = (rows) => (Array.isArray(rows) ? rows : []).map((r) => row(textOf(r.key), textOf(r.value), {
    on: r.disabled !== true && r.enabled !== false,
    note: textOf(r.description),
  }));

  function importedAuth(auth, whenMissing) {
    if (!auth) return { type: whenMissing };
    const list = auth[auth.type];
    // Version 2.1 lists the settings, version 2.0 has them as one object.
    const get = (name) => textOf(Array.isArray(list) ? (list.find((x) => x.key === name) || {}).value : (list || {})[name]);
    if (auth.type === "bearer") return { type: "bearer", token: get("token") };
    if (auth.type === "basic") return { type: "basic", user: get("username"), password: get("password") };
    if (auth.type === "apikey") return { type: "apikey", key: get("key"), value: get("value"), place: get("in") === "query" ? "query" : "header" };
    return { type: "none" };
  }

  function importedRequest(source) {
    if (typeof source === "string") source = { url: source };
    const req = newRequest({ method: (source.method || "GET").toUpperCase(), auth: importedAuth(source.auth, "inherit") });
    const url = source.url;
    if (typeof url === "string") req.url = url;
    else if (url) {
      const host = Array.isArray(url.host) ? url.host.join(".") : url.host || "";
      const path = Array.isArray(url.path) ? url.path.map((p) => textOf(p.value ?? p)).join("/") : url.path || "";
      req.url = url.raw || (url.protocol ? url.protocol + "://" : "") + host + (url.port ? ":" + url.port : "") + (path ? "/" + path : "");
      req.path = importedRows(url.variable);
      if (Array.isArray(url.query) && url.query.length) {
        req.params = importedRows(url.query);
        writeParams(req);
      }
    }
    readParams(req);
    req.headers = typeof source.header === "string"
      ? parseLines(source.header)
      : importedRows(source.header);
    const b = source.body;
    if (b && !b.disabled) {
      if (b.mode === "raw") {
        req.body.mode = "raw";
        req.body.raw = textOf(b.raw);
        const lang = b.options && b.options.raw && b.options.raw.language;
        req.body.lang = lang in RAW_TYPES ? lang : /^\s*[[{]/.test(req.body.raw) ? "json" : "text";
      } else if (b.mode === "urlencoded") {
        req.body.mode = "fields";
        req.body.fields = importedRows(b.urlencoded);
      } else if (b.mode === "formdata") {
        req.body.mode = "form";
        // A path in a shared collection must not decide which file of this computer is sent.
        req.body.form = importedRows(b.formdata).map((r, i) => ({ ...r, file: b.formdata[i].type === "file" }));
        for (const r of req.body.form) if (r.file) r.value = "";
      } else if (b.mode === "file") req.body.mode = "file";
      else if (b.mode === "graphql") {
        req.body.mode = "graphql";
        req.body.query = textOf(b.graphql && b.graphql.query);
        const v = b.graphql && b.graphql.variables;
        req.body.variables = typeof v === "string" ? v : v ? JSON.stringify(v, null, 2) : "";
      }
    }
    return req;
  }

  function importedItems(items) {
    return (Array.isArray(items) ? items : []).map((item) => (Array.isArray(item.item)
      ? { id: newId(), kind: "folder", name: item.name || "Folder", open: false, items: importedItems(item.item) }
      : { id: newId(), kind: "request", name: item.name || tr("Request"), req: importedRequest(item.request || {}) }));
  }

  /** Says what a text holds: a request, a collection or an environment. */
  function parseImport(text) {
    if (isCurl(text)) return { kind: "request", req: fromCurl(text) };
    let data;
    try { data = JSON.parse(text.replace(/^\uFEFF/, "")); } catch (_) {
      throw new Error(tr("This is neither a cURL command nor a JSON file."));
    }
    if (data && data.collection) data = data.collection;
    if (data && data.info && Array.isArray(data.item)) {
      return {
        kind: "collection",
        collection: {
          id: newId(),
          kind: "collection",
          name: data.info.name || tr("Imported collection"),
          open: true,
          auth: importedAuth(data.auth, "none"),
          vars: importedRows(data.variable),
          items: importedItems(data.item),
        },
      };
    }
    if (data && data.environment) data = data.environment;
    if (data && Array.isArray(data.values)) {
      return { kind: "environment", environment: { id: newId(), name: data.name || tr("Imported environment"), vars: importedRows(data.values) } };
    }
    throw new Error(tr("This JSON is not a collection (version 2.0 or 2.1) or an environment."));
  }

  // ---- What is left out of an export ----

  const SECRET = /password|passwd|passphrase|^pass$|^pwd$|^pin$|sandi|secret|token|api[-_]?key|^key$|authorization|^auth$|[-_]auth$|cookie|session|credential|private|signature/i;
  // A value such as "Bearer {{token}}" only names the secret.
  const isOnlyReference = (value) => !value.replace(/\{\{[^{}]*\}\}/g, "").replace(/^\s*(bearer|basic|token)\b/i, "").trim();
  const blank = (value) => (isOnlyReference(value || "") ? value : "");
  const blankRows = (rows) => rows.map((r) => (SECRET.test(r.key || "") ? { ...r, value: blank(r.value) } : r));
  const blankAuth = (auth) => ({ ...auth, token: blank(auth.token), password: blank(auth.password), value: blank(auth.value) });
  const blankUrl = (url) => url
    .replace(/^((?:[a-z][a-z\d+.-]*:\/\/)?)[^/?#@]*@/i, "$1")
    .replace(/([?&])([^=&#]*)=([^&#]*)/g, (all, start, name, value) => (SECRET.test(name) ? `${start}${name}=${blank(value)}` : all));
  const blankText = (text) => text.replace(/("([^"\\]*)"\s*:\s*)("(?:[^"\\]|\\.)*"|-?\d[\d.eE+-]*)/g, (all, start, name, value) => (
    SECRET.test(name) && !isOnlyReference(value.replace(/^"|"$/g, "")) ? start + '""' : all));

  function blankRequest(req) {
    const b = req.body;
    return {
      ...req,
      url: blankUrl(req.url),
      params: blankRows(req.params),
      path: blankRows(req.path),
      headers: blankRows(req.headers),
      auth: blankAuth(req.auth),
      body: { ...b, raw: blankText(b.raw || ""), variables: blankText(b.variables || ""), fields: blankRows(b.fields || []), form: blankRows(b.form || []) },
    };
  }

  const blankItems = (items) => items.map((item) => (item.kind === "folder"
    ? { ...item, items: blankItems(item.items) }
    : { ...item, req: blankRequest(item.req) }));

  /** A copy of a collection or an environment that can be given away: known secrets are empty. */
  const withoutSecrets = (it) => ({
    ...it,
    vars: blankRows(it.vars),
    ...(it.items ? { items: blankItems(it.items), auth: blankAuth(it.auth) } : {}),
  });

  // ---- Exports, in the same open format ----

  const exportedRows = (rows) => rows.filter((r) => r.key || r.value).map((r) => ({
    key: r.key,
    value: r.value,
    ...(r.on ? {} : { disabled: true }),
    ...(r.note ? { description: r.note } : {}),
  }));

  function exportedAuth(auth) {
    const list = (values) => Object.entries(values).map(([key, value]) => ({ key, value: value || "", type: "string" }));
    if (auth.type === "bearer") return { type: "bearer", bearer: list({ token: auth.token }) };
    if (auth.type === "basic") return { type: "basic", basic: list({ username: auth.user, password: auth.password }) };
    if (auth.type === "apikey") return { type: "apikey", apikey: list({ key: auth.key, value: auth.value, in: auth.place || "header" }) };
    return { type: "noauth" };
  }

  function exportedRequest(req) {
    const { base } = splitUrl(req.url);
    const at = /^(?:([a-z][a-z\d+.-]*):\/\/)?([^/]*)(\/.*)?$/i.exec(base) || [];
    const url = { raw: req.url, host: [at[2] || ""], path: (at[3] || "").split("/").slice(1) };
    if (at[1]) url.protocol = at[1];
    if (req.params.length) url.query = exportedRows(req.params);
    if (req.path.length) url.variable = exportedRows(req.path);
    const out = { method: req.method, header: exportedRows(req.headers), url };
    if (req.auth.type !== "inherit") out.auth = exportedAuth(req.auth);
    const b = req.body;
    if (b.mode === "raw") out.body = { mode: "raw", raw: b.raw, options: { raw: { language: b.lang } } };
    if (b.mode === "fields") out.body = { mode: "urlencoded", urlencoded: exportedRows(b.fields) };
    if (b.mode === "form") {
      out.body = {
        mode: "formdata",
        formdata: b.form.filter((r) => r.key).map((r) => {
          const [entry] = exportedRows([r]);
          if (!r.file) return { ...entry, type: "text" };
          delete entry.value;
          return { ...entry, type: "file", src: [] };
        }),
      };
    }
    if (b.mode === "file") out.body = { mode: "file", file: {} };
    if (b.mode === "graphql") out.body = { mode: "graphql", graphql: { query: b.query, variables: b.variables } };
    return out;
  }

  const exportedItems = (items) => items.map((item) => (item.kind === "folder"
    ? { name: item.name, item: exportedItems(item.items) }
    : { name: item.name, request: exportedRequest(item.req), response: [] }));

  const exportCollection = (c) => JSON.stringify({
    info: { name: c.name, schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
    item: exportedItems(c.items),
    auth: exportedAuth(c.auth),
    variable: exportedRows(c.vars),
  }, null, 2);

  const exportEnvironment = (e) => JSON.stringify({
    name: e.name,
    values: e.vars.filter((r) => r.key).map((r) => ({ key: r.key, value: r.value, enabled: r.on })),
    _postman_variable_scope: "environment",
  }, null, 2);

  // ---- Text and lines ----

  /** "name: value" on each line; "//" in front switches a line off. */
  function parseLines(text) {
    return text.split(/\r?\n/).filter((line) => line.trim()).map((line) => {
      const off = /^\s*\/\//.test(line);
      const bare = off ? line.replace(/^\s*\/\/\s?/, "") : line;
      const at = bare.indexOf(":");
      return row(at < 0 ? bare.trim() : bare.slice(0, at).trim(), at < 0 ? "" : bare.slice(at + 1).trim(), { on: !off });
    });
  }

  const toLines = (rows) => rows.filter((r) => r.key || r.value).map((r) => (r.on ? "" : "// ") + r.key + ": " + r.value).join("\n");

  const JSON_TOKEN = /\{\{[^{}]*\}\}|"(?:[^"\\]|\\.)*"?|-?\d[\d.eE+-]*|[A-Za-z]+|[{}[\],:]|\s+|[\s\S]/g;

  /** Tokens as [class, text]. Classes: key, string, number, word, variable, or "" for the rest. */
  function jsonTokens(text) {
    const parts = text.match(JSON_TOKEN) || [];
    return parts.map((part, i) => {
      if (part.startsWith("{{")) return ["variable", part];
      if (part[0] === '"') {
        let next = i + 1;
        while (next < parts.length && /^\s/.test(parts[next])) next++;
        return [parts[next] === ":" ? "key" : "string", part];
      }
      if (/^-?\d/.test(part)) return ["number", part];
      if (/^[A-Za-z]/.test(part)) return ["word", part];
      return ["", part];
    });
  }

  function isJson(text) {
    if (!/^\s*[[{"\d\-tfn]/.test(text)) return false;
    try { JSON.parse(text); return true; } catch (_) { return false; }
  }

  /** Lays JSON out again without reading its values, so long numbers keep every digit. */
  function jsonLines(text) {
    const lines = [[]];
    let depth = 0;
    const tokens = jsonTokens(text).filter(([, part]) => !/^\s+$/.test(part));
    const newLine = () => lines.push(depth ? [["", "  ".repeat(depth)]] : []);
    tokens.forEach(([type, part], i) => {
      const line = () => lines[lines.length - 1];
      const before = tokens[i - 1] ? tokens[i - 1][1] : "";
      if (type === "" && (part === "}" || part === "]")) {
        depth--;
        if (before !== (part === "}" ? "{" : "[")) newLine();
        line().push(["", part]);
      } else {
        if (type !== "variable" && (before === "{" || before === "[") || type === "variable" && before === "[") newLine();
        line().push([type, part]);
        if (type === "" && (part === "{" || part === "[")) depth++;
        if (type === "" && part === ",") newLine();
        if (type === "" && part === ":") line().push(["", " "]);
      }
    });
    return lines;
  }

  /** Null when the text is not JSON. Variables count as values. */
  function formatJson(text) {
    if (!isJson(text.replace(VARIABLE, "0")) && !isJson(text)) return null;
    return jsonLines(text).map((line) => line.map(([, part]) => part).join("")).join("\n");
  }

  const MARKUP_TOKEN = /<!--[\s\S]*?-->|<\/?[A-Za-z][^\s/>]*|\/?>|"[^"]*"|'[^']*'|[^<>"']+|[\s\S]/g;

  function markupLines(text) {
    const lines = [[]];
    let inTag = false;
    for (const part of text.match(MARKUP_TOKEN) || []) {
      let type = "";
      if (part.startsWith("<!--")) type = "note";
      else if (/^<\/?[A-Za-z]/.test(part)) { type = "key"; inTag = true; }
      else if (inTag && /^\/?>$/.test(part)) { type = "key"; inTag = false; }
      else if (inTag && /^["']/.test(part)) type = "string";
      part.split(/\r?\n/).forEach((piece, i) => {
        if (i) lines.push([]);
        if (piece) lines[lines.length - 1].push([type, piece]);
      });
    }
    return lines;
  }

  const plainLines = (text) => text.split(/\r?\n/).map((line) => (line ? [["", line]] : []));

  function parseCookies(headers) {
    return headers.filter(([k]) => k.toLowerCase() === "set-cookie").map(([, text]) => {
      const [pair, ...rest] = text.split(/;\s*/);
      const at = pair.indexOf("=");
      return { name: pair.slice(0, at), value: pair.slice(at + 1), details: rest.join("; ") };
    });
  }

  return {
    METHODS, RAW_TYPES, CODE, VARIABLE,
    newId, clone, row, newRequest, isUsed,
    variableMap, lookUp, fill, missingVariables,
    splitUrl, readParams, writeParams, build,
    isCurl, fromCurl, parseImport, exportCollection, exportEnvironment, withoutSecrets,
    parseLines, toLines, jsonTokens, isJson, jsonLines, formatJson, markupLines, plainLines, parseCookies,
  };
})();
