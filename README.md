<p align="center">
  <img src="assets/logo.png" width="128" alt="ZIVAR Browser logo">
</p>

<h1 align="center">ZIVAR Browser</h1>

<p align="center">
  A lightweight, developer-focused desktop web browser built with Rust &amp; WebView2.<br>
  Multi-session containers, Audio FX studio, Postman-style API client, and local AES-256-GCM vault. For Windows x64.
</p>

<p align="center">
  <a href="https://github.com/ravizulfikar/zivar-browser/releases/latest"><img alt="release" src="https://img.shields.io/github/v/release/ravizulfikar/zivar-browser?label=release"></a>
  <img alt="platform" src="https://img.shields.io/badge/platform-Windows%20x64-33b5e5">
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

---

## What is ZIVAR Browser?

A fast, custom native desktop browser written in Rust (`wry` + `tao` + Microsoft Edge WebView2) designed for daily browsing, multimedia, and web development without Electron overhead.

Everything runs locally with zero telemetry — your bookmarks, containers, encrypted credentials, and API collections stay on your machine.

## Features

**Browsing & Multi-Session**
- **Multi-Session Containers**: Firefox-style isolated cookie & storage sessions per tab (`Personal`, `Work`, `Shopping`, `Banking`, plus custom containers) and Incognito mode.
- **Workspaces & Split View**: group tabs by workspace, view 2 pages side-by-side (50/50 Split View), or switch between minimal Top Bar and collapsible Vertical Sidebar.
- **Tab Management**: middle-click (scroll click) to close, right-click tab actions (Pin, Mute, Sleep/Hibernate to save RAM, Duplicate, Close Others, Move Workspace), and reopen closed tab (`Ctrl+Shift+T`).
- **QuickTools & Productivity**: Command Palette (`Ctrl+K`), Bookmarks Bar (`Ctrl+Shift+B`), Reader Mode, Force Dark Mode, Always-on-Top window pin, Offline QR Code Share, Window Screenshot, Page-to-Markdown Clipper, UUID v4 & NanoID generators.

**Multimedia & Audio Experience**
- **Built-in Audio FX Studio**: 6 one-click DSP presets (`Flat`, `Bass Boost`, `Cinema`, `Vocal`, `Lo-Fi`, `Night`), **0–300% Volume Booster**, 3-Band live EQ (`Bass`, `Mid`, `High`), and anti-clipping compressor.
- **Live Audio Visualizer**: real-time 16-band Holo Blue frequency spectrum bar (`AnalyserNode`).
- **Video Controls**: playback speed (`0.5x` – `4x`), point-to-point **A-B Loop**, Picture-in-Picture (PiP), and cross-tab Play/Pause/Seek controls.
- **Offline Focus Sound Mixer**: local Web Audio ambient noise generator (`Rain`, `Brown Noise`, `Lo-Fi Hum`) that persists across tab switches.

**Developer & API Studio**
- **Postman-Style API Studio**: CORS-free HTTP client with saved **Collections**, auto-syncing **Params**, **Auth** (`Bearer`, `Basic`, `API Key`), **Headers**, **Body** (`JSON` + Beautify, **GraphQL** Query + Variables, `Raw`), **Code Generator** (`cURL`, `fetch()`, `Axios`), and tabbed responses (`Pretty`, `Raw`, `Headers`).
- **Inspectors & Design Tools**: DOM Box-Model Inspector (Copy CSS Selector / XPath / Computed CSS), Interactive Crosshair Color Eyedropper, Font Inspector, CSS Layout Outlines, and Responsive Viewport Simulator (`Mobile`, `Tablet`, `Laptop`, `Desktop`).
- **Network & Storage Debugging**: Live Console & `fetch()` Inspector, Fetch/XHR Header Injector & JSON Response Mock, Network Throttling Simulator (`Fast 3G`, `Slow 3G`, `Offline`), Userscripts/Custom CSS per domain, and Cookie & `localStorage` Editor.
- **Offline Dev Utilities**: JWT Decoder, Base64/URL Codec, Unix Timestamp Converter, Regex Tester, SHA-256/512 Hash Generator, and JSON Diff.

**Privacy & Security**
- **AdShield**: built-in domain & cosmetic adblocker with live blocked counter.
- **Local Password Vault**: AES-256-GCM encrypted credential store (`vault.enc`) with one-click autofill.
- **Web Notifications Bridge**: routes web notifications directly to Windows native toast notifications.

## Installation

1. Download **`ZivarBrowserSetup.exe`** from the [latest release](https://github.com/ravizulfikar/zivar-browser/releases/latest).
2. Run `ZivarBrowserSetup.exe` and click **Install** (no administrator prompt required — installs per-user to `%LOCALAPPDATA%\Zivar Browser`).
3. Desktop and Start Menu shortcuts are created automatically, and ZIVAR Browser can be uninstalled anytime from **Windows Settings → Installed Apps**.

> **Requirement:** Windows 10 / 11 (x64) with Microsoft Edge WebView2 Runtime (pre-installed on Windows 11 and modern Windows 10).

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
| `Ctrl+Tab` | Switch to Next Tab |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom In / Out / Reset |
| `F12` | Toggle Developer Tools |

## Build from Source

Requires Rust toolchain (`cargo`) on Windows x64:

```powershell
# Build ZIVAR Browser (release)
cargo build --release

# Build standalone installer (outputs dist/ZivarBrowserSetup.exe)
Copy-Item target\release\rust-browser.exe target\release\zivar-browser.exe -Force
cd installer
cargo build --release
```
