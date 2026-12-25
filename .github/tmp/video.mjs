import http from "node:http"; import { spawn, spawnSync } from "node:child_process"; import fs from "node:fs"; import path from "node:path"; import crypto from "node:crypto";
const exe = path.resolve("out/zivar-browser.exe"), D = path.resolve("data-video"), F = path.resolve("unduhan-video"), S = path.resolve("site"), T0 = Date.now(); let bad = 0;
fs.mkdirSync(F, { recursive: true }); fs.mkdirSync(path.join(S, "hls"), { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms)), log = (...a) => console.log(((Date.now() - T0) / 1000).toFixed(1) + "s", ...a);
const check = (n, ok, extra) => { log(ok ? "PASS" : "FAIL", n, ok ? "" : JSON.stringify(extra)); if (!ok) bad++; return ok; };
const until = async (f, ms = 12000) => { const end = Date.now() + ms; let v; do { try { v = await f(); if (v) return v; } catch {} await sleep(100); } while (Date.now() < end); return v; };
const ps = (c) => spawnSync("powershell.exe", ["-NoProfile", "-Command", c], { encoding: "utf8" }).stdout.trim();
// ---- media ----
const ff = (...a) => { const r = spawnSync(path.resolve("ff/ffmpeg.exe"), ["-hide_banner", ...a], { encoding: "utf8", cwd: S }); if (r.status) log(r.stderr.slice(-600)); return r; };
ff("-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=s=1280x720:r=25:d=24", "-f", "lavfi", "-i", "sine=440:d=24", "-c:v", "libx264", "-preset", "veryfast", "-g", "50", "-pix_fmt", "yuv420p", "-c:a", "aac", "-movflags", "+faststart", "film.mp4");
ff("-y", "-loglevel", "error", "-i", "film.mp4", "-map", "0:v", "-map", "0:v", "-map", "0:a", "-c:v", "libx264", "-preset", "veryfast", "-g", "50", "-s:v:1", "640x360", "-c:a", "aac", "-f", "hls", "-hls_time", "2", "-hls_playlist_type", "vod", "-master_pl_name", "master.m3u8", "-var_stream_map", "v:0,agroup:a v:1,agroup:a a:0,agroup:a", "-hls_segment_filename", "hls/s%v_%03d.ts", "hls/v%v.m3u8");
if (fs.existsSync(path.join(S, "master.m3u8"))) fs.renameSync(path.join(S, "master.m3u8"), path.join(S, "hls/master.m3u8"));
fs.writeFileSync(path.join(S, "hls/teks.vtt"), "WEBVTT\n\n00:00:01.000 --> 00:00:04.000\nSelamat datang\n"); fs.writeFileSync(path.join(S, "hls/teks.m3u8"), "#EXTM3U\n#EXT-X-TARGETDURATION:24\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXTINF:24,\nteks.vtt\n#EXT-X-ENDLIST\n");
{ const m = fs.readFileSync(path.join(S, "hls/master.m3u8"), "utf8").replace(/(#EXT-X-STREAM-INF:[^\n\r]*)/g, '$1,SUBTITLES="s"').replace("#EXTM3U", '#EXTM3U\n#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="s",NAME="Bahasa Indonesia",LANGUAGE="id",AUTOSELECT=YES,URI="teks.m3u8"'); fs.writeFileSync(path.join(S, "hls/berteks.m3u8"), m); }
log("media", fs.readdirSync(S), fs.readdirSync(path.join(S, "hls")).length); const film = fs.readFileSync(path.join(S, "film.mp4"));
/** Length in seconds and errors when the whole file is decoded. */
const probe = (f) => { const p = path.join(F, f), i = spawnSync(path.resolve("ff/ffmpeg.exe"), ["-hide_banner", "-i", p, "-f", "null", "-"], { encoding: "utf8" }).stderr; const e = spawnSync(path.resolve("ff/ffmpeg.exe"), ["-v", "error", "-i", p, "-f", "null", "-"], { encoding: "utf8" }).stderr; const m = /Duration: (\d+):(\d+):([\d.]+)/.exec(i) || []; return { sec: +m[1] * 3600 + +m[2] * 60 + +m[3], size: /Video:.*?(\d{3,4}x\d{3,4})/.exec(i)?.[1], audio: /Audio: (\w+)/.exec(i)?.[1], e }; };
const whole = (p) => Math.abs(p.sec - 24) < 0.7 && !p.e;
// ---- server ----
let slow = 0, seen = [];
const srv = http.createServer(async (q, r) => {
  const u = new URL(q.url, "http://" + q.headers.host), cookie = q.headers.cookie || ""; seen.push({ m: q.method, h: q.headers.host, p: u.pathname, range: q.headers.range, cookie, ua: q.headers["user-agent"], ref: q.headers.referer });
  const html = (title, body) => { r.setHeader("content-type", "text/html; charset=utf-8"); if (u.searchParams.get("s")) r.setHeader("set-cookie", `sesi=${u.searchParams.get("s")}; Path=/; Max-Age=9999; HttpOnly`); r.end(`<!doctype html><title>${title}</title><body style="margin:0">${body}`); };
  if (u.pathname === "/polos") return html("Film polos", `<video id=v src="/film.mp4" width=640 height=360 muted autoplay loop></video>`);
  if (u.pathname === "/alir") return html("Film alir: bagian 1", `<video id=v width=640 height=360 muted autoplay loop></video><script>(async()=>{for(const x of ['master','v0'])await fetch('/hls/'+x+'.m3u8');v.src=URL.createObjectURL(await(await fetch('/film.mp4')).blob())})()</script>`);
  if (u.pathname === "/bingkai") return html("Halaman luar", `<iframe id=f src="http://localhost:8123/alir" width=700 height=420 style="border:0"></iframe>`);
  if (u.pathname === "/tertanam") return html("Film tertanam", `<video src="/hls/master.m3u8" width=640 height=360></video>`);
  if (u.pathname === "/berteks") return html("Film berteks", `<video src="/hls/master.m3u8" width=640 height=360><track kind=subtitles srclang=id src="/hls/teks.vtt"></video>`);
  if (u.pathname === "/kosong") return html("Tidak ada film", `<p>kosong</p>`);
  const own = u.hostname === "localhost" ? /^http:\/\/localhost:8123\//.test(q.headers.referer || "") : /sesi=/.test(cookie), f = path.join(S, path.normalize(u.pathname));
  if (!own) { r.statusCode = 403; return r.end("masuk dulu"); } if (!fs.existsSync(f)) { r.statusCode = 404; return r.end(); }
  const b = fs.readFileSync(f), m = /^bytes=(\d+)-(\d*)$/.exec(q.headers.range || ""), s = m ? +m[1] : 0, e = m && m[2] ? Math.min(+m[2] + 1, b.length) : b.length;
  r.statusCode = m ? 206 : 200; if (m) r.setHeader("content-range", `bytes ${s}-${e - 1}/${b.length}`); r.setHeader("accept-ranges", "bytes"); r.setHeader("etag", `"${b.length}"`); r.setHeader("content-length", e - s);
  r.setHeader("content-type", { ".mp4": "video/mp4", ".m3u8": "application/vnd.apple.mpegurl", ".ts": "video/mp2t", ".vtt": "text/vtt" }[path.extname(f)]); if (slow && f.endsWith(".ts")) await sleep(slow); r.end(b.subarray(s, e)); });
srv.listen(8123, "127.0.0.1"); http.createServer((q, r) => srv.emit("request", q, r)).listen(8123, "::1");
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

const card = () => ev("document.getElementById('download-ask').classList.contains('open') ? document.getElementById('download-ask-name').value : ''");
const press = (a) => ev(`document.querySelector('#download-ask [data-answer=${a}]').click()`);
const files = () => fs.readdirSync(F).sort(), plans = () => { try { return fs.readdirSync(path.join(D, "RustBrowser/downloads")).filter((f) => f !== "lock"); } catch { return []; } };
const runs = () => { try { return fs.readdirSync(path.join(D, "RustBrowser/video-tools")).filter((f) => f.startsWith("run-") || f.endsWith(".new")); } catch { return []; } };
const tools = () => ps("(Get-Process yt-dlp,ffmpeg,deno -ErrorAction SilentlyContinue).Name -join ','");
const settings = async (c) => { await ev(`saveDownloadSettings(${JSON.stringify(c)})`); await sleep(300); };
const watch = () => ev("(()=>{if(window.__c===undefined){window.__c=null;const o=window.onVideo;window.onVideo=(c)=>{window.__c=c;o(c)}}})()");
const step = async () => JSON.parse(await ev("JSON.stringify(window.__c)"));
const at = (s, ms = 60000) => until(async () => { const c = await step(); return c && [].concat(s).includes(c.step) ? c : null; }, ms);
const answer = (a) => ev(`document.querySelector('#video-ask [data-answer=${a}]').click()`);
const visit = async (p, incognito = false) => { await ipc({ type: "new_tab", url: B + p, incognito }); return until(async () => { for (const t of await targets()) if (t.type === "page" && t.url === B + p && await ev("document.readyState==='complete'", t)) return t; }); };
const mouse = (t, type, x, y) => cdp(t, "Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
/** Moves over the video and presses the button in its corner. */
const button = async (t) => { await sleep(1500); await mouse(t, "mouseMoved", 200, 200); await sleep(200); await mouse(t, "mouseMoved", 220, 210); await sleep(500); await mouse(t, "mouseMoved", 550, 26); await sleep(200); await mouse(t, "mousePressed", 550, 26); await mouse(t, "mouseReleased", 550, 26); };
const choose = async (label, name) => { const c = await at("choose"); if (!c) return null; const i = c.choices.findIndex((x) => x.label.includes(label)); await ev(`(()=>{document.querySelectorAll('#video-ask input[type=radio]')[${i}].click();${name ? `document.getElementById('video-ask-name').value=${JSON.stringify(name)}` : ""}})()`); await answer("yes"); return c; };
const secret = (word) => { const hit = []; const walk = (d) => { for (const e of fs.readdirSync(d, { withFileTypes: true })) { const p = path.join(d, e.name); if (e.isDirectory()) { if (!/WebView|webview|EBWeb|profile|yt-dlp-|deno-|ffmpeg-/.test(e.name)) walk(p); } else try { if (fs.readFileSync(p).includes(word)) hit.push(p); } catch {} } }; walk(path.join(D, "RustBrowser")); walk(F); return hit; };
fs.mkdirSync(path.join(D, "RustBrowser"), { recursive: true }); const dataFile = path.join(D, "RustBrowser/data.json");
fs.writeFileSync(dataFile, JSON.stringify({ importOffered: true, settings: { theme: "dark", sidebarMode: false, sidebarCollapsed: false, adblockEnabled: true, userAgent: "", homeUrl: "about:blank", downloadDir: F, downloads: { keepGoing: false } } }));
try {
  start(); check("UI terbuka", !!(await findUi())); await sleep(1000); await watch();
  // 1. berkas video biasa: tanpa alat tambahan
  const p = await visit("/polos?s=rahasiaku"); await button(p); const c1 = await until(card, 8000); check("video biasa: kartu unduhan biasa", c1 === "Film polos.mp4", [c1, await step(), seen.slice(-5)]);
  if (c1) { await press("now"); const d = await wait("Film polos.mp4", (x) => x.state === "done"); check("video biasa sama persis", d && fs.readFileSync(path.join(F, "Film polos.mp4")).equals(film), [await list(), files()]); }
  // 2. alat: ditanya, dipasang
  const a = await visit("/alir?s=rahasiaku"); await button(a); const c2 = await at(["tools", "failed"]); check("streaming: bertanya sebelum mengambil alat", c2?.step === "tools" && !fs.existsSync(path.join(D, "RustBrowser/video-tools")), c2);
  const i0 = Date.now(); let seenPercent = 0; await answer("yes"); let c = await until(async () => { const x = await step(); if (x?.step === "installing") seenPercent = Math.max(seenPercent, x.percent); return x && ["choose", "failed"].includes(x.step) ? x : null; }, 240000);
  for (let n = 0; n < 2 && c?.step === "failed"; n++) { log("  gagal:", c.message); await sleep(3000); await answer("yes"); c = await at(["tools", "choose"], 5000); if (c?.step === "tools") { await answer("yes"); c = await until(async () => { const x = await step(); return x && ["choose", "failed"].includes(x.step) ? x : null; }, 240000); } }
  log("  alat + mencari", Date.now() - i0, "ms, persen", seenPercent); check("pilihan kualitas", c?.step === "choose" && c.choices.some((x) => x.label.startsWith("720p")) && c.choices.some((x) => x.label.startsWith("360p")) && c.choices.some((x) => /MP3/.test(x.label)), c);
  log("  pilihan:", JSON.stringify(c)); log("  isi folder alat:", ps(`Get-ChildItem -Recurse '${path.join(D, "RustBrowser/video-tools")}' | ForEach-Object { "$($_.FullName.Substring(${D.length})) $($_.Length)" } | Select-Object -First 12`));
  // 3. unduh 720p dari halaman yang perlu login
  seen = []; await choose("720p"); let d = await wait("Film alir_ bagian 1.mp4", (x) => ["done", "failed"].includes(x.state), 60000) || (await list())[0]; check("720p selesai", d?.state === "done", [await list(), files()]); let q = d?.state === "done" ? probe(d.filename) : null; check("720p utuh, ada suara", q && whole(q) && q.size === "1280x720" && !!q.audio, q);
  check("cookie dan asal dikirim", seen.length > 5 && seen.every((x) => x.cookie === "sesi=rahasiaku" && x.ref?.startsWith(B)), seen.slice(0, 2)); check("tidak ada sisa", !plans().length && !runs().length && !files().some((f) => /zvpart/.test(f)), [plans(), runs(), files()]);
  check("tanda dari internet", (() => { try { return /ZoneId=3/.test(fs.readFileSync(path.join(F, d.filename) + ":Zone.Identifier", "utf8")); } catch { return false; } })());
  // 4. MP3
  await button(a); await choose("MP3", "Lagu"); d = await wait("Lagu.mp3", (x) => ["done", "failed"].includes(x.state), 60000); q = d?.state === "done" ? probe("Lagu.mp3") : null; check("MP3 utuh", q && whole(q) && q.audio === "mp3" && !q.size, [q, d]);
  // 5. jeda, tutup, buka, lanjut
  slow = 1500; await button(a); await choose("720p", "Panjang"); d = await wait("Panjang.mp4", (x) => x.state === "active" && x.received > 200000, 40000); check("berjalan", !!d, await list()); check("cookie tidak ditulis ke disk saat berjalan", !secret("sesi=").length, secret("sesi="));
  await ipc({ type: "pause_download", id: d?.id }); d = await wait("Panjang.mp4", (x) => x.state === "paused"); await sleep(500); check("jeda menghentikan alat", !!d && !tools(), [d, tools()]);
  await ipc({ type: "resume_download", id: d?.id }); await wait("Panjang.mp4", (x) => x.state === "active"); await sleep(4000); await ipc({ type: "close_window" }); await sleep(800); await ipc({ type: "close_window" }); await until(() => !alive(), 15000); check("Zivar tertutup, alat ikut berhenti", !alive() && !tools(), [alive(), tools()]);
  start(); await findUi(); await sleep(800); await watch(); d = await wait("Panjang.mp4", (x) => x.state === "paused"); check("dibuka lagi: dijeda dengan kemajuan", d && d.received > 0 && d.video, await list()); slow = 0; seen = []; await ipc({ type: "resume_download", id: d?.id }); d = await wait("Panjang.mp4", (x) => ["done", "failed"].includes(x.state), 60000); q = d?.state === "done" ? probe("Panjang.mp4") : null; check("lanjut sampai utuh", q && whole(q), [q, d]); const segs = seen.filter((x) => x.p.endsWith(".ts")).length; check("tidak mulai dari nol", segs < 24, segs);
  // 6. batal
  slow = 1500; const a2 = await visit("/alir?s=rahasiaku&n=2"); await button(a2); await choose("360p", "Batal"); d = await wait("Batal.mp4", (x) => x.received > 0, 40000); await ipc({ type: "cancel_download", id: d?.id }); await wait("Batal.mp4", (x) => x.state === "canceled"); await until(() => !plans().length && !runs().length && !tools(), 5000); check("batal tidak meninggalkan apa pun", !!d && !plans().length && !runs().length && !tools() && !files().some((f) => /Batal|zvpart/.test(f)), [d, plans(), runs(), files()]); slow = 0;
  // 7. bingkai dari situs lain
  const b = await visit("/bingkai?s=rahasiaku"); await button(b); c = await choose("360p", "Bingkai"); check("video di dalam bingkai ditemukan", !!c, await step()); d = await wait("Bingkai.mp4", (x) => ["done", "failed"].includes(x.state), 60000); q = d?.state === "done" ? probe("Bingkai.mp4") : null; check("video di dalam bingkai utuh", q && whole(q) && q.size === "640x360", [q, d]);
  // 8. halaman tanpa video, lewat menu
  await visit("/kosong?s=rahasiaku"); await ev("document.getElementById('m-video').click()"); c = await at("failed"); check("halaman tanpa video: alasan", !!c?.message, await step()); log("  ", c?.message); await answer("cancel"); check("kartu tertutup", !!(await until(async () => (await step()) === null, 3000)));
  // 9. incognito
seen = []; await ipc({ type: "new_tab", url: B + "/tertanam?s=samaran", incognito: true }); await until(() => ev("appState.tabs.some(t=>t.title==='Film tertanam')")); await sleep(500); await ev("document.getElementById('m-video').click()"); check("video dari menu, dengan login", !!(await choose("360p", "Samar")), await step()); d = await wait("Samar.mp4", (x) => ["done", "failed"].includes(x.state), 60000); check("incognito memakai cookienya sendiri", d?.state === "done" && d.incognito && seen.some((x) => x.p.endsWith(".ts")) && seen.filter((x) => x.p.endsWith(".ts")).every((x) => x.cookie === "sesi=samaran"), [d, seen.slice(0, 2)]); await sleep(300); check("incognito tidak tercatat", !secret("Samar").filter((f) => !f.startsWith(F)).length && !secret("sesi=samaran").length && !plans().length, [secret("Samar"), plans()]);
  // 10. batas kecepatan dan DNS sendiri (lewat penerus lokal)
  await ipc({ type: "set_dns", server: "1.1.1.1" }); await sleep(500); await ipc({ type: "close_window" }); await sleep(800); if (alive()) await ipc({ type: "close_window" }).catch(() => {}); await until(() => !alive(), 10000); start(); await findUi(); await sleep(800); await watch(); await settings({ speedLimit: 512 });
  const e = await visit("/alir?s=rahasiaku&n=3"); await button(e); await choose("720p", "Pelan"); await wait("Pelan.mp4", (x) => x.state === "active", 30000); const s0 = Date.now(); d = await wait("Pelan.mp4", (x) => ["done", "failed"].includes(x.state), 90000); const took = (Date.now() - s0) / 1000; q = d?.state === "done" ? probe("Pelan.mp4") : null; const kb = fs.existsSync(path.join(F, "Pelan.mp4")) ? fs.statSync(path.join(F, "Pelan.mp4")).size / 1024 : 0; check("DNS sendiri + batas 512 KB/s", q && whole(q) && took > kb / 512 * 0.6, [took, kb, d]); log("  ", took, "s untuk", Math.round(kb), "KB");
  // 10b. subtitle
  await settings({ speedLimit: 0 }); await visit("/berteks?s=rahasiaku"); await ev("document.getElementById('m-video').click()"); c = await at(["choose", "failed"]); check("bahasa subtitle ditawarkan", c?.subtitles?.some((x) => x.code === "id" && !x.isAutomatic), c);
  await ev("(()=>{const s=document.getElementById('video-ask-subtitles');if(s)s.selectedIndex=1})()"); await choose("360p", "Berteks"); d = await wait("Berteks.mp4", (x) => ["done", "failed"].includes(x.state), 60000); q = d?.state === "done" ? probe("Berteks.mp4") : null; const text = q && spawnSync(path.resolve("ff/ffmpeg.exe"), ["-v", "error", "-i", path.join(F, "Berteks.mp4"), "-map", "0:s:0", "-f", "srt", "-"], { encoding: "utf8" }); check("subtitle ada di dalam video", q && whole(q) && /Selamat datang/.test(text.stdout), [q, d, text?.stdout, text?.stderr, files()]);
  // 11. setelan mati
  await settings({ speedLimit: 0, videoButton: false }); const z = await visit("/alir?s=rahasiaku&n=4"); await button(z); await sleep(1500); check("setelan mati: tidak ada tombol", (await step()) === null, await step());
  // 12. alat di About: nama, versi, hapus, pasang lagi
  await ipc({ type: "open_page", page: "about" }); const shown = async (f, ms = 8000) => until(async () => { const t = await ev("document.getElementById('about-tools')?.innerText || ''"); return f(t) ? t : null; }, ms); let t = await shown((x) => x.includes("All tools are installed")); log("  ", JSON.stringify(t)); check("About: nama dan versi alat", /yt-dlp/.test(t) && /Deno/.test(t) && /FFmpeg/.test(t) && (t.match(/\d+\.\d+\.\d+/g) || []).length === 3, await ev("JSON.stringify(toolsState)"));
  await ipc({ type: "remove_tools" }); t = await shown((x) => (x.match(/Not installed/g) || []).length === 3); check("About: alat dihapus", !!t && !fs.readdirSync(path.join(D, "RustBrowser/video-tools")).some((f) => /^(yt-dlp|deno|ffmpeg)-/.test(f)), await ev("JSON.stringify(toolsState)")); await ipc({ type: "install_tools" }); t = await shown((x) => x.includes("All tools are installed") || /could not|try again/i.test(x), 120000); check("About: alat dipasang lagi", t?.includes("All tools are installed"), t);
  await ipc({ type: "close_window" }); await sleep(800); if (alive()) await ipc({ type: "close_window" }).catch(() => {}); await until(() => !alive(), 10000); check("tertutup", !alive() && !tools());
} catch (e) { log("ERROR", e); bad++; }
log("gagal:", bad); process.exit(bad ? 1 : 0);
