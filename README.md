<p align="center">
  <img src="assets/logo.png" width="128" alt="ZIVAR Browser logo">
</p>

<h1 align="center">ZIVAR Browser</h1>

<p align="center">
  A lightweight, developer-focused desktop web browser built with Rust &amp; native WebView.<br>
  Multi-session containers, Audio FX studio, Postman-style API client, and local AES-256-GCM vault. For Windows, macOS, and Linux.
</p>

<p align="center">
  <a href="https://github.com/ravizulfikar/zivar-browser/releases/latest"><img alt="release" src="https://img.shields.io/github/v/release/ravizulfikar/zivar-browser?label=release"></a>
  <img alt="platform" src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-33b5e5">
  <img alt="rust" src="https://img.shields.io/badge/built%20with-Rust-0099cc">
</p>

<p align="center">
  <b>English</b> · <a href="README.id.md">Bahasa Indonesia</a>
</p>

<p align="center">
  <a href="https://github.com/ravizulfikar/zivar-browser/releases/latest">Download</a> ·
  <a href="#features">Features</a> ·
  <a href="#installation">Install</a> ·
  <a href="#keyboard-shortcuts">Shortcuts</a> ·
  <a href="#build-from-source">Development</a>
</p>

<p align="center">
  <a href="https://youtu.be/IwKMPEOX5U8"><img src="docs/video/cover-en.png" width="640" alt="Watch the ZIVAR Browser video (1 minute)"></a><br>
  <a href="https://youtu.be/IwKMPEOX5U8">Watch the video on YouTube (1 minute)</a>
</p>

---

## What is ZIVAR Browser?

A fast, custom native desktop browser written in Rust (`wry` + `tao` + Microsoft Edge WebView2) designed for daily browsing, multimedia, and web development without Electron overhead.

Everything runs locally with zero telemetry — your bookmarks, history, containers, credentials, and API collections stay on your machine and are never synced. On Windows, Zivar encrypts its own files for your account; the engine's profile (cache and website storage) relies on disk encryption such as BitLocker.

## Features

**Browsing & Multi-Session**
- **Multi-Session Containers**: Firefox-style isolated cookie & storage sessions per tab (`Personal`, `Work`, `Shopping`, `Banking`, plus custom containers) and Incognito mode.
- **Workspaces & Split View**: group tabs by workspace, view 2 pages side-by-side (50/50 Split View), or switch between minimal Top Bar and collapsible Vertical Sidebar.
- **Tab Groups**: give tabs a shared name and one of 8 colors that fills the whole tab, collapse or expand the group with one click, and drag tabs in and out, and open tabs in it with its own + button. Right-click a tab > Add to new group.
- **Tab Management**: middle-click (scroll click) to close, right-click tab actions (Pin, Mute, Sleep/Hibernate to save RAM, Duplicate, Close Others, Move Workspace), and reopen closed tab (`Ctrl+Shift+T`).
- **Tools & Productivity**: a Tools button that lists every feature with a short explanation, one-click pinning to the toolbar, Command Palette (`Ctrl+K`), Bookmarks Bar (`Ctrl+Shift+B`), Reader Mode, Force Dark Mode, Always-on-Top window pin, Offline QR Code Share, Window Screenshot, Page-to-Markdown Clipper, UUID v4 & NanoID generators.
- **English and Indonesian**: menus, Zivar's own pages, messages and error pages follow the language of your computer, or pick one in Settings > Language. It changes at once, and your tabs stay open.
- **Page translation on your own computer**: click the translate icon in the address bar to read a page in any of 58 languages, and go back to the original at any time. Zivar uses [Firefox's translation engine](https://github.com/mozilla/translations) (MPL 2.0) and asks before it downloads a language from Mozilla, about 14 MB for English to Indonesian. The text of a page is never sent anywhere.

**Downloads**
- **Built-in download manager**: up to 16 connections per file, pause and resume (also after closing Zivar), automatic retries, a queue with its own order, a speed limit, and optional folders by kind. On Windows it takes over the file types you choose from websites, with your sign-ins, and asks first; other files, one-time links and form results download in the usual way.
- **Download button on videos**: appears on a video that plays, on most websites, with a choice of quality or only the sound (M4A, MP3). Streams and websites such as YouTube need optional additional tools, which Zivar only downloads when you agree and which **About Zivar** lists and can remove: [yt-dlp](https://github.com/yt-dlp/yt-dlp), [Deno](https://deno.com) and [FFmpeg](https://ffmpeg.org) from GitHub (about 100 MB); they only run while a video needs them. Subtitles can be put into the video, and for YouTube a whole playlist can be saved at once. On Linux and macOS, install yt-dlp and FFmpeg yourself. Videos with copy protection (DRM) and live broadcasts cannot be downloaded. Only save videos that you may keep: the rules of some websites, YouTube among them, do not allow it without permission.
- **Get files from a website**: reads the pages of a website up to three clicks deep, lists the files they link to, and downloads the ones you pick.
- **Schedule and after downloads**: downloads can wait for certain hours and days. When all of them are over, Zivar can quit, or let the computer sleep or shut down, with a minute to stop it.
- **Downloads without the window** (Windows): close Zivar and it finishes the downloads from an icon beside the clock, without any page in memory, then quits by itself.
- **Copied links and several networks** (Windows, both off at first): offers to download a link to a file that you copy in any program, and can get one file through cable and Wi-Fi at the same time.
- **More than one link**: paste many at once, or a range such as `photo-[001-120].jpg`. Replace a link that stopped working without starting over, and compare a finished file with its MD5, SHA-1 or SHA-256.

**Multimedia & Audio Experience**
- **Built-in Audio FX Studio**: 6 one-click DSP presets (`Flat`, `Bass Boost`, `Cinema`, `Vocal`, `Lo-Fi`, `Night`), **0–300% Volume Booster**, 3-Band live EQ (`Bass`, `Mid`, `High`), and anti-clipping compressor.
- **Live Audio Visualizer**: real-time 16-band Holo Blue frequency spectrum bar (`AnalyserNode`).
- **Video Controls**: playback speed (`0.5x` – `4x`), point-to-point **A-B Loop**, Picture-in-Picture (PiP), and cross-tab Play/Pause/Seek controls.
- **Offline Focus Sound Mixer**: local Web Audio ambient noise generator (`Rain`, `Brown Noise`, `Lo-Fi Hum`) that persists across tab switches.

**Developer & API Studio**
- **API client**: send requests without CORS limits, several tabs at a time. Keep them in **collections** and folders, use **environments** for values such as `{{baseUrl}}`, and find them again in the **history**. Supports params, headers, authorization (`Bearer`, `Basic`, `API key`), JSON, text, form, file and GraphQL bodies, cookies, and code samples (cURL, fetch, axios, Laravel, PHP, Python). Imports cURL commands, and collections and environments from Postman.
- **Inspectors & Design Tools**: DOM Box-Model Inspector (Copy CSS Selector / XPath / Computed CSS), Interactive Crosshair Color Eyedropper, Font Inspector, CSS Layout Outlines, and Responsive Viewport Simulator (`Mobile`, `Tablet`, `Laptop`, `Desktop`).
- **Network & Storage Debugging**: Network Panel beside the page that lists XHR/fetch requests with status, time, response, sent data, and headers (Windows), Live Console & `fetch()` Inspector, Fetch/XHR Header Injector & JSON Response Mock, Network Throttling Simulator (`Fast 3G`, `Slow 3G`, `Offline`), Userscripts/Custom CSS per domain, and Cookie & `localStorage` Editor.
- **Offline Dev Utilities**: JWT Decoder, Base64/URL Codec, Unix Timestamp Converter, Regex Tester, SHA-256/512 Hash Generator, and JSON Diff.
- **AI agents (MCP)**: Claude Code, Claude Desktop, Cursor and other MCP programs can open, read, click and type in Zivar (Windows). Off by default, only for programs on this computer, and each one needs your permission. Agents work in their own container without your sign-ins, unless you share a tab. Set it up under menu > AI agents.

**Privacy & Security**
- **AdShield**: built-in domain & cosmetic adblocker with live blocked counter.
- **Local Password Vault & Passkeys**: AES-256-GCM encrypted credential store (`vault.enc`), with a key that takes 600,000 rounds of PBKDF2 to make from your master password, that offers to save a login after you sign in and fills it in the next time. The list of logins is drawn outside the page, so websites never see it. Plus WebAuthn / FIDO2 Passkey support (Native OS Windows Hello / Touch ID or Zivar Local ES256 Software Authenticator).
- **Form Filling**: Name, address, phone and other details, filled in after you pick them under a field. A website gets only what its form asks for. Indonesian forms work too, with kelurahan, kecamatan and lists of cities that load later. They are kept encrypted for your Windows account, so this works only on Windows for now.
- **Browser Data Import**: Zivar offers to import bookmarks & history from Google Chrome on the first start, with a choice of profile. Edge, Brave and Firefox are in Settings. Passwords come over with a file exported from Chrome (Passwords panel).
- **Default browser** (Windows): choose Zivar under Settings > Default browser, and links and web files (HTML, SVG, WebP, PDF) from other programs open in it, as new tabs if it is already open.
- **Web push and notifications**: receives web push on Windows, also from services such as OneSignal, and asks you before a website may send any. Messages arrive while Zivar is running. The push server is Mozilla's; Settings → Privacy can name another one.
- **Own DNS and proxy**: Zivar can use its own DNS server (Cloudflare, Google, Quad9, AdGuard, or any server with DNS over HTTPS) and its own proxy (HTTP with an optional login, or SOCKS5) instead of those of Windows, also for the API client and updates. Set it under Settings > Network; it counts after a restart of the browser. “Same as system” is the default. Windows only.

## Installation

Download from the [latest release](https://github.com/ravizulfikar/zivar-browser/releases/latest):

- **Windows (x64):** Run **`ZivarBrowserSetup.exe`** and click **Install** (installs per-user to `%LOCALAPPDATA%\Zivar Browser` with Desktop & Start Menu shortcuts and clean Windows Apps uninstaller).
- **macOS (Apple Silicon & Intel):** Open **`ZIVAR-Browser-macos-arm64.dmg`** (or `x64.dmg`) and drag **ZIVAR Browser.app** into **Applications**.
- **Linux (x64):**
  - Debian / Ubuntu: `sudo apt install ./zivar-browser_*_amd64.deb`
  - Portable (Arch / Fedora / others): extract **`ZIVAR-Browser-linux-x64.tar.gz`** and run `./zivar-browser` (requires `webkit2gtk-4.1` and `gtk3`).

To update on Windows later, open the menu > **About Zivar** and click **Check for updates**. Zivar downloads and installs the new version while you keep browsing, then offers a restart.

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+T` | New Tab |
| `Ctrl+Shift+N` | New Incognito Tab |
| `Ctrl+W` / Middle-Click | Close Tab |
| `Ctrl+Shift+T` | Reopen Closed Tab |
| `Ctrl+L` | Focus Address Bar (supports `↑`/`↓`/`Tab`/`Enter` autocomplete) |
| `Ctrl+K` | Open Command Palette |
| `Ctrl+F` | Find in Page |
| `Ctrl+Shift+B` | Toggle Bookmarks Bar |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / Previous Tab |
| `Ctrl+1` – `Ctrl+8` / `Ctrl+9` | Go to Tab 1–8 / Last Tab |
| Middle-Click / `Ctrl+Click` on a link | Open in a Background Tab |
| `Ctrl+D` | Bookmark This Page |
| `Ctrl+H` / `Ctrl+J` | History / Downloads |
| `Ctrl+P` / `Ctrl+S` | Print / Save Page |
| `Ctrl+Shift+R` | Reload Without Cache |
| `F3` / `Shift+F3` | Find Next / Previous |
| `F11` | Full Screen |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom In / Out / Reset |
| `F12` | Toggle Developer Tools |
| `Ctrl + Shift + E` | Toggle Network Panel (Windows) |

## Build from Source

Requires Rust toolchain (`cargo`) on Windows x64:

```powershell
# Build ZIVAR Browser (release)
cargo build --release

# Build the installer (outputs installer/target/release/ZivarBrowserSetup.exe)
Copy-Item target\release\rust-browser.exe target\release\zivar-browser.exe -Force
cd installer
cargo build --release
```
