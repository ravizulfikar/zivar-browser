# Zivar Browser

Modern, customizable multi-webview desktop web browser built with Rust (`wry` + `tao`) and an integrated developer toolkit.

## Key Features
- **Multi-Tab, Pin Tab, Workspaces & Multi-Session Containers** — Frameless native UI, Top Bar or collapsible Vertical Sidebar mode, Split View (50/50), Firefox-style isolated Multi-Session Containers (`Personal`, `Work`, `Shopping`, `Banking`, + custom), Incognito tabs, Session Restore, Reopen Closed Tab (`Ctrl+Shift+T`), Bookmark Bar (`Ctrl+Shift+B`), and Tab Context Actions (`Pin`, `Duplicate`, `Close Others`, `Move to Workspace`).
- **QuickTools Toolbar Strip** — Interactive Crosshair Color Eyedropper (`Click` BG / `Shift+Click` Text), Live Font Inspector (`Click` copies CSS), Reader Mode (`A-/A+`, `Dark/Sepia/Light`), Force Dark Mode, Offline QR Code Share, Window Screenshot, Cryptographic UUID v4 & NanoID Generator, Zoom, and DevTools (`F12`).
- **Developer Suite & Offline Utils** — Responsive Viewport Simulator (`Mobile`, `Tablet`, `Laptop`, `Desktop`), Live Console & `fetch()` Inspector, CORS-free Mini API Client (`GET/POST/PUT/PATCH/DELETE`), Userscripts & Custom CSS per domain, Cookie & `localStorage` Editor, Offline JWT Decoder, Base64/URL Codec, and Unix Timestamp Converter.
- **Privacy & Security** — Domain & cosmetic AdBlocker, AES-256-GCM encrypted local Password Vault with form autofill.

## Build & Run
```powershell
cargo run
```
