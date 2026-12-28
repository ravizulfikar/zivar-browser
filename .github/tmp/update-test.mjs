import http from "node:http"; import { spawn, spawnSync, execSync } from "node:child_process";
import fs from "node:fs"; import path from "node:path"; import { createHash } from "node:crypto";
const [,, oldSetup, newSetup, realExe, loader, devMode] = process.argv; const dev = devMode === "1";
const LA = process.env.LOCALAPPDATA, dir = path.join(LA, "Zivar Browser"), app = path.join(dir, "zivar-browser.exe");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms)); let bad = 0; const T0 = Date.now();
const check = (n, ok, extra) => { console.log(`${((Date.now() - T0) / 1000).toFixed(1)}s ${ok ? "PASS" : "FAIL"} ${n}${ok ? "" : " " + JSON.stringify(extra)}`); if (!ok) bad++; };
const until = async (f, ms = 30000) => { const end = Date.now() + ms; let v; do { try { v = await f(); if (v) return v; } catch {} await sleep(150); } while (Date.now() < end); return v; };
const setup = fs.readFileSync(newSetup), good = createHash("sha256").update(setup).digest("hex"); let digest = good, feedStatus = 200;
http.createServer(async (q, r) => {
  if (q.url === "/latest") { r.statusCode = feedStatus; return r.end(JSON.stringify({ tag_name: "v1.1.0", assets: [{ name: "ZivarBrowserSetup.exe", size: setup.length, digest: "sha256:" + digest, browser_download_url: "http://127.0.0.1:8123/files/ZivarBrowserSetup.exe" }] })); }
  if (q.url.startsWith("/files/")) { r.setHeader("content-length", setup.length); for (let i = 0; i < setup.length; i += 1 << 19) { r.write(setup.subarray(i, i + (1 << 19))); await sleep(100); } return r.end(); }
  r.setHeader("content-type", "text/html"); r.end(`<title>${q.url}</title><h1>${q.url}</h1>`);
}).listen(8123, "127.0.0.1");
const hash = (f) => createHash("sha256").update(fs.readFileSync(f)).digest("hex");
const ps = (c) => spawnSync("powershell.exe", ["-NoProfile", "-Command", c], { encoding: "utf8" }).stdout.trim();
const pids = () => ps("(Get-Process zivar-browser -ErrorAction SilentlyContinue).Id -join ','").split(",").filter(Boolean).map(Number);
const pkg = () => ps("(Get-AppxPackage Zivar.Browser).Version");
const version = () => ps("(Get-ItemProperty 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\ZivarBrowser').DisplayVersion");
const identity = (pid) => ps(`Add-Type -Name P -Namespace W -MemberDefinition '[DllImport("kernel32.dll")] public static extern IntPtr OpenProcess(uint a,bool b,int c); [DllImport("kernel32.dll",CharSet=CharSet.Unicode)] public static extern int GetPackageFullName(IntPtr h, ref uint l, System.Text.StringBuilder s);'; $h=[W.P]::OpenProcess(0x1000,$false,${pid}); $l=[uint32]300; $s=New-Object Text.StringBuilder 300; $r=[W.P]::GetPackageFullName($h,[ref]$l,$s); "$r $s"`);
let port = 9300, ui;
const targets = async () => (await fetch(`http://127.0.0.1:${port}/json`)).json();
async function cdp(t, method, params) { const ws = new WebSocket(t.webSocketDebuggerUrl); await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; }); const out = await new Promise((r) => { ws.onmessage = (e) => { const d = JSON.parse(e.data); if (d.id === 1) r(d); }; ws.send(JSON.stringify({ id: 1, method, params })); setTimeout(() => r({}), 5000); }); ws.close(); return out.result; }
const ev = async (e, t = ui) => (await cdp(t, "Runtime.evaluate", { expression: e, returnByValue: true }))?.result?.value;
const findUi = () => until(async () => { for (const t of await targets()) if (t.type === "page" && (await ev("typeof appState !== 'undefined' && !!appState && typeof updateBrowserState", t)) === "function") return (ui = t); }, 60000).then(async (t) => { if (!t) console.log("tujuan CDP:", await targets().then((l) => l.map((x) => [x.type, x.url.slice(0, 60)]), String)); return t; });
const about = async () => { await ev("openPanel('about')"); await until(title); };
const start = (exe, extra = {}) => spawn(exe, [], { cwd: path.dirname(exe), stdio: "ignore", env: { ...process.env, ...extra } });
const title = () => ev("document.getElementById('update-title')?.textContent"), note = () => ev("document.getElementById('update-note')?.textContent");
const click = (id) => ev(`document.getElementById('${id}').click()`);
const shot = async (n) => { const r = await cdp(ui, "Page.captureScreenshot", {}); if (r?.data) fs.writeFileSync(`shots/${n}.png`, Buffer.from(r.data, "base64")); };
fs.mkdirSync("shots", { recursive: true });
function data(root) { const d = path.join(root, "RustBrowser"); fs.mkdirSync(d, { recursive: true }); fs.writeFileSync(path.join(d, "data.json"), JSON.stringify({ importOffered: true, settings: { theme: "dark", sidebarMode: false, sidebarCollapsed: false, adblockEnabled: true, userAgent: "", homeUrl: "http://127.0.0.1:8123/home" } })); }
async function runUpdate() { const seen = []; await click("update-btn"); const last = await until(async () => { const t = await title(); if (seen.at(-1) !== t) seen.push(t); return /installed|not updated|up to date|available/.test(t) && t; }, 60000); return { last, seen }; }
const quietOld = () => spawnSync(oldSetup, ["/quiet"]).status;
try {
  data(process.env.APPDATA); check("pasang versi lama", quietOld() === 0); check("versi lama 1.0.0", version() === "1.0.0", version()); check("paket sesuai Developer Mode", !!pkg() === dev, pkg());
  const oldHash = hash(app); let zivar = start(app); check("UI versi lama", !!(await findUi())); const pid = zivar.pid;
  console.log("identitas Zivar lama:", identity(pid));
  await ev(`sendIpc({type:'new_tab',url:'http://127.0.0.1:8123/kedua'})`); await until(async () => /kedua/.test(await ev("appState.tabs.map(t=>t.url).join()")));
  await about(); check("About menampilkan 1.0.0", (await ev("document.getElementById('about-version').textContent")) === "Version 1.0.0"); await shot("1-about");
  feedStatus = 500; let r = await runUpdate(); check("server rusak: pesan jelas", /not updated/.test(r.last) && /500/.test(await note()), [r, await note()]);
  feedStatus = 200; digest = "0".repeat(64); r = await runUpdate(); check("unduhan rusak ditolak", /damaged/.test(await note()) && hash(app) === oldHash, [r, await note()]); await shot("2-gagal");
  digest = good; r = await runUpdate(); check("terpasang selagi terbuka", r.last === "Zivar 1.1.0 is installed", [r, await note()]); console.log(r.seen); await shot("3-siap");
  check("tahap unduh terlihat", r.seen.some((t) => /Downloading/.test(t))); check("Zivar lama tetap berjalan", zivar.exitCode === null && pids().includes(pid)); check("program di disk baru", hash(app) !== oldHash); check("registri 1.1.0", version() === "1.1.0", version());
  console.log(fs.readdirSync(dir)); const t = Date.now(); await click("update-btn"); await until(() => zivar.exitCode !== null, 40000); console.log("lama tertutup", Date.now() - t, "ms");
  await sleep(300); check("UI versi baru terbuka", !!(await findUi())); console.log("terbuka lagi", Date.now() - t, "ms"); check("versi baru 1.1.0", (await ev("appState.version")) === "1.1.0", await ev("appState.version"));
  const urls = await ev("appState.tabs.map(t=>t.url).join()"); check("tab kembali", /home/.test(urls) && /kedua/.test(urls), urls); await until(() => !spawnSync("tasklist", ["/FI", "IMAGENAME eq ZivarBrowserSetup.exe"], { encoding: "utf8" }).stdout.includes("Zivar"), 60000);
  check("hanya satu Zivar", pids().length === 1, pids()); check("berkas lama terhapus", !fs.readdirSync(dir).some((f) => /replaced|\.new/.test(f)), fs.readdirSync(dir)); const p = pkg(); check("paket versi baru", dev ? p === "1.1.0.0" : !p, p);
  const id = identity(pids()[0]); console.log("identitas Zivar baru:", id); check("identitas proses baru", dev ? id.includes("1.1.0") : id.startsWith("15700"), id);
  check("pintasan ada", fs.existsSync(path.join(process.env.APPDATA, "Microsoft/Windows/Start Menu/Programs/Zivar Browser.lnk")));
  await about(); r = await runUpdate(); check("versi baru: sudah terbaru", /up to date/.test(r.last), r); await shot("4-terbaru"); await ev("sendIpc({type:'close_window'})"); await until(() => pids().length === 0);
  // Tutup biasa tanpa menekan restart
  check("kembali ke versi lama", quietOld() === 0); await sleep(1500); zivar = start(app); await findUi(); await about(); r = await runUpdate(); check("putaran 2 terpasang", /installed/.test(r.last), [r, await note()]);
  await ev("sendIpc({type:'close_window'})"); await until(() => zivar.exitCode !== null); await sleep(1000); await until(() => !spawnSync("tasklist", ["/FI", "IMAGENAME eq ZivarBrowserSetup.exe"], { encoding: "utf8" }).stdout.includes("Zivar"), 60000);
  check("tidak terbuka sendiri", pids().length === 0, pids()); const p2 = pkg(); check("paket ikut baru", dev ? p2 === "1.1.0.0" : !p2, p2); zivar = start(app); await findUi(); check("dibuka biasa: 1.1.0", (await ev("appState.version")) === "1.1.0"); await ev("sendIpc({type:'close_window'})"); await until(() => pids().length === 0);
  // Salinan di luar folder pemasangan, dengan alamat pembaruan GitHub yang sebenarnya
  const portable = path.resolve("portable"); fs.mkdirSync(portable, { recursive: true }); fs.copyFileSync(realExe, path.join(portable, "zivar-browser.exe")); fs.copyFileSync(loader, path.join(portable, "WebView2Loader.dll")); data(path.join(portable, "appdata"));
  start(path.join(portable, "zivar-browser.exe"), { APPDATA: path.join(portable, "appdata") }); await findUi(); await about(); r = await runUpdate(); console.log("GitHub asli:", r, await note()); check("GitHub asli menjawab", /up to date|available/.test(r.last), [r, await note()]); await shot("5-portabel");
  await ev("sendIpc({type:'close_window'})"); await until(() => pids().length === 0);
  check("hapus", spawnSync(path.join(dir, "uninstall.exe"), ["/uninstall", "/quiet"]).status === 0); await sleep(5000); check("folder hilang", !fs.existsSync(dir), fs.existsSync(dir) && fs.readdirSync(dir));
} catch (e) { console.log("ERROR", e); bad++; }
console.log("gagal:", bad); process.exit(bad ? 1 : 0);
