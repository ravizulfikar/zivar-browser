import http from "node:http"; import { spawn, spawnSync } from "node:child_process"; import fs from "node:fs"; import path from "node:path"; import crypto from "node:crypto";
const exe = path.resolve("out/zivar-browser.exe"), D = path.resolve("data-lanjut"), F = path.resolve("unduhan-lanjut"), T0 = Date.now(); let bad = 0;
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
  const situs = { "/situs/": '<a href="satu.zip">1</a><a href="dalam/">d</a><a href="/logout">x</a><a href="gambar.png">g</a>', "/situs/dalam/": '<a href="dua.zip">2</a><a href="lebih/">l</a>', "/situs/dalam/lebih/": '<a href="tiga.zip">3</a>' }[u.pathname];
  if (situs || u.pathname === "/logout") { r.setHeader("content-type", "text/html"); return r.end(/sesi=/.test(cookie) ? situs || "keluar" : "masuk dulu"); }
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
fs.mkdirSync(path.join(D, "RustBrowser"), { recursive: true }); const dataFile = path.join(D, "RustBrowser/data.json"), saved = () => JSON.parse(fs.readFileSync(dataFile, "utf8"));
fs.writeFileSync(dataFile, JSON.stringify({ importOffered: true, settings: { theme: "dark", sidebarMode: false, sidebarCollapsed: false, adblockEnabled: true, userAgent: "", homeUrl: "about:blank", downloadDir: F, downloads: { ask: false } } }));
const pad = (n) => String(n).padStart(2, "0"), clock = (hours) => `${pad((new Date().getHours() + hours) % 24)}:00`;
const web = () => +ps(`@(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { $_.CommandLine -like '*data-lanjut*' }).Count`);
/** Sends a message to the hidden window, as Windows does when the icon is clicked. */
const tray = (wparam, lparam, msg = 0x8001) => ps(`Add-Type -Namespace W -Name U -MemberDefinition '[DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c,string t); [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);'; $h=[W.U]::FindWindow('ZivarBrowserBackground',[NullString]::Value); [W.U]::PostMessage($h,${msg},[IntPtr]${wparam},[IntPtr]${lparam})`);
const copy = (t) => ps(`Set-Clipboard -Value '${t}'`);
const over = (name, ms) => wait(name, (x) => ["done", "failed"].includes(x.state), ms);
const bytes = () => seen.filter((x) => x.range && x.range !== "bytes=0-0").reduce((a, x) => { const [s, e] = x.range.slice(6).split("-"); return a + (+e + 1 - +s); }, 0) / MB;
const steps = {
  async situs() {
    await ev("Object.assign(grabView,{isRunning:true,pages:0,links:[],picked:new Set()})"); await ipc({ type: "grab_site", order: { address: "127.0.0.1:8123/situs/", depth: 1, types: "" } }); await until(() => ev("!grabView.isRunning && grabView.pages > 0"), 5000);
    const names = await ev("grabView.links.map(l=>l.name).join()"); check("pencari berkas: berkas sampai satu klik", names === "satu.zip,gambar.png,dua.zip", [names, await ev("JSON.stringify(grabView)")]);
    check("pencari berkas: login dipakai, tidak menekan keluar", seen.filter((x) => x.p.startsWith("/situs/")).every((x) => x.cookie) && !seen.some((x) => x.p === "/logout"), seen);
    seen = []; await ipc({ type: "add_grabbed", picked: [0, 2], now: true }); check("berkas pilihan terunduh", !!(await over("dua.zip")) && !!(await over("satu.zip")) && same("satu.zip") && same("dua.zip") && !(await item("gambar.png")), await list()); check("asalnya halaman masing-masing", seen.find((x) => x.p.endsWith("dua.zip"))?.ref === `${B}/situs/dalam/`, seen.slice(0, 3)); },
  async jadwal() {
    delay = 150; await ipc({ type: "add_downloads", links: `${B}/f/malam.zip`, now: true }); let d = await wait("malam.zip", (x) => x.received > MB); check("jadwal: berjalan dulu", !!d, await list());
    await settings({ schedule: { on: true, from: clock(2), to: clock(3), days: [0, 1, 2, 3, 4, 5, 6] } }); d = await wait("malam.zip", (x) => x.state === "queued"); await sleep(500); check("di luar jadwal: menunggu dengan kemajuan", d && d.received > MB && (await ev("appState.downloadsWait")), [await list(), await ev("JSON.stringify(appState.settings.downloads.schedule)")]);
    await ipc({ type: "add_downloads", links: `${B}/f/siang.zip`, now: true }); await sleep(800); check("yang baru ikut menunggu", (await item("siang.zip"))?.state === "queued", await list()); delay = 0;
    await ipc({ type: "start_download", id: (await item("siang.zip")).id }); check("mulai sekarang", (await over("siang.zip"))?.state === "done" && (await item("malam.zip")).state === "queued", await list());
    await settings({ schedule: { on: true, from: clock(0), to: clock(2), days: [0, 1, 2, 3, 4, 5, 6] } }); check("jadwal dibuka: lanjut sampai selesai", (await over("malam.zip"))?.state === "done" && same("malam.zip"), await list()); await settings({ schedule: { on: false, from: "22:00", to: "06:00", days: [1] } }); },
  async salin() {
    copy(`${B}/f/sebelum.exe`); await sleep(500); check("papan klip: diam selama mati", !(await card())); await settings({ clipboard: true }); copy(`${B}/halaman?s=x`); await sleep(800); check("papan klip: halaman biasa dibiarkan", !(await card()));
    copy(`${B}/f/salinan.exe`); check("papan klip: tautan berkas ditawarkan", (await until(card, 6000)) === "salinan.exe" && (await item("salinan.exe"))?.state === "asking", await list()); await press("now"); let d = await wait("salinan.exe", (x) => ["done", "failed"].includes(x.state)); check("papan klip: selesai", d?.state === "done" && same("salinan.exe"), d);
    copy("teks biasa"); copy(`${B}/f/salinan.exe`); await sleep(1000); check("tidak menawarkan dua kali", !(await card())); await settings({ clipboard: false }); },
  async setelah() {
    await ipc({ type: "set_after_downloads", action: "sleep" }); await ipc({ type: "add_downloads", links: `${B}/f/akhir.zip`, now: true }); await over("akhir.zip"); check("hitung mundur muncul", !!(await until(() => ev("document.getElementById('after-card').classList.contains('open') && /sleep in \\d+ second/.test(document.getElementById('after-title').textContent)"), 4000)), await ev("document.getElementById('after-title').textContent"));
    await ipc({ type: "answer_after_downloads", now: false }); check("dibatalkan, hanya sekali", !!(await until(() => ev("!document.getElementById('after-card').classList.contains('open') && appState.afterDownloads==='nothing'"), 3000))); },
  async jaringan() {
    await ipc({ type: "list_networks" }); await until(() => ev("!!networkList")); const n = JSON.parse(await ev("JSON.stringify(networkList)")); log("  jaringan:", JSON.stringify(n)); check("daftar jaringan", n?.length > 0 && n.every((x) => x.name && x.kind), n); },
  async belakang() {
    delay = 200; await settings({ atOnce: 1 }); await ipc({ type: "add_downloads", links: `${B}/f/b1.zip\n${B}/f/b2.exe`, now: true }); await until(async () => (await list()).some((x) => x.received > MB && x.state === "active")); const before = web(); const tab = await ev("appState.tabs.length"); const pid = alive();
    await ipc({ type: "close_window" }); await until(() => web() === 0, 10000); check("jendela tertutup: halaman hilang, Zivar tetap", before > 0 && web() === 0 && alive() === pid, [before, web(), pid, alive()]);
    delay = 30; await until(() => !alive(), 40000); check("selesai tanpa jendela, lalu menutup sendiri", !alive() && same("b1.zip"), [files(), saved().downloads.slice(0, 2)]); check("tercatat selesai", saved().downloads.find((x) => x.filename === "b1.zip")?.state === "done", saved().downloads.slice(0, 2)); },
  async ambil() {
    start(); await findUi(); let e = await wait("b2.exe", (x) => x.needsConfirm, 8000); check("exe tanpa jendela: Keep ditanyakan saat dibuka lagi", !!e, await list()); await ipc({ type: "keep_download", id: e?.id }); check("exe disimpan utuh", (await over("b2.exe"))?.state === "done" && same("b2.exe") && !plans().length, [await list(), files()]); delay = 200; await ipc({ type: "add_downloads", links: `${B}/f/alih.zip`, now: true }); await wait("alih.zip", (x) => x.received > 3 * MB, 20000); const old = alive(); await ipc({ type: "close_window" }); await until(() => web() === 0, 10000); await sleep(1500);
    seen = []; const s0 = Date.now(); start(); await until(() => alive() && !alive().includes(old), 15000); check("dibuka lagi: yang lama menyerahkan", alive() && !alive().includes(old) && !alive().includes(","), [old, alive()]); await findUi(); log("  terbuka setelah", Date.now() - s0, "ms"); let d = await wait("alih.zip", (x) => x.state === "active", 8000); check("unduhan lanjut sendiri di jendela baru", !!d && d.received > 3 * MB, await list()); delay = 0; d = await over("alih.zip"); check("utuh, tidak mulai dari nol", d?.state === "done" && same("alih.zip") && bytes() < 11, [d, bytes()]); check("cookie masih dikirim", seen.every((x) => x.cookie), seen.slice(0, 2)); },
  async ikon() {
    delay = 200; await ipc({ type: "add_downloads", links: `${B}/f/ikon.zip`, now: true }); await wait("ikon.zip", (x) => x.received > 2 * MB, 20000); const old = alive(); await ipc({ type: "close_window" }); await until(() => web() === 0, 10000); await sleep(500); log("  klik ikon:", tray(0, 0x202)); await until(() => alive() && !alive().includes(old), 15000); check("klik ikon membuka jendela", !!(await findUi()) && !alive().includes(old), [old, alive()]); check("unduhan lanjut", !!(await wait("ikon.zip", (x) => x.state === "active" && x.received > 2 * MB, 8000)), await list()); },
  async tidur() {
    await ipc({ type: "set_after_downloads", action: "sleep" }); await ipc({ type: "close_window" }); await until(() => web() === 0, 10000); delay = 0; await until(() => same("ikon.zip"), 20000); await sleep(4000); check("menunggu satu menit sebelum tidur", !!alive()); tray(0, 0x405); await until(() => !alive(), 10000); check("klik pesan membatalkan, lalu menutup", !alive(), alive()); },
  async ulang() {
    start(); await findUi(); await sleep(800); delay = 200; await ipc({ type: "add_downloads", links: `${B}/f/ulang.zip`, now: true }); await wait("ulang.zip", (x) => x.received > 2 * MB, 20000); const old = alive(); await ipc({ type: "restart" }); await sleep(800); await ipc({ type: "restart" }); await until(() => alive() && !alive().includes(old), 20000); await findUi(); check("mulai ulang: unduhan lanjut sendiri", !!(await wait("ulang.zip", (x) => x.state === "active" && x.received > 2 * MB, 10000)), await list()); delay = 0; check("mulai ulang: utuh", (await over("ulang.zip"))?.state === "done" && same("ulang.zip"), await list()); },
  async mati() {
    await settings({ keepGoing: false }); delay = 200; await ipc({ type: "add_downloads", links: `${B}/f/mati.zip`, now: true }); await wait("mati.zip", (x) => x.received > 0); await ipc({ type: "close_window" }); await sleep(800); check("setelan mati: memperingatkan", !!alive()); await ipc({ type: "close_window" }); await until(() => !alive(), 10000); check("setelan mati: menutup dan menjeda", !alive() && saved().downloads.find((x) => x.filename === "mati.zip")?.state === "paused", saved().downloads[0]); },
};
start(); check("UI terbuka", !!(await findUi())); await sleep(1000); await open("abc");
for (const [name, run] of Object.entries(steps)) { log("==", name); try { await run(); } catch (e) { log("ERROR", name, e); bad++; if (!alive()) { start(); await findUi(); await sleep(800); } } }
log("gagal:", bad); process.exit(bad ? 1 : 0);
