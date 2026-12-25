import http from "node:http"; import { spawn, spawnSync } from "node:child_process"; import fs from "node:fs"; import path from "node:path"; import crypto from "node:crypto";
const exe = path.resolve("out/zivar-browser.exe"), D = path.resolve("data"), F = path.resolve("unduhan"), T0 = Date.now(); let bad = 0;
fs.mkdirSync(F, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms)), log = (...a) => console.log(((Date.now() - T0) / 1000).toFixed(1) + "s", ...a);
const check = (n, ok, extra) => { log(ok ? "PASS" : "FAIL", n, ok ? "" : JSON.stringify(extra)); if (!ok) bad++; };
const until = async (f, ms = 12000) => { const end = Date.now() + ms; let v; do { try { v = await f(); if (v) return v; } catch {} await sleep(100); } while (Date.now() < end); return v; };
const ps = (c) => spawnSync("powershell.exe", ["-NoProfile", "-Command", c], { encoding: "utf8" }).stdout.trim();
// ---- server ----
const MB = 1048576, body = crypto.randomBytes(12 * MB), small = crypto.randomBytes(300000); let delay = 0, seen = [], once = 0, dead = false, busy = 0, mostBusy = 0;
const srv = http.createServer(async (q, r) => {
  const u = new URL(q.url, "http://x"), cookie = q.headers.cookie || ""; seen.push({ m: q.method, p: u.pathname + u.search, range: q.headers.range, cookie, ua: q.headers["user-agent"], ref: q.headers.referer });
  if (u.pathname === "/halaman") { r.setHeader("content-type", "text/html"); r.setHeader("set-cookie", `sesi=${u.searchParams.get("s")}; Max-Age=9999; HttpOnly`);
    return r.end(`<title>uji</title><a id=exe href="/f/pasang.exe">exe</a><a id=tab target=_blank href="/f/tab.zip">tab</a><a id=once href="/once.zip">once</a><a id=txt href="/f/catatan.dat">dat</a><a id=lain href="/lain/ganti.zip">lain</a><form id=form method=post action="/form.zip"><button id=kirim>kirim</button></form>${u.searchParams.get("auto") ? "<script>setTimeout(()=>location='/f/tab.zip',800)</script>" : ""}`); }
  if (u.pathname === "/once.zip") { if (once++) { r.statusCode = 410; return r.end("habis"); } r.setHeader("content-disposition", "attachment; filename=sekali.zip"); r.setHeader("content-length", small.length); return r.end(small); }
  if (u.pathname === "/form.zip") { if (q.method !== "POST") { r.statusCode = 405; return r.end("no"); } r.setHeader("content-disposition", "attachment; filename=formulir.zip"); r.setHeader("content-length", small.length); return r.end(small); }
  if (!/sesi=/.test(cookie) || (dead && u.pathname.startsWith("/f/"))) { r.statusCode = 403; return r.end("masuk dulu"); }
  const m = /^bytes=(\d+)-(\d*)$/.exec(q.headers.range || ""), s = m ? +m[1] : 0, e = m && m[2] ? +m[2] + 1 : body.length;
  r.statusCode = m ? 206 : 200; if (m) r.setHeader("content-range", `bytes ${s}-${e - 1}/${body.length}`);
  r.setHeader("content-disposition", "attachment"); r.setHeader("accept-ranges", "bytes"); r.setHeader("etag", u.pathname.startsWith("/lain") ? '"b"' : '"a"'); r.setHeader("content-type", "application/octet-stream"); r.setHeader("content-length", e - s);
  mostBusy = Math.max(mostBusy, ++busy); r.on("close", () => busy--);
  for (let i = s; i < e && !r.destroyed; i += 65536) { if (!r.write(body.subarray(i, Math.min(e, i + 65536)))) await Promise.race([new Promise((o) => r.once("drain", o)), new Promise((o) => r.once("close", o))]); if (delay) await sleep(delay); }
  r.end(); }).listen(8123, "127.0.0.1");
const B = "http://127.0.0.1:8123";
// ---- CDP ----
let ui; const targets = async () => (await fetch("http://127.0.0.1:9300/json")).json();
async function cdp(t, method, params) { const ws = new WebSocket(t.webSocketDebuggerUrl); await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; }); const out = await new Promise((r) => { ws.onmessage = (e) => { const d = JSON.parse(e.data); if (d.id === 1) r(d); }; ws.send(JSON.stringify({ id: 1, method, params })); setTimeout(() => r({}), 8000); }); ws.close(); return out.result; }
const ev = async (e, t = ui) => { const r = await cdp(t, "Runtime.evaluate", { expression: e, returnByValue: true, awaitPromise: true, userGesture: true }); if (r?.exceptionDetails) log("  js:", r.exceptionDetails.exception?.description?.slice(0, 200)); return r?.result?.value; };
const findUi = () => until(async () => { for (const t of await targets()) if (t.type === "page" && (await ev("typeof appState !== 'undefined' && !!appState && typeof updateBrowserState", t)) === "function") return (ui = t); }, 40000);
const start = () => { const p = spawn(exe, [], { cwd: path.dirname(exe), stdio: "ignore", env: { ...process.env, APPDATA: D } }); p.on("exit", () => (p.gone = true)); return p; };
const alive = () => ps("(Get-Process zivar-browser -ErrorAction SilentlyContinue).Id -join ','");
const ipc = (m) => ev(`sendIpc(${JSON.stringify(m)})`);
const list = async () => JSON.parse(await ev("JSON.stringify(appState.downloads)"));
const item = async (name) => (await list()).find((d) => d.filename === name);
const wait = (name, f, ms) => until(async () => { const d = await item(name); return d && f(d) ? d : null; }, ms);
const page = (s) => until(async () => { for (const t of await targets()) if (t.type === "page" && t.url.endsWith("/halaman?s=" + s) && await ev("!!document.getElementById('form')", t)) return t; });
const open = async (s, incognito = false) => { await ipc({ type: "new_tab", url: `${B}/halaman?s=${s}`, incognito }); return page(s); };
const click = async (t, id) => { const { x, y } = JSON.parse(await ev(`(()=>{const r=document.getElementById('${id}').getBoundingClientRect();return JSON.stringify({x:r.x+r.width/2,y:r.y+r.height/2})})()`, t)); const o = { x, y, button: "left", clickCount: 1 }; await cdp(t, "Input.dispatchMouseEvent", { type: "mousePressed", ...o }); await cdp(t, "Input.dispatchMouseEvent", { type: "mouseReleased", ...o }); };
const same = (f, b = body) => { try { return fs.readFileSync(path.join(F, f)).equals(b); } catch (e) { return false; } };
const zone = (f) => { try { return fs.readFileSync(path.join(F, f) + ":Zone.Identifier", "utf8"); } catch (e) { return ""; } };
const files = () => fs.readdirSync(F).sort(), plans = () => fs.readdirSync(path.join(D, "RustBrowser/downloads")).filter((f) => f.endsWith(".json"));
const card = () => ev("document.getElementById('download-ask').classList.contains('open') ? document.getElementById('download-ask-name').value : ''");
const press = (a) => ev(`document.querySelector('#download-ask [data-answer=${a}]').click()`);
const settings = async (c) => { await ev(`saveDownloadSettings(${JSON.stringify(c)})`); await sleep(300); };
fs.mkdirSync(path.join(D, "RustBrowser"), { recursive: true }); const dataFile = path.join(D, "RustBrowser/data.json");
fs.writeFileSync(dataFile, JSON.stringify({ importOffered: true, settings: { theme: "dark", sidebarMode: false, sidebarCollapsed: false, adblockEnabled: true, userAgent: "", homeUrl: "about:blank", downloadDir: F, downloads: { keepGoing: false } }, downloads: [{ id: 5, filename: "lama.zip", url: B + "/x", path: F + "\\lama.zip", state: "active", received: 5, total: 9 }] }));
try {
  start(); check("UI terbuka", !!(await findUi())); await sleep(1000);
  check("unduhan lama dari 0.9 terbaca, yang terputus gagal", (await item("lama.zip"))?.state === "failed", await list());
  const t = await open("abc"); check("halaman terbuka", !!t);
  // 1. exe dari halaman yang perlu login
  delay = 15; await click(t, "exe"); check("kartu muncul", (await until(card)) === "pasang.exe"); let d = await item("pasang.exe");
  check("kartu: ukuran, bisa dijeda, peringatan", d?.total === body.length && d.resumable && d.harmful && d.state === "asking", d);
  await sleep(500); check("belum ada berkas sebelum dijawab", files().length === 0, files()); seen = []; mostBusy = 0;
  await press("now"); d = await wait("pasang.exe", (x) => x.state === "done"); check("exe selesai, isi sama", d && same("pasang.exe"), [d, files()]); check("beberapa koneksi", mostBusy >= 4, mostBusy);
  check("cookie, UA, dan asal benar", seen.every((x) => x.cookie === "sesi=abc" && /Chrome\//.test(x.ua) && x.ref === `${B}/halaman?s=abc`), seen.slice(0, 2)); check("tanda dari internet", /ZoneId=3/.test(zone("pasang.exe")), zone("pasang.exe")); check("tidak ada sisa", files().join() === "pasang.exe" && !plans().length, [files(), plans()]);
  // 2. tab kosong
  delay = 0; let n = await ev("appState.tabs.length"); await click(t, "tab"); check("tautan tab baru: kartu", (await until(card)) === "tab.zip"); await until(async () => (await ev("appState.tabs.length")) === n); check("tab kosong tertutup", (await ev("appState.tabs.length")) === n); await press("now"); check("tab.zip selesai", !!(await wait("tab.zip", (x) => x.state === "done")) && same("tab.zip"), await list());
  // 3-5. yang harus tetap di WebView2
  await click(t, "once"); d = await wait("sekali.zip", (x) => x.state === "done"); check("tautan sekali pakai selesai lewat WebView2", d && !d.own && same("sekali.zip", small), [d, once]);
  await click(t, "kirim"); d = await wait("formulir.zip", (x) => x.state === "done"); check("hasil formulir lewat WebView2", d && same("formulir.zip", small), await list());
  seen = []; await click(t, "txt"); d = await wait("catatan.dat", (x) => x.state === "done"); check("jenis lain lewat WebView2", d && same("catatan.dat") && seen.length === 1, [d, seen.length]);
  // 6. tanpa kartu: Keep/Discard
  await settings({ ask: false }); await click(t, "exe"); d = await wait("pasang (1).exe", (x) => x.needsConfirm); check("tanpa kartu: menunggu Keep", !!d && !same("pasang (1).exe"), [await list(), files()]); await ipc({ type: "keep_download", id: d?.id }); check("Keep menyimpan", !!(await wait("pasang (1).exe", (x) => x.state === "done")) && same("pasang (1).exe"));
  await click(t, "exe"); d = await wait("pasang (2).exe", (x) => x.needsConfirm); await ipc({ type: "cancel_download", id: d?.id }); await wait("pasang (2).exe", (x) => x.state === "canceled"); check("Discard membuang", !files().some((f) => f.includes("(2)")) && !plans().length, files());
  // 7. jeda, tutup, buka, lanjut
  delay = 250; await click(t, "tab"); d = await wait("tab (1).zip", (x) => x.received > 2 * MB); check("berjalan", !!d, await list()); await click(t, "tab"); await sleep(1500); check("klik kedua tidak menggandakan", (await list()).filter((x) => x.filename.startsWith("tab")).length === 2, await list());
  await ipc({ type: "pause_download", id: d.id }); d = await wait("tab (1).zip", (x) => x.state === "paused"); check("jeda", d && d.received > 2 * MB, d);
  await ipc({ type: "resume_download", id: d.id }); await wait("tab (1).zip", (x) => x.state === "active"); await sleep(700);
  await ipc({ type: "close_window" }); await sleep(800); check("tutup pertama hanya memperingatkan", !!alive()); const q0 = Date.now(); await ipc({ type: "close_window" }); await until(() => !alive(), 15000); check("tutup kedua menutup", !alive()); log("  menutup dalam", Date.now() - q0, "ms");
  check("berkas sebagian dan rencana tersimpan", files().includes("tab (1).zip.zvpart") && plans().length === 1, [files(), plans()]); check("cookie tidak tertulis", !fs.readFileSync(path.join(D, "RustBrowser/downloads", plans()[0]), "utf8").includes("abc\"") && !/sesi=/.test(fs.readFileSync(path.join(D, "RustBrowser/downloads", plans()[0]), "utf8")));
  start(); await findUi(); await sleep(800); d = await wait("tab (1).zip", (x) => x.state === "paused"); check("setelah dibuka lagi: dijeda dengan kemajuan", d && d.received > 2 * MB && d.own, await list()); seen = []; delay = 0;
  await ipc({ type: "resume_download", id: d.id }); d = await wait("tab (1).zip", (x) => x.state === "done"); check("lanjut sampai selesai, isi sama", d && same("tab (1).zip"), [await list(), files()]); const asked = seen.filter((x) => x.range && x.range !== "bytes=0-0").reduce((a, x) => { const [s, e] = x.range.slice(6).split("-"); return a + (+e + 1 - +s); }, 0); check("cookie masih dikirim, tidak mulai dari nol", seen.every((x) => x.cookie === "sesi=abc") && asked < 12 * MB, [asked / MB, seen[0]]);
  // 8. ganti tautan
  const t2 = await open("dua"); delay = 60; await click(t2, "tab"); d = await wait("tab (2).zip", (x) => x.received > MB); await ipc({ type: "pause_download", id: d.id }); await wait("tab (2).zip", (x) => x.state === "paused"); dead = true; await ipc({ type: "resume_download", id: d.id }); d = await wait("tab (2).zip", (x) => x.state === "failed"); check("tautan mati: alasan jelas", /new link/.test(d?.error), d);
  await ipc({ type: "await_download_link", id: d.id, awaits: true }); await wait("tab (2).zip", (x) => x.awaitsLink); delay = 0; seen = []; await click(t2, "lain"); check("lanjut dengan tautan baru", !!(await wait("tab (2).zip", (x) => x.state === "done")) && same("tab (2).zip") && !(await item("ganti.zip")), await list()); dead = false;
  // 9. checksum, tambah tautan, folder
  d = await item("tab (2).zip"); const sum = (a) => crypto.createHash(a).update(body).digest("hex"); await ipc({ type: "check_download", id: d.id, like: sum("md5") }); check("MD5", (await wait("tab (2).zip", (x) => x.sum))?.sum[1] === sum("md5"));
  await settings({ kindFolders: true, atOnce: 1 }); await ipc({ type: "add_downloads", links: `${B}/f/seri-[08-10].mp4`, now: true }); check("tiga tautan beruntun, ke folder Videos", !!(await until(async () => (await list()).filter((x) => /^seri-/.test(x.filename) && x.state === "done").length === 3, 30000)) && ["08", "09", "10"].every((x) => same(`Videos/seri-${x}.mp4`)), [await list(), files()]); await settings({ kindFolders: false });
  // 10. incognito dan workspace memakai loginnya sendiri
  seen = []; await ipc({ type: "new_tab", url: `${B}/halaman?s=rahasia&auto=1`, incognito: true }); d = await wait("tab (3).zip", (x) => x.state === "done"); check("incognito: selesai dengan cookienya sendiri", d && d.incognito && same("tab (3).zip") && seen.filter((x) => x.p === "/f/tab.zip").every((x) => x.cookie === "sesi=rahasia"), [d, seen.map((x) => x.cookie)]); await sleep(300); check("incognito tidak tercatat", !fs.readFileSync(dataFile, "utf8").includes("tab (3)"));
  await ipc({ type: "add_workspace", name: "Kerja" }); await until(() => ev("appState.workspaces.some(w=>w.name==='Kerja')")); await ipc({ type: "switch_workspace", name: "Kerja" }); await until(() => ev("appState.activeWorkspace==='Kerja'")); const w = await open("kerja"); seen = []; await click(w, "tab"); d = await wait("tab (4).zip", (x) => x.state === "done"); check("workspace: cookienya sendiri", d && d.jar && seen.every((x) => x.cookie === "sesi=kerja"), [(await list()).slice(0, 4).map((x) => [x.filename, x.state, x.jar, x.error, x.received, x.own]), files(), seen.map((x) => [x.m, x.p, x.range])]);
  // 11. batal, batas kecepatan
  delay = 60; await click(w, "tab"); d = await wait("tab (5).zip", (x) => x.received > 0); await ipc({ type: "cancel_download", id: d.id }); await wait("tab (5).zip", (x) => x.state === "canceled"); check("batal tidak meninggalkan berkas", !files().some((f) => /\(5\)|zvpart|crdownload/.test(f)) && !plans().length, files()); delay = 0;
  await settings({ speedLimit: 4096 }); const s0 = Date.now(); await click(w, "tab"); await wait("tab (5).zip", (x) => x.state === "done"); const took = (Date.now() - s0) / 1000; check("batas 4 MB/s dipatuhi", took > 2.4 && took < 6, took); await settings({ speedLimit: 0, capture: false }); await click(w, "tab"); d = await wait("tab (6).zip", (x) => x.state === "done"); check("tangkap dimatikan: WebView2", d && !d.resumable, [(await list()).slice(0, 3), files()]);
  await ipc({ type: "clear_downloads" }); await until(async () => !(await list()).length); check("daftar kosong, berkas tetap", !(await list()).length && same("tab.zip"));
  await ipc({ type: "close_window" }); await until(() => !alive(), 10000); check("tertutup", !alive());
} catch (e) { log("ERROR", e); bad++; }
log("gagal:", bad); process.exit(bad ? 1 : 0);
