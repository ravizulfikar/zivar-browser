import { spawn, spawnSync } from "node:child_process"; import fs from "node:fs"; import path from "node:path"; import http from "node:http";
const [,, oldSetup, newSetup, realExe] = process.argv; let bad = 0; const T0 = Date.now(), sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const check = (n, ok, x) => { console.log(((Date.now() - T0) / 1000).toFixed(1) + "s", ok ? "PASS" : "FAIL", n, ok ? "" : JSON.stringify(x)); if (!ok) bad++; };
const until = async (f, ms = 30000) => { const end = Date.now() + ms; let v; do { try { v = await f(); if (v) return v; } catch {} await sleep(150); } while (Date.now() < end); return v; };
const ps = (c) => spawnSync("powershell.exe", ["-NoProfile", "-Command", c], { encoding: "utf8" }).stdout.trim();
const dir = path.join(process.env.LOCALAPPDATA, "Zivar Browser"), app = path.join(dir, "zivar-browser.exe"), dataFile = path.join(process.env.APPDATA, "RustBrowser/data.json");
const version = () => ps("(Get-ItemProperty 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\ZivarBrowser').DisplayVersion");
const wins = () => ps("(Get-Process zivar-browser -EA SilentlyContinue | ? MainWindowHandle -ne 0).Count"), close = async () => { ps("Get-Process zivar-browser -EA SilentlyContinue | % { $_.CloseMainWindow() }"); return until(() => ps("(Get-Process zivar-browser -EA SilentlyContinue | measure).Count") === "0"); };
let cookies = []; http.createServer((q, r) => { cookies.push(q.headers.cookie || ""); r.setHeader("set-cookie", "masuk=ya; Max-Age=99999; Path=/"); r.setHeader("content-type", "text/html"); r.end("<title>masuk</title>ok"); }).listen(8123, "127.0.0.1");
try {
  fs.mkdirSync(path.dirname(dataFile), { recursive: true }); fs.writeFileSync(dataFile, JSON.stringify({ importOffered: true, bookmarks: [{ title: "Simpan", url: "https://zivar.my.id/" }], workspaces: ["Default", "Kerja"], settings: { theme: "light", sidebarMode: false, sidebarCollapsed: false, adblockEnabled: true, userAgent: "", homeUrl: "http://127.0.0.1:8123/" } }));
  check("pasang 0.9.0 rilis", spawnSync(oldSetup, ["/quiet"]).status === 0 && version() === "0.9.0", version());
  spawn(app, [], { stdio: "ignore", cwd: dir }); check("0.9.0 berjalan", await until(() => cookies.length > 0 && wins() === "1", 60000)); await sleep(3000); check("0.9.0 tertutup", await close());
  await sleep(1500); check("pasang 1.0.0 di atasnya", spawnSync(newSetup, ["/quiet"]).status === 0 && version() === "1.0.0", version()); check("isi installer = hasil build", fs.readFileSync(app).equals(fs.readFileSync(realExe)));
  cookies = []; spawn(app, [], { stdio: "ignore", cwd: dir }); check("1.0.0 berjalan", await until(() => cookies.length > 0 && wins() === "1", 60000)); check("login di workspace utama tetap", cookies[0].includes("masuk=ya"), cookies); await sleep(3000); check("1.0.0 tertutup", await close());
  const d = JSON.parse(fs.readFileSync(dataFile, "utf8")); check("bookmark, tema, dan workspace tetap", d.bookmarks[0]?.title === "Simpan" && d.settings.theme === "light" && d.workspaces.join() === "Default,Kerja", d); check("DNS/proxy ikut sistem", d.settings.connection?.dns === "" && d.settings.connection?.proxy === "system", d.settings.connection);
  check("hapus", spawnSync(path.join(dir, "uninstall.exe"), ["/uninstall", "/quiet"]).status === 0); await until(() => !fs.existsSync(dir)); check("folder hilang", !fs.existsSync(dir));
} catch (e) { console.log("ERROR", e); bad++; } console.log("gagal:", bad); process.exit(bad ? 1 : 0);
