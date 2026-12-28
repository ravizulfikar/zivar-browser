<p align="center">
  <img src="assets/logo.png" width="128" alt="Logo ZIVAR Browser">
</p>

<h1 align="center">ZIVAR Browser</h1>

<p align="center">
  Web browser desktop yang ringan dan fokus untuk developer, dibangun dengan Rust &amp; WebView native.<br>
  Dilengkapi Multi-Session Container, Audio FX Studio, API Client ala Postman, dan Password Vault AES-256-GCM lokal. Untuk Windows, macOS, dan Linux.
</p>

<p align="center">
  <a href="https://github.com/ravizulfikar/zivar-browser/releases/latest"><img alt="release" src="https://img.shields.io/github/v/release/ravizulfikar/zivar-browser?label=release"></a>
  <img alt="platform" src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-33b5e5">
  <img alt="rust" src="https://img.shields.io/badge/built%20with-Rust-0099cc">
</p>

<p align="center">
  <a href="README.md">English</a> · <b>Bahasa Indonesia</b>
</p>

<p align="center">
  <a href="https://github.com/ravizulfikar/zivar-browser/releases/latest">Download</a> ·
  <a href="#fitur">Fitur</a> ·
  <a href="#instalasi">Instalasi</a> ·
  <a href="#pintasan-keyboard">Pintasan</a> ·
  <a href="#build-dari-source">Pengembangan</a>
</p>

<p align="center">
  <a href="https://youtu.be/gX4gYC4xOIA"><img src="docs/video/cover-id.png" width="640" alt="Tonton video ZIVAR Browser (1 menit)"></a><br>
  <a href="https://youtu.be/gX4gYC4xOIA">Tonton videonya di YouTube (1 menit)</a>
</p>

---

## Apa itu ZIVAR Browser?

Browser desktop native yang cepat dan hemat RAM, dibuat dengan Rust (`wry` + `tao` + Microsoft Edge WebView2) untuk kebutuhan browsing harian, multimedia, dan pengembangan web tanpa beban Electron.

Semua data berjalan lokal tanpa telemetri — bookmark, riwayat, sesi container, password, dan koleksi API tersimpan sepenuhnya di perangkat Anda dan tidak pernah disinkronkan. Di Windows, Zivar mengenkripsi berkasnya sendiri untuk akun Anda; profil mesin browser (cache dan penyimpanan situs) mengandalkan enkripsi disk seperti BitLocker.

## Fitur

**Browsing & Multi-Session**
- **Multi-Session Container**: sesi cookie & storage terisolasi per tab ala Firefox (`Personal`, `Work`, `Shopping`, `Banking`, plus container kustom) serta mode Incognito.
- **Workspace & Split View**: kelompokkan tab per workspace, buka 2 halaman berdampingan (Split View 50/50), atau ganti mode Top Bar minimalis dan Vertical Sidebar.
- **Grup Tab**: beri beberapa tab satu nama dan satu dari 8 warna yang mengisi seluruh tab, ciutkan atau buka grup dengan satu klik, dan seret tab masuk atau keluar grup, dan buka tab di dalamnya lewat tombol + milik grup. Klik kanan tab > Add to new group.
- **Manajemen Tab**: klik tengah (scroll-click) untuk menutup tab, klik kanan tab (Pin, Mute, Sleep/Hibernasi untuk hemat RAM, Duplicate, Close Others, Pindah Workspace), dan buka ulang tab tertutup (`Ctrl+Shift+T`).
- **Tools & Produktivitas**: tombol Tools yang menampilkan semua fitur beserta penjelasan singkat, sematkan fitur ke toolbar dengan 1 klik, Command Palette (`Ctrl+K`), Bookmarks Bar (`Ctrl+Shift+B`), Reader Mode, Force Dark Mode, Always-on-Top, QR Code Share offline, Screenshot Window, Page-to-Markdown Clipper, serta generator UUID v4 & NanoID.
- **Bahasa Indonesia dan Inggris**: menu, halaman Zivar, pesan, dan halaman kesalahan mengikuti bahasa komputermu, atau pilih sendiri di Settings (Pengaturan) > Language. Bahasanya berganti saat itu juga dan tabmu tetap terbuka.
- **Terjemahan halaman di komputermu sendiri**: klik ikon terjemahan di bilah alamat untuk membaca halaman dalam 58 bahasa, lalu kembali ke aslinya kapan saja. Zivar memakai [mesin terjemahan Firefox](https://github.com/mozilla/translations) (MPL 2.0) dan bertanya dulu sebelum mengunduh sebuah bahasa dari Mozilla, sekitar 14 MB untuk Inggris ke Indonesia. Teks halaman tidak pernah dikirim ke mana pun.

**Multimedia & Audio Experience**
- **Audio FX Studio Bawaan**: 6 preset DSP 1-klik (`Flat`, `Bass Boost`, `Cinema`, `Vocal`, `Lo-Fi`, `Night`), **Volume Booster 0–300%**, Live EQ 3-Band (`Bass`, `Mid`, `High`), dan limiter anti-clipping.
- **Live Audio Visualizer**: bar spektrum frekuensi 16-band Holo Blue real-time (`AnalyserNode`).
- **Kontrol Video**: atur kecepatan playback (`0.5x` – `4x`), **A-B Loop**, Picture-in-Picture (PiP), dan kontrol Play/Pause/Seek lintas tab.
- **Offline Focus Sound Mixer**: generator suara ambient offline (`Rain`, `Brown Noise`, `Lo-Fi Hum`) yang tetap menyala meski berpindah tab.

**Developer & API Studio**
- **API client**: kirim permintaan tanpa batasan CORS dari beberapa tab sekaligus. Simpan dalam **koleksi** dan folder, pakai **environment** untuk nilai seperti `{{baseUrl}}`, dan buka lagi lewat **riwayat**. Mendukung params, header, autorisasi (`Bearer`, `Basic`, `API key`), body JSON, teks, form, berkas, dan GraphQL, cookie, serta contoh kode (cURL, fetch, axios, Laravel, PHP, Python). Bisa mengimpor perintah cURL serta koleksi dan environment dari Postman.
- **Inspector & Desain**: DOM Box-Model Inspector (copy CSS Selector / XPath / Computed CSS), Color Eyedropper crosshair interaktif, Font Inspector, CSS Layout Outlines, dan Responsive Viewport Simulator (`Mobile`, `Tablet`, `Laptop`, `Desktop`).
- **Debugging Network & Storage**: Panel Jaringan di samping halaman yang mencatat permintaan XHR/fetch beserta status, waktu, respons, data terkirim, dan header (Windows), Live Console & `fetch()` Inspector, Fetch/XHR Header Injector & JSON Response Mock, Simulator Throttling (`Fast 3G`, `Slow 3G`, `Offline`), Userscript/Custom CSS per domain, serta Cookie & `localStorage` Editor.
- **Offline Dev Utils**: JWT Decoder, Base64/URL Codec, Unix Timestamp Converter, Regex Tester, Hash Generator (`SHA-256` / `SHA-512`), dan JSON Diff.
- **Agent AI (MCP)**: Claude Code, Claude Desktop, Cursor, dan program MCP lain bisa membuka, membaca, mengeklik, dan mengetik di Zivar (Windows). Mati secara bawaan, hanya untuk program di komputer ini, dan setiap program perlu izin Anda. Agent bekerja di container sendiri tanpa login Anda, kecuali Anda membagikan sebuah tab. Atur di menu > AI agents.

**Privasi & Keamanan**
- **AdShield**: pemblokir iklan domain & kosmetik bawaan lengkap dengan penghitung.
- **Password Vault Lokal & Passkey**: penyimpanan kredensial terenkripsi AES-256-GCM (`vault.enc`), dengan kunci yang dibuat dari kata sandi utamamu lewat 600.000 putaran PBKDF2, yang menawarkan menyimpan login setelah kamu masuk dan mengisinya pada kunjungan berikutnya. Daftar login digambar di luar halaman, sehingga situs web tidak pernah melihatnya. Plus dukungan Passkey WebAuthn / FIDO2 (Native OS Windows Hello / Touch ID atau Software Authenticator ES256 lokal).
- **Isi Formulir**: nama, alamat, telepon, dan data lain terisi setelah kamu memilihnya di bawah kolom. Situs web hanya mendapat data yang diminta formulirnya. Formulir Indonesia juga didukung, termasuk kelurahan, kecamatan, dan daftar kota yang baru dimuat belakangan. Datanya disimpan terenkripsi untuk akun Windows-mu, jadi untuk sementara hanya ada di Windows.
- **Import Data Browser**: saat pertama dibuka, Zivar menawarkan impor bookmark & riwayat dari Google Chrome, lengkap dengan pilihan profil. Edge, Brave, dan Firefox ada di Settings. Password dipindahkan lewat file hasil ekspor Chrome (panel Passwords).
- **Browser default** (Windows): pilih Zivar lewat Settings > Default browser, lalu link dan file web (HTML, SVG, WebP, PDF) dari program lain terbuka di Zivar, sebagai tab baru jika Zivar sudah terbuka.
- **Web push dan notifikasi**: menerima web push di Windows, juga dari layanan seperti OneSignal, dan bertanya dulu sebelum sebuah situs boleh mengirim. Pesan masuk selama Zivar berjalan. Server push-nya milik Mozilla; Pengaturan → Privasi bisa menggantinya.
- **DNS dan proxy sendiri**: Zivar bisa memakai server DNS sendiri (Cloudflare, Google, Quad9, AdGuard, atau server mana pun yang mendukung DNS over HTTPS) dan proxy sendiri (HTTP dengan login opsional, atau SOCKS5) tanpa mengikuti Windows, termasuk untuk API client dan pembaruan. Atur di Settings > Network; berlaku setelah browser dibuka ulang. Bawaannya “Same as system”. Hanya di Windows.

## Instalasi

Download dari [halaman release terbaru](https://github.com/ravizulfikar/zivar-browser/releases/latest):

- **Windows (x64):** Jalankan **`ZivarBrowserSetup.exe`** lalu klik **Install** (terpasang per-user di `%LOCALAPPDATA%\Zivar Browser` lengkap dengan shortcut Desktop/Start Menu & uninstaller di Windows Apps).
- **macOS (Apple Silicon & Intel):** Buka **`ZIVAR-Browser-macos-arm64.dmg`** (atau `x64.dmg`) lalu geser **ZIVAR Browser.app** ke folder **Applications**.
- **Linux (x64):**
  - Debian / Ubuntu: `sudo apt install ./zivar-browser_*_amd64.deb`
  - Portable (Arch / Fedora / distro lain): ekstrak **`ZIVAR-Browser-linux-x64.tar.gz`** lalu jalankan `./zivar-browser` (butuh `webkit2gtk-4.1` & `gtk3`).

Untuk memperbarui di Windows, buka menu > **About Zivar** lalu klik **Check for updates**. Zivar mengunduh dan memasang versi baru selagi kamu menjelajah, lalu menawarkan restart.

## Pintasan Keyboard

| Pintasan | Fungsi |
|---|---|
| `Ctrl+T` | Tab Baru |
| `Ctrl+Shift+N` | Tab Incognito Baru |
| `Ctrl+W` / Klik Tengah | Tutup Tab |
| `Ctrl+Shift+T` | Buka Ulang Tab Tertutup |
| `Ctrl+L` | Fokus Address Bar (dukung panah `↑`/`↓`/`Tab`/`Enter`) |
| `Ctrl+K` | Buka Command Palette |
| `Ctrl+F` | Cari di Halaman |
| `Ctrl+Shift+B` | Tampilkan / Sembunyikan Bookmarks Bar |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Tab Berikutnya / Sebelumnya |
| `Ctrl+1` – `Ctrl+8` / `Ctrl+9` | Buka Tab ke-1–8 / Tab Terakhir |
| Klik Tengah / `Ctrl+Klik` pada tautan | Buka di Tab Latar Belakang |
| `Ctrl+D` | Simpan Halaman ke Bookmark |
| `Ctrl+H` / `Ctrl+J` | Riwayat / Unduhan |
| `Ctrl+P` / `Ctrl+S` | Cetak / Simpan Halaman |
| `Ctrl+Shift+R` | Muat Ulang Tanpa Cache |
| `F3` / `Shift+F3` | Cari Berikutnya / Sebelumnya |
| `F11` | Layar Penuh |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom In / Out / Reset |
| `F12` | Buka / Tutup Developer Tools |
| `Ctrl + Shift + E` | Buka / Tutup Panel Jaringan (Windows) |

## Build dari Source

Membutuhkan Rust toolchain (`cargo`) di Windows x64:

```powershell
# Build ZIVAR Browser (release)
cargo build --release

# Build installer (menghasilkan installer/target/release/ZivarBrowserSetup.exe)
Copy-Item target\release\rust-browser.exe target\release\zivar-browser.exe -Force
cd installer
cargo build --release
```
