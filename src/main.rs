#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adblock;
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
mod agent;
mod api_client;
mod api_connect;
#[cfg(target_os = "windows")]
mod background;
mod connection;
mod crypt;
mod download_engine;
mod download_rules;
mod downloads;
mod error_page;
mod fill;
mod grabber;
mod groups;
mod import;
mod lang;
mod mcp;
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
mod network;
mod networks;
mod pages;
#[cfg(target_os = "windows")]
mod push;
#[cfg(target_os = "windows")]
mod push_service;
mod relay;
mod storage;
mod system;
#[cfg(target_os = "windows")]
mod tab_events;
mod translate;
mod update;
mod vault;
mod video;
mod video_tools;

use agent::{Action, Destination};
use downloads::{DownloadEvent, Wish};
use groups::TabGroup;
use qrcode::render::svg;
use qrcode::QrCode;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
#[cfg(not(target_os = "windows"))]
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Fullscreen, Icon, ResizeDirection, UserAttentionType, Window, WindowBuilder},
};
#[cfg(target_os = "windows")]
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use url::Url;
use wry::{
    dpi::{LogicalPosition, LogicalSize as WryLogicalSize, Position, Size},
    http::{Response, StatusCode},
    PageLoadEvent, PermissionKind, PermissionResponse, Rect, WebContext, WebView, WebViewBuilder,
};
#[cfg(target_os = "windows")]
use wry::{WebViewBuilderExtWindows, WebViewExtWindows};

/// Set while a page or the whole window is in full screen, which hides the toolbar.
static FULLSCREEN: AtomicBool = AtomicBool::new(false);
static NOTIFICATIONS_ENABLED: AtomicBool = AtomicBool::new(true);

fn notifications_enabled() -> bool {
    NOTIFICATIONS_ENABLED.load(Ordering::Relaxed)
}

const TOPBAR_HEIGHT: f64 = 84.0;
const SIDEBAR_WIDTH: f64 = 260.0;
const SIDEBAR_COLLAPSED_WIDTH: f64 = 56.0;
const NEWTAB_URL: &str = "rustbrowser://newtab";
const MAX_LINKS: usize = 1000;
const MAX_DOWNLOADS: usize = 100;
/// How long the person can stop what was chosen for the end of all downloads.
const COUNTDOWN: std::time::Duration = std::time::Duration::from_secs(60);
const DEFAULT_HOME_URL: &str = "https://www.google.com/";
// Low-end mode alone stores textures in 16 bits, which shows flat dark backgrounds as patches of
// two colors. Full color costs about 4 MB of GPU memory with one tab and 10 MB with four.
#[cfg(target_os = "windows")]
const WEBVIEW2_ECO_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --enable-low-end-device-mode --disable-rgba-4444-textures --js-flags=--max-old-space-size=192 --renderer-process-limit=3 --disk-cache-size=20971520 --media-cache-size=20971520 --disable-gpu-shader-disk-cache";
/// The arguments of the engine. They have to be the same for every webview of a data folder.
#[cfg(target_os = "windows")]
fn webview_args() -> String {
    format!("{WEBVIEW2_ECO_ARGS}{}", connection::in_use().browser_args())
}
const NEWTAB_HTML: &str = include_str!("ui/newtab.html");
const NEWTAB_DEFAULT_ATTRS: &str = r#"data-theme="dark" data-search="google""#;
/// `<html>` attributes that give the new tab page the browser's theme and search engine.
static NEWTAB_ATTRS: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());
const CHROME_HTML: &str = include_str!("ui/chrome.html");
/// The parts of chrome.html in files of their own. Opened on its own, the page finds them itself.
const CHROME_STYLES: [(&str, &str); 2] = [
    ("pages.css", include_str!("ui/pages.css")),
    ("api_client.css", include_str!("ui/api_client.css")),
];
const CHROME_SCRIPTS: [(&str, &str); 4] = [
    ("pages.js", include_str!("ui/pages.js")),
    ("api_core.js", include_str!("ui/api_core.js")),
    ("api_client.js", include_str!("ui/api_client.js")),
    ("translate_card.js", include_str!("ui/translate_card.js")),
];
const APP_ICON_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");

/// Shows the download button on videos.
const VIDEO_JS: &str = include_str!("ui/video.js");
const CONTENT_SHORTCUT_JS: &str = r#"
(function() {
  if (window.__rustBrowserShortcuts) return;
  window.__rustBrowserShortcuts = true;
  window.addEventListener('keydown', function(e) {
    const mod = e.ctrlKey || e.metaKey;
    const code = e.code || '';
    const k = (e.key || '').toLowerCase();
    let action = null;
    if (mod && e.shiftKey && (code === 'KeyN' || k === 'n')) action = 'new_incognito';
    else if (mod && e.shiftKey && (code === 'KeyT' || k === 't')) action = 'reopen_closed';
    else if (mod && e.shiftKey && (code === 'KeyB' || k === 'b')) action = 'bookmarks_bar';
    else if (mod && e.shiftKey && !e.altKey && (code === 'KeyE' || k === 'e')) action = 'network_panel';
    else if (mod && !e.altKey && (code === 'KeyK' || k === 'k')) action = 'command_palette';
    else if (mod && !e.shiftKey && !e.altKey && (code === 'KeyT' || k === 't')) action = 'new_tab';
    else if (mod && !e.shiftKey && !e.altKey && (code === 'KeyW' || k === 'w')) action = 'close_tab';
    else if (mod && !e.shiftKey && !e.altKey && (code === 'KeyL' || k === 'l')) action = 'focus_url';
    else if (mod && e.shiftKey && !e.altKey && k === 'r') action = 'hard_reload';
    else if (mod && !e.altKey && (code === 'KeyR' || k === 'r')) action = 'reload';
    else if (mod && !e.shiftKey && !e.altKey && k === 'p') action = 'print';
    else if (mod && !e.shiftKey && !e.altKey && k === 's') action = 'save_page';
    else if (mod && !e.shiftKey && !e.altKey && k === 'd') action = 'bookmark';
    else if (mod && !e.shiftKey && !e.altKey && k === 'h') action = 'history';
    else if (mod && !e.shiftKey && !e.altKey && k === 'j') action = 'downloads';
    else if (mod && !e.shiftKey && !e.altKey && /^[1-9]$/.test(k)) action = 'tab_' + k;
    else if (mod && !e.altKey && (code === 'KeyF' || k === 'f')) action = 'find';
    else if (e.ctrlKey && e.key === 'Tab') action = e.shiftKey ? 'prev_tab' : 'next_tab';
    else if (e.key === 'F11') action = 'fullscreen';
    else if (e.key === 'F6') action = 'focus_url';
    else if (e.key === 'F3') action = e.shiftKey ? 'find_prev' : 'find_next';
    else if (mod && (k === '=' || k === '+' || code === 'Equal' || code === 'NumpadAdd')) action = 'zoom_in';
    else if (mod && (k === '-' || code === 'Minus' || code === 'NumpadSubtract')) action = 'zoom_out';
    else if (mod && (k === '0' || code === 'Digit0' || code === 'Numpad0')) action = 'zoom_reset';
    else if (e.altKey && (e.key === 'ArrowLeft' || code === 'ArrowLeft')) action = 'back';
    else if (e.altKey && (e.key === 'ArrowRight' || code === 'ArrowRight')) action = 'forward';
    else if (e.key === 'F5' || code === 'F5') action = 'reload';
    else if (e.key === 'F12' || code === 'F12') action = 'devtools';
    if (action && window.ipc && typeof window.ipc.postMessage === 'function') {
      e.preventDefault();
      e.stopPropagation();
      window.ipc.postMessage(JSON.stringify({ type: 'shortcut', action: action }));
    }
  }, true);
  // Tells Zivar that a link opened by this click belongs in a background tab.
  window.addEventListener('mousedown', function(e) {
    if (e.button === 1 && window.ipc) {
      window.ipc.postMessage(JSON.stringify({ type: 'shortcut', action: 'middle_down' }));
    }
  }, true);
})();
"#;

const PASSKEY_BRIDGE_JS: &str = r#"
(function() {
  if (window.__zvPasskeyBridge) return;
  window.__zvPasskeyBridge = true;
  window.__zvVirtualPasskey = false;
  window.__zvStoredPasskeys = [];

  if (!navigator.credentials) return;
  const origCreate = navigator.credentials.create ? navigator.credentials.create.bind(navigator.credentials) : null;
  const origGet = navigator.credentials.get ? navigator.credentials.get.bind(navigator.credentials) : null;

  const toB64Url = (buf) => {
    const bytes = new Uint8Array(buf);
    let bin = '';
    for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  };
  const fromB64Url = (str) => {
    const pad = str.replace(/-/g, '+').replace(/_/g, '/') + '==='.slice((str.length + 3) % 4);
    const bin = atob(pad);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  };
  const sha256 = async (data) => new Uint8Array(await crypto.subtle.digest('SHA-256', data));
  const cborBytes = (arr) => {
    const len = arr.length;
    let hdr;
    if (len < 24) hdr = [0x40 | len];
    else if (len < 256) hdr = [0x58, len];
    else hdr = [0x59, (len >> 8) & 0xff, len & 0xff];
    const out = new Uint8Array(hdr.length + len);
    out.set(hdr, 0);
    out.set(arr, hdr.length);
    return out;
  };
  const cborText = (s) => {
    const arr = new TextEncoder().encode(s);
    const len = arr.length;
    const hdr = len < 24 ? [0x60 | len] : [0x78, len];
    const out = new Uint8Array(hdr.length + len);
    out.set(hdr, 0);
    out.set(arr, hdr.length);
    return out;
  };
  const concat = (...arrs) => {
    const total = arrs.reduce((s, a) => s + a.length, 0);
    const out = new Uint8Array(total);
    let off = 0;
    for (const a of arrs) { out.set(a, off); off += a.length; }
    return out;
  };
  const derSig = (rawSig) => {
    const s = new Uint8Array(rawSig);
    const trim = (b) => {
      let i = 0;
      while (i < b.length - 1 && b[i] === 0) i++;
      let out = b.slice(i);
      if (out[0] & 0x80) out = concat(new Uint8Array([0]), out);
      return out;
    };
    const r = trim(s.slice(0, 32));
    const v = trim(s.slice(32, 64));
    const seq = concat(new Uint8Array([0x02, r.length]), r, new Uint8Array([0x02, v.length]), v);
    return concat(new Uint8Array([0x30, seq.length]), seq);
  };

  if (origCreate) {
    navigator.credentials.create = async function(options) {
      if (!window.__zvVirtualPasskey || !options || !options.publicKey) {
        return origCreate(options);
      }
      const pk = options.publicKey;
      const rpId = (pk.rp && pk.rp.id) || location.hostname;
      const rpName = (pk.rp && pk.rp.name) || rpId;
      const userName = (pk.user && (pk.user.name || pk.user.displayName)) || 'user';
      const kp = await crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign', 'verify']);
      const pubJwk = await crypto.subtle.exportKey('jwk', kp.publicKey);
      const privJwk = await crypto.subtle.exportKey('jwk', kp.privateKey);
      const credIdBytes = crypto.getRandomValues(new Uint8Array(32));
      const credIdB64 = toB64Url(credIdBytes);

      const rpHash = await sha256(new TextEncoder().encode(rpId));
      const xBytes = fromB64Url(pubJwk.x);
      const yBytes = fromB64Url(pubJwk.y);
      // COSE EC2 P-256 public key map: {1:2, 3:-7, -1:1, -2:x, -3:y}
      const coseKey = concat(
        new Uint8Array([0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21]),
        cborBytes(xBytes),
        new Uint8Array([0x22]),
        cborBytes(yBytes)
      );
      const flags = new Uint8Array([0x45]); // UP | UV | AT
      const signCount = new Uint8Array([0, 0, 0, 0]);
      const aaguid = new Uint8Array(16);
      const credLen = new Uint8Array([(credIdBytes.length >> 8) & 0xff, credIdBytes.length & 0xff]);
      const authData = concat(rpHash, flags, signCount, aaguid, credLen, credIdBytes, coseKey);
      // CBOR map: {"fmt":"none","attStmt":{},"authData":bstr}
      const attObj = concat(
        new Uint8Array([0xa3]),
        cborText('fmt'), cborText('none'),
        cborText('attStmt'), new Uint8Array([0xa0]),
        cborText('authData'), cborBytes(authData)
      );
      const clientData = new TextEncoder().encode(JSON.stringify({
        type: 'webauthn.create',
        challenge: toB64Url(pk.challenge),
        origin: location.origin,
        crossOrigin: false
      }));

      if (window.ipc && window.ipc.postMessage) {
        window.ipc.postMessage(JSON.stringify({
          type: 'passkey_created',
          rp_id: rpId,
          rp_name: rpName,
          user_name: userName,
          credential_id: credIdB64,
          public_key_jwk: JSON.stringify(pubJwk),
          private_key_jwk: JSON.stringify(privJwk)
        }));
      }

      return {
        id: credIdB64,
        rawId: credIdBytes.buffer,
        type: 'public-key',
        authenticatorAttachment: 'platform',
        getClientExtensionResults: () => ({}),
        response: {
          clientDataJSON: clientData.buffer,
          attestationObject: attObj.buffer,
          getTransports: () => ['internal'],
          getAuthenticatorData: () => authData.buffer,
          getPublicKeyAlgorithm: () => -7
        }
      };
    };
  }

  if (origGet) {
    navigator.credentials.get = async function(options) {
      if (!window.__zvVirtualPasskey || !options || !options.publicKey) {
        return origGet(options);
      }
      const pk = options.publicKey;
      const rpId = pk.rpId || location.hostname;
      const stored = (window.__zvStoredPasskeys || []).filter(p => p.rpId === rpId || location.hostname.endsWith('.' + p.rpId));
      if (!stored.length) return origGet(options);
      const match = stored[0];
      const privKey = await crypto.subtle.importKey('jwk', JSON.parse(match.privateKeyJwk), { name: 'ECDSA', namedCurve: 'P-256' }, false, ['sign']);
      const rpHash = await sha256(new TextEncoder().encode(match.rpId));
      const nextCount = (match.signCount || 0) + 1;
      const sc = new Uint8Array([(nextCount >> 24) & 0xff, (nextCount >> 16) & 0xff, (nextCount >> 8) & 0xff, nextCount & 0xff]);
      const authData = concat(rpHash, new Uint8Array([0x05]), sc);
      const clientData = new TextEncoder().encode(JSON.stringify({
        type: 'webauthn.get',
        challenge: toB64Url(pk.challenge),
        origin: location.origin,
        crossOrigin: false
      }));
      const cdHash = await sha256(clientData);
      const rawSig = await crypto.subtle.sign({ name: 'ECDSA', hash: 'SHA-256' }, privKey, concat(authData, cdHash));
      const sig = derSig(rawSig);
      const credIdBytes = fromB64Url(match.credentialId);

      if (window.ipc && window.ipc.postMessage) {
        window.ipc.postMessage(JSON.stringify({ type: 'passkey_used', credential_id: match.credentialId }));
      }
      return {
        id: match.credentialId,
        rawId: credIdBytes.buffer,
        type: 'public-key',
        authenticatorAttachment: 'platform',
        getClientExtensionResults: () => ({}),
        response: {
          clientDataJSON: clientData.buffer,
          authenticatorData: authData.buffer,
          signature: sig.buffer,
          userHandle: new TextEncoder().encode(match.userName).buffer
        }
      };
    };
  }
})();
"#;

const FORCE_DARK_ON_JS: &str = r#"
(function() {
  if (document.getElementById('__rb_force_dark')) return;
  const s = document.createElement('style');
  s.id = '__rb_force_dark';
  s.textContent = 'html { filter: invert(0.92) hue-rotate(180deg) !important; background: #111 !important; } img, video, picture, canvas, svg { filter: invert(1) hue-rotate(180deg) !important; }';
  (document.head || document.documentElement).appendChild(s);
})();
"#;

const FORCE_DARK_OFF_JS: &str = r#"
(function() {
  const s = document.getElementById('__rb_force_dark');
  if (s) s.remove();
})();
"#;

const READER_MODE_JS: &str = r#"
(function() {
  const existing = document.getElementById('__rb_reader_overlay');
  if (existing) { existing.remove(); return; }
  const article = document.querySelector('article, main, [role="main"]') || document.body;
  const title = document.title || tr("Reader Mode");
  const text = (article ? article.innerText : document.body.innerText) || '';
  const overlay = document.createElement('div');
  overlay.id = '__rb_reader_overlay';
  let fontSize = 18;
  const themes = {
    dark: { bg: '#141416', fg: '#ececf0', bar: '#1f1f22', border: '#2e2e34' },
    sepia: { bg: '#f4ecd8', fg: '#3b2f20', bar: '#eae0c8', border: '#d6c8aa' },
    light: { bg: '#ffffff', fg: '#18181b', bar: '#f4f4f5', border: '#e4e4e7' }
  };
  overlay.style.cssText = 'position:fixed;inset:0;z-index:2147483647;overflow-y:auto;padding:0 20px 64px;font-family:Georgia,"Times New Roman",serif;line-height:1.8;';
  const bar = document.createElement('div');
  bar.style.cssText = 'position:sticky;top:0;display:flex;align-items:center;justify-content:center;gap:8px;padding:10px 14px;margin:0 -20px 32px;font-family:"Segoe UI",sans-serif;font-size:12px;';
  const mkBtn = (txt, fn) => {
    const b = document.createElement('button');
    b.textContent = txt;
    b.style.cssText = 'padding:5px 11px;border-radius:6px;cursor:pointer;font-size:12px;font-weight:500;background:transparent;color:inherit;';
    b.onclick = fn;
    return b;
  };
  const wrap = document.createElement('div');
  wrap.style.cssText = 'max-width:680px;margin:0 auto;';
  const h1 = document.createElement('h1');
  h1.textContent = title;
  h1.style.cssText = 'font-size:30px;margin-bottom:22px;line-height:1.3;';
  const bodyDiv = document.createElement('div');
  bodyDiv.style.cssText = 'white-space:pre-wrap;font-size:18px;';
  bodyDiv.textContent = text;
  const applyTheme = (name) => {
    const t = themes[name];
    overlay.style.background = t.bg;
    overlay.style.color = t.fg;
    bar.style.background = t.bar;
    bar.style.borderBottom = '1px solid ' + t.border;
    bar.querySelectorAll('button').forEach(b => { b.style.border = '1px solid ' + t.border; });
  };
  bar.appendChild(mkBtn('A−', () => { fontSize = Math.max(13, fontSize - 2); bodyDiv.style.fontSize = fontSize + 'px'; }));
  bar.appendChild(mkBtn('A+', () => { fontSize = Math.min(30, fontSize + 2); bodyDiv.style.fontSize = fontSize + 'px'; }));
  bar.appendChild(mkBtn(tr("Dark"), () => applyTheme('dark')));
  bar.appendChild(mkBtn(tr("Sepia"), () => applyTheme('sepia')));
  bar.appendChild(mkBtn(tr("Light"), () => applyTheme('light')));
  const close = () => { document.removeEventListener('keydown', onEsc); overlay.remove(); };
  bar.appendChild(mkBtn(tr("Exit (Esc)"), close));
  const onEsc = (e) => { if (e.key === 'Escape') close(); };
  document.addEventListener('keydown', onEsc);
  applyTheme('dark');
  wrap.appendChild(h1);
  wrap.appendChild(bodyDiv);
  overlay.appendChild(bar);
  overlay.appendChild(wrap);
  document.body.appendChild(overlay);
})();
"#;

const DEV_INSPECTOR_JS: &str = r#"
(function() {
  if (window.__rbDevInspector) return;
  window.__rbDevInspector = true;
  const post = (kind, msg) => {
    try {
      if (window.ipc && typeof window.ipc.postMessage === 'function') {
        window.ipc.postMessage(JSON.stringify({ type: 'dev_log', kind: kind, message: String(msg).slice(0, 500) }));
      }
    } catch (_) {}
  };
  const wrapConsole = (fnName, kind) => {
    const orig = console[fnName];
    console[fnName] = function(...args) {
      post(kind, args.map(a => {
        try { return typeof a === 'object' ? JSON.stringify(a) : String(a); } catch (_) { return String(a); }
      }).join(' '));
      return orig.apply(console, args);
    };
  };
  wrapConsole('log', 'log');
  wrapConsole('warn', 'warn');
  wrapConsole('error', 'error');
  window.addEventListener('error', (e) => post('error', e.message + ' (' + (e.filename || '') + ':' + (e.lineno || 0) + ')'));
  const origFetch = window.fetch;
  window.__zvNetRules = window.__zvNetRules || [];
  window.__zvNetThrottle = window.__zvNetThrottle || 'online';
  const matchRule = (url, pat) => {
    if (!pat) return false;
    return pat === '*' || url.toLowerCase().includes(pat.toLowerCase());
  };
  if (origFetch) {
    window.fetch = async function(input, init) {
      const url = typeof input === 'string' ? input : (input && input.url ? input.url : String(input));
      const method = (init && init.method) ? init.method.toUpperCase() : 'GET';
      const t0 = performance.now();
      const th = window.__zvNetThrottle || 'online';
      if (th === 'offline') {
        post('error', method + ' BLOCKED (Offline Mode) ' + url);
        throw new TypeError('Failed to fetch (Zivar Offline Mode)');
      }
      if (th === 'fast3g') await new Promise(r => setTimeout(r, 450));
      else if (th === 'slow3g') await new Promise(r => setTimeout(r, 1800));

      const rules = (window.__zvNetRules || []).filter(r => r.enabled && matchRule(url, r.urlPattern));
      let nextInit = init ? Object.assign({}, init) : {};
      for (const r of rules) {
        if (r.headerKey) {
          const h = new Headers(nextInit.headers || (input && input.headers) || {});
          h.set(r.headerKey, r.headerVal || '');
          nextInit.headers = h;
        }
        if (r.mockBody && r.mockBody.trim().length > 0) {
          const status = r.mockStatus || 200;
          post('net', '[MOCK ' + status + '] ' + method + ' ' + url);
          return new Response(r.mockBody, {
            status: status,
            headers: { 'Content-Type': 'application/json' }
          });
        }
      }
      return origFetch.call(this, input, nextInit).then((res) => {
        const ms = Math.round(performance.now() - t0);
        post('net', method + ' ' + res.status + ' (' + ms + 'ms) ' + url);
        return res;
      }).catch((err) => {
        post('error', method + ' FAILED ' + url + ' — ' + err);
        throw err;
      });
    };
  }
  const origXhrOpen = XMLHttpRequest.prototype.open;
  const origXhrSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function(method, url) {
    this.__zvMethod = method;
    this.__zvUrl = String(url || '');
    return origXhrOpen.apply(this, arguments);
  };
  XMLHttpRequest.prototype.send = function(body) {
    const url = this.__zvUrl || '';
    const th = window.__zvNetThrottle || 'online';
    if (th === 'offline') {
      post('error', 'XHR BLOCKED (Offline Mode) ' + url);
      this.abort();
      return;
    }
    const rules = (window.__zvNetRules || []).filter(r => r.enabled && matchRule(url, r.urlPattern));
    for (const r of rules) {
      if (r.headerKey) {
        try { this.setRequestHeader(r.headerKey, r.headerVal || ''); } catch (_) {}
      }
    }
    const delay = th === 'slow3g' ? 1800 : (th === 'fast3g' ? 450 : 0);
    if (delay > 0) {
      setTimeout(() => origXhrSend.call(this, body), delay);
    } else {
      origXhrSend.call(this, body);
    }
  };
})();
"#;

/// Stands in for notifications where the web view has none. WebView2 shows them itself.
#[cfg(not(target_os = "windows"))]
const NOTIFICATION_BRIDGE_JS: &str = r#"
(function() {
  if (window.__zivarNotifBridge) return;
  window.__zivarNotifBridge = true;
  window.__zivarNotifEnabled = true;

  class ZivarNotification {
    constructor(title, options) {
      this.title = String(title || 'Zivar Browser');
      this.body = (options && options.body) ? String(options.body) : '';
      this.icon = (options && options.icon) ? String(options.icon) : '';
      this.tag = (options && options.tag) ? String(options.tag) : '';
      this.onclick = null;
      this.onclose = null;
      this.onerror = null;
      this.onshow = null;
      if (window.__zivarNotifEnabled && window.ipc && window.ipc.postMessage) {
        try {
          window.ipc.postMessage(JSON.stringify({
            type: 'web_notification',
            title: this.title,
            body: this.body
          }));
        } catch (_) {}
      }
      setTimeout(() => { if (typeof this.onshow === 'function') this.onshow(new Event('show')); }, 10);
    }
    static get permission() {
      return window.__zivarNotifEnabled ? 'granted' : 'denied';
    }
    static requestPermission(cb) {
      const res = window.__zivarNotifEnabled ? 'granted' : 'denied';
      if (typeof cb === 'function') {
        try { cb(res); } catch (_) {}
      }
      return Promise.resolve(res);
    }
    close() {
      if (typeof this.onclose === 'function') this.onclose(new Event('close'));
    }
    addEventListener() {}
    removeEventListener() {}
  }

  try {
    Object.defineProperty(window, 'Notification', {
      value: ZivarNotification,
      configurable: true,
      writable: true
    });
  } catch (_) {
    window.Notification = ZivarNotification;
  }

  if (navigator.permissions && typeof navigator.permissions.query === 'function') {
    const origQuery = navigator.permissions.query.bind(navigator.permissions);
    navigator.permissions.query = function(desc) {
      if (desc && (desc.name === 'notifications' || desc.name === 'push')) {
        const state = window.__zivarNotifEnabled ? 'granted' : 'denied';
        return Promise.resolve({
          name: desc.name,
          state: state,
          onchange: null,
          addEventListener() {},
          removeEventListener() {},
          dispatchEvent() { return false; }
        });
      }
      return origQuery(desc);
    };
  }
})();
"#;

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum IpcCommand {
    Ready,
    UpdateInstall,
    /// Tells the page about Zivar which additional tools are there, see `video_tools`.
    ListTools,
    /// `download` says that the person agreed to get the language first.
    TranslatePage { id: u32, from: String, to: String, download: bool },
    ShowOriginal { id: u32 },
    /// The translated lines for a page.
    Translated { id: u32, token: u32, batch: u32, lines: Vec<String> },
    /// The downloaded languages, for the page about Zivar.
    ListLanguages,
    RemoveLanguages,
    InstallTools,
    RemoveTools,
    Restart,
    OpenReleases,
    Navigate { url: String },
    /// Opens one of Zivar's own pages, such as the settings.
    OpenPage { page: String },
    /// Picks the website that the developer page works on.
    SetPageTab { id: u32 },
    /// Goes to the website that the page in front works on.
    ShowPageTab,
    NewTab { url: Option<String>, incognito: Option<bool>, group: Option<u32> },
    SwitchTab { id: u32 },
    CloseTab { id: u32 },
    ReopenClosedTab,
    TogglePinTab { id: u32 },
    NextTab,
    PrevTab,
    SelectTab { index: usize },
    Back,
    Forward,
    Reload,
    HardReload,
    Print,
    SavePage,
    ToggleFullscreen,
    OpenDownload { id: u32 },
    ShowDownload { id: u32 },
    CancelDownload { id: u32 },
    KeepDownload { id: u32 },
    RemoveDownload { id: u32 },
    ClearDownloads,
    /// Starts a download that waits for the person, or puts it aside for later.
    AnswerDownload { id: u32, name: String, now: bool },
    /// Links that the person typed or pasted, see `download_engine::read_links`.
    AddDownloads { links: String, now: bool },
    PauseDownload { id: u32 },
    ResumeDownload { id: u32 },
    PauseDownloads,
    ResumeDownloads,
    MoveDownload { id: u32, places: i32 },
    ChangeDownloadLink { id: u32, url: String },
    AwaitDownloadLink { id: u32, awaits: bool },
    /// Works out a checksum, of the same kind as `like`.
    CheckDownload { id: u32, like: String },
    /// Starts a download now that would have to wait for the schedule.
    StartDownload { id: u32 },
    SetAfterDownloads { action: system::AfterAll },
    /// Does what was chosen for the end of all downloads at once, or not at all.
    AnswerAfterDownloads { now: bool },
    ListNetworks,
    GrabSite { order: grabber::Order },
    StopGrab,
    /// The files to download, by their place in the list of what was found.
    AddGrabbed { picked: Vec<usize>, now: bool },
    /// Looks for a video on the page in front.
    DownloadVideo,
    /// What the person does with the question about a video, see `VideoAsk`.
    AnswerVideo { id: u32, answer: VideoAnswer },
    SetDownloadSettings { settings: download_rules::DownloadSettings },
    PickDownloadDir,
    ResetDownloadDir,
    DeleteHistoryEntry { url: String, timestamp: u64 },
    ClearBrowsingData,
    SetHomeUrl { url: String },
    /// Empty for the DNS server of the system.
    SetDns { server: String },
    SetProxyMode { mode: connection::ProxyMode },
    SetProxyServer {
        kind: connection::ProxyKind,
        address: String,
        bypass: String,
        username: String,
        /// Missing when the saved one stays.
        password: Option<String>,
    },
    SetStartup { mode: String },
    TogglePopupBlocker,
    Home,
    Zoom { delta: f64 },
    FindInPage { query: String, backwards: bool },
    ToggleSplit,
    SplitWith { id: u32 },
    ToggleSidebar,
    ToggleSidebarCollapse,
    ToggleBookmark,
    RemoveBookmark { url: String },
    ClearHistory,
    SetLanguage { language: String },
    SetTheme { theme: String },
    SetSearchEngine { engine: String },
    ToggleForceDark,
    ToggleReaderMode,
    ToggleAdblock,
    ToggleNotifications,
    ListNotificationSites,
    SetNotificationSite { origin: String, container: Option<String>, allowed: Option<bool> },
    AnswerNotificationAsk { id: u32, allowed: Option<bool> },
    SetUserAgent {
        #[serde(alias = "userAgent")]
        user_agent: String,
    },
    ToggleDevtools,
    SetViewport { preset: String },
    RunDevJs { code: String },
    InjectDevCss { css: String },
    ToggleCssOutlines,
    ClearSiteData,
    FormatJsonPage,
    ClearDevLogs,
    AddUserscript { domain: String, kind: String, code: String },
    ToggleUserscript { id: u32 },
    DeleteUserscript { id: u32 },
    SwitchWorkspace { name: String },
    AddWorkspace { name: String },
    EditWorkspace { name: String, new_name: String, color: String },
    DeleteWorkspace { name: String },
    Api { command: api_client::Command },
    PickColor,
    ToggleFontInspector,
    GenerateQr,
    HashText { algo: String, text: String },
    CaptureScreenshot,
    InspectSiteStorage,
    SetSiteStorage { kind: String, key: String, value: String },
    DeleteSiteStorage { kind: String, key: String },
    /// `stay` lets the vault open by itself on this computer from now on.
    UnlockVault { master: String, #[serde(default)] stay: bool },
    SetVaultStay { stay: bool },
    LockVault,
    AddVaultEntry { domain: String, username: String, password: String },
    DeleteVaultEntry { id: u32 },
    AutofillVault { id: u32 },
    /// What the person does with the question about a login, see `fill::Ask`.
    AnswerLogin { id: u32, answer: LoginAnswer },
    /// Picks a login or details from the list under a field.
    FillLogin { id: u32 },
    FillProfile { id: u32 },
    /// The person closed that list, so the page gets the focus back.
    CloseFill,
    /// The list went away because the person went somewhere else.
    ForgetFill,
    SaveProfile { profile: fill::Profile },
    /// Asks again about the logins of this site.
    AllowSaving { host: String },
    SetPasswordSettings { offer: bool, fill: bool },
    NewContainerTab { container: String, url: Option<String> },
    AddContainer { name: String, color: String },
    DeleteContainer { name: String },
    ToggleBookmarksBar,
    SetToolbarTools { tools: Vec<String> },
    DuplicateTab { id: u32 },
    CloseOtherTabs { id: u32 },
    MoveTabToWorkspace { id: u32, workspace: String },
    ToggleAlwaysOnTop,
    TogglePip,
    ToggleMuteTab { id: u32 },
    SleepTab { id: u32 },
    SleepInactiveTabs,
    ExportMarkdown,
    ApplyAudioFx {
        volume: f64,
        bass: f64,
        mid: f64,
        treble: f64,
        compressor: bool,
    },
    SetVideoSpeed { rate: f64 },
    SetVideoLoop { action: String },
    ControlMedia { action: String },
    ToggleDomInspector,
    SetNetThrottle { mode: String },
    AddMockRule {
        url_pattern: String,
        header_key: String,
        header_val: String,
        mock_status: u16,
        mock_body: String,
    },
    ToggleMockRule { id: u32 },
    DeleteMockRule { id: u32 },
    OfferImport { browser: String },
    DismissImport,
    ImportBrowserData {
        browser: String,
        #[serde(default)]
        profile: String,
        #[serde(default)]
        bookmarks: bool,
        #[serde(default)]
        history: bool,
    },
    ImportPasswords { csv: String },
    ToggleVirtualPasskey,
    ToggleEcoRamMode,
    DeletePasskey { id: u32 },
    SetChromeLayout {
        height: f64,
        full: bool,
        side: Option<SidePanel>,
        overlays: Vec<[f64; 4]>,
    },
    SetNetworkPanel { open: bool, left: bool, width: f64 },
    GetNetworkBody { tab: u32, session: String, id: String },
    /// `group` is the group in which the tab was dropped.
    MoveTab { id: u32, before: Option<u32>, group: Option<u32> },
    /// Puts a tab in a group, or in a new one.
    GroupTab { id: u32, group: Option<u32> },
    UngroupTab { id: u32 },
    EditTabGroup { id: u32, name: String, color: String },
    ToggleTabGroup { id: u32 },
    MoveTabGroup { id: u32, before: Option<u32> },
    /// Ends the group and keeps its tabs.
    DissolveTabGroup { id: u32 },
    CloseTabGroup { id: u32 },
    ToggleAgentAccess,
    AnswerAgent { session: u32, allow: bool },
    StopAgent { session: u32 },
    ShareTabWithAgent { id: u32, share: bool },
    Stop,
    DragWindow,
    ResizeTop,
    MinimizeWindow,
    ToggleMaximize,
    CloseWindow,
}

impl IpcCommand {
    /// Whether it does something with the website in front, which a page of Zivar is not.
    fn needs_website(&self) -> bool {
        self.shows_on_website()
            || matches!(
                self,
                Self::Print
                    | Self::SavePage
                    | Self::DownloadVideo
                    | Self::ToggleReaderMode
                    | Self::ExportMarkdown
                    | Self::TogglePip
                    | Self::GenerateQr
                    | Self::ToggleSplit
            )
    }

    /// Whether the developer and password pages start it for the website they work on.
    fn shows_on_website(&self) -> bool {
        matches!(
            self,
            Self::ToggleDevtools
                | Self::PickColor
                | Self::ToggleFontInspector
                | Self::ToggleDomInspector
                | Self::ToggleCssOutlines
                | Self::FormatJsonPage
                | Self::AutofillVault { .. }
        )
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
enum LoginAnswer {
    /// `master` opens the vault, or makes it, when it is not open.
    Save { username: String, master: Option<String>, stay: bool },
    Later,
    Never,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
enum VideoAnswer {
    /// Gets the programs that this needs.
    Install,
    Again,
    /// `subtitles` are places in the list of what the video has.
    Download { name: String, choice: usize, subtitles: Vec<usize>, now: bool },
    /// Shows the videos of the playlist that this one is in.
    Playlist,
    /// The videos to download, by their place in the playlist.
    DownloadList { name: String, picked: Vec<usize>, choice: usize, subtitles: bool, now: bool },
    Cancel,
}

/// The video that the person wants to download, until it is in the list of downloads.
struct VideoAsk {
    id: u32,
    asked: video::Asked,
    jar: Option<String>,
    incognito: bool,
    /// For `asked.addresses()`, in the same order.
    logins: Vec<download_engine::Login>,
    found: Option<video::Found>,
    /// Whether the person wants the whole playlist, and its videos once they are known.
    wants_list: bool,
    list: Option<video::Playlist>,
    stopper: video::Stopper,
}

/// A search for files on a website.
struct Grab {
    id: u32,
    jar: Option<String>,
    links: Vec<grabber::Link>,
    stop: api_connect::Stop,
}

/// What the card about a video shows.
#[derive(Serialize)]
#[serde(tag = "step", rename_all = "camelCase")]
enum VideoStep<'a> {
    /// Asks whether Zivar may get the programs.
    Tools { megabytes: u32 },
    Installing { percent: u32 },
    Looking,
    Choose {
        name: &'a str,
        choices: &'a [video::Choice],
        subtitles: &'a [video::Subtitles],
        #[serde(rename = "inPlaylist")]
        in_playlist: bool,
    },
    List { name: &'a str, videos: &'a [video::Listed], choices: &'a [video::Choice] },
    Failed { message: &'a str },
}

impl VideoAsk {
    fn show(&self, chrome_webview: &WebView, step: VideoStep) {
        #[derive(Serialize)]
        struct Card<'a> {
            id: u32,
            title: &'a str,
            page: &'a str,
            #[serde(flatten)]
            step: VideoStep<'a>,
        }
        let title = self.found.as_ref().map_or(self.asked.title.as_str(), |found| found.title.as_str());
        if let Ok(json) = serde_json::to_string(&Card { id: self.id, title, page: &self.asked.page, step }) {
            let _ = chrome_webview.evaluate_script(&format!("window.onVideo({json});"));
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ContentIpc {
    PageLanguage { language: String },
    /// Lines of a page that the person had translated.
    Translate { token: u32, batch: u32, lines: Vec<String> },
    /// The person wants to download a video of this page.
    Video(video::Asked),
    Fill(fill::PageEvent),
    Shortcut { action: String },
    DevLog { kind: String, message: String },
    SiteStorage {
        local_storage: Vec<(String, String)>,
        cookies: Vec<(String, String)>,
    },
    MarkdownExport {
        title: String,
        markdown: String,
    },
    WebNotification {
        title: String,
        body: String,
    },
    AudioSpectrum {
        bins: Vec<u8>,
    },
    PasskeyCreated {
        rp_id: String,
        rp_name: String,
        user_name: String,
        credential_id: String,
        public_key_jwk: String,
        private_key_jwk: String,
    },
    PasskeyUsed {
        credential_id: String,
    },
    #[cfg(target_os = "windows")]
    Push(push::PageRequest),
    /// The person clicked a notification of this page.
    #[cfg(target_os = "windows")]
    FocusTab,
    #[cfg(target_os = "windows")]
    PageFocused,
    #[cfg(target_os = "windows")]
    NotificationShown { stays: bool },
    #[cfg(target_os = "windows")]
    NotificationsClosed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DevLogEntry {
    tab_id: u32,
    kind: String,
    message: String,
}

#[derive(Debug)]
enum UserEvent {
    IpcMessage(IpcCommand),
    ContentShortcut(String),
    DevLog(u32, String, String),
    SiteStorage(Vec<(String, String)>, Vec<(String, String)>),
    MarkdownExport(String, String),
    WebNotification(String, String),
    AudioSpectrum(u32, Vec<u8>),
    PasskeyCreated(storage::PasskeyRecord),
    PasskeyUsed(String),
    ScreenshotDone(String),
    Update(update::State),
    /// The answer to a check of this DNS server.
    DnsChecked(String, Result<(), String>),
    /// A message for the API client panel.
    ApiClient(serde_json::Value),
    TitleChanged(u32, String),
    /// `same_page` is set when the page changed its own address without loading another one.
    UrlChanged { id: u32, url: String, same_page: bool },
    PageLoading(u32, bool),
    /// A page wants a new tab. Used where the page cannot be linked to the tab it opens.
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    OpenNewTab { opener: u32, url: String },
    AdBlocked,
    Download(DownloadEvent),
    Engine(download_engine::Event),
    /// The person clicked the download button on a video of this tab.
    VideoAsked(u32, video::Asked),
    /// Something about logins or forms on the page with this address.
    Fill { tab: u32, address: String, event: fill::PageEvent },
    PageLanguage(u32, String),
    Translate { tab: u32, token: u32, batch: u32, lines: Vec<String> },
    LanguageProgress { tab: u32, from: String, to: String, percent: u32 },
    /// `address` is the page for which the person asked for this language.
    LanguageReady { tab: u32, address: String, from: String, to: String, result: Result<(), String> },
    LanguagesRemoved(Result<(), String>),
    /// Time to see whether the login in this tab worked.
    LoginSettled(u32),
    /// What the server says about a video that is a plain file.
    VideoFile { ask: u32, login: download_engine::Login, found: Result<download_engine::Found, String> },
    VideoFound { ask: u32, found: Result<video::Found, String> },
    PlaylistFound { ask: u32, found: Result<video::Playlist, String> },
    VideoToolsProgress { ask: u32, percent: u32 },
    VideoToolsReady { ask: u32, result: Result<(), String> },
    ToolsRemoved(Result<(), String>),
    GrabStep(u32, grabber::Step),
    GrabDone(u32, Result<(), String>),
    /// Starts the downloads that were running when Zivar closed.
    GoOnWithDownloads,
    /// The countdown with this number is over.
    AfterDownloads(u32),
    #[cfg(target_os = "windows")]
    Background(background::BackgroundEvent),
    ImportRead(Result<import::Imported, String>),
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    Agent(agent::Event),
    #[cfg(target_os = "windows")]
    NewWindow { opener: u32, url: String, background: bool, request: u32 },
    #[cfg(target_os = "windows")]
    PopupBlocked(String),
    #[cfg(target_os = "windows")]
    HistoryChanged { id: u32, can_go_back: bool, can_go_forward: bool },
    /// The page now loading in this tab is an error page.
    #[cfg(target_os = "windows")]
    ErrorPageShown(u32),
    #[cfg(target_os = "windows")]
    PageCrashed(u32),
    #[cfg(target_os = "windows")]
    PageFullscreen(u32, bool),
    #[cfg(target_os = "windows")]
    PageClosedItself(u32),
    #[cfg(target_os = "windows")]
    AudioPlaying(u32, bool),
    #[cfg(target_os = "windows")]
    ZoomChanged(u32, f64),
    /// Requests of the watched tab wait in `network::take_updates`.
    #[cfg(target_os = "windows")]
    NetworkActivity,
    #[cfg(target_os = "windows")]
    NetworkBody { tab: u32, session: String, id: String, body: network::Body },
    #[cfg(target_os = "windows")]
    PushRequest { tab: u32, address: String, request: push::PageRequest },
    #[cfg(target_os = "windows")]
    PushPermission { page: push::Page, scope: String, key: String, allowed: bool },
    #[cfg(target_os = "windows")]
    Push(push_service::Event),
    #[cfg(target_os = "windows")]
    PushDeliver,
    /// Zivar quits as soon as the notifications on the screen are closed.
    #[cfg(target_os = "windows")]
    PushClosing,
    /// The site of this subscription may no longer show notifications.
    #[cfg(target_os = "windows")]
    PushRevoked(String),
    #[cfg(target_os = "windows")]
    NotificationAsk(push::Ask),
    #[cfg(target_os = "windows")]
    NotificationSites(Option<String>, Vec<push::Site>),
    /// A service worker opened this page after a click on its notification.
    #[cfg(target_os = "windows")]
    NotificationPage { url: String, container: Option<String> },
    #[cfg(target_os = "windows")]
    FocusTab(u32),
    #[cfg(target_os = "windows")]
    PageFocused(u32),
    /// The person clicked or tabbed into a page.
    #[cfg(target_os = "windows")]
    PageEntered(u32),
    /// Makes a page's tab the one in use if the page still has the focus.
    #[cfg(target_os = "windows")]
    FollowPage(u32),
    /// The focus went to the toolbar, the tabs or the address bar.
    #[cfg(target_os = "windows")]
    ToolbarEntered,
    #[cfg(target_os = "windows")]
    NotificationShown(u32, bool),
    #[cfg(target_os = "windows")]
    NotificationsClosed(u32),
    MemoryTick,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TabInfo {
    id: u32,
    title: String,
    url: String,
    loading: bool,
    incognito: bool,
    pinned: bool,
    muted: bool,
    sleeping: bool,
    zoom: f64,
    workspace: String,
    container: Option<String>,
    container_color: Option<String>,
    can_go_back: bool,
    can_go_forward: bool,
    audible: bool,
    /// AI agents may use this tab.
    agent: bool,
    group: Option<u32>,
    /// Of the page, or empty when it is not clear.
    language: String,
    translated_from: Option<String>,
    translated_to: Option<String>,
}

#[derive(Default)]
struct ExtraUiState {
    /// The downloads that wait for their turn, starting with the next one.
    download_queue: Vec<u32>,
    /// It is not the time of the schedule, so downloads wait.
    downloads_wait: bool,
    after_downloads: system::AfterAll,
    always_on_top: bool,
    vault_unlocked: bool,
    vault_master: Option<String>,
    vault_entries: Vec<vault::VaultEntry>,
    vault_stays_open: bool,
    site_local_storage: Vec<(String, String)>,
    site_cookies: Vec<(String, String)>,
    net_throttle: String,
    last_media_tab_id: Option<u32>,
    /// The two tabs of split view. They stay a pair while another tab is in front.
    split_pair: Option<(u32, u32)>,
    /// Also holds groups whose tabs are all closed, so a reopened tab finds its group.
    tab_groups: Vec<TabGroup>,
    agents: agent::Agents,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PasskeySummary {
    id: u32,
    rp_id: String,
    rp_name: String,
    user_name: String,
    credential_id: String,
    sign_count: u32,
    created_at: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceSummary<'a> {
    name: &'a str,
    color: &'a str,
    /// Null for the first workspace, which cannot be deleted.
    jar: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BrowserState<'a> {
    version: &'a str,
    active_tab_id: u32,
    /// The website that tools work on: the tab in front, or the one before a page of Zivar.
    page_tab_id: Option<u32>,
    split_tab_id: Option<u32>,
    split_pair: Option<(u32, u32)>,
    always_on_top: bool,
    tabs: Vec<TabInfo>,
    tab_groups: &'a [TabGroup],
    bookmarks: &'a [storage::Bookmark],
    history: &'a [storage::HistoryEntry],
    downloads: &'a [storage::DownloadItem],
    download_queue: &'a [u32],
    downloads_wait: bool,
    after_downloads: system::AfterAll,
    networks_supported: bool,
    /// Whether the engine can take over downloads that websites start.
    download_capture: bool,
    settings: &'a storage::AppSettings,
    userscripts: &'a [storage::Userscript],
    mock_rules: &'a [storage::MockRule],
    passkeys: Vec<PasskeySummary>,
    net_throttle: &'a str,
    workspaces: Vec<WorkspaceSummary<'a>>,
    active_workspace: &'a str,
    containers: &'a [storage::Container],
    dev_logs: &'a [DevLogEntry],
    vault_exists: bool,
    vault_unlocked: bool,
    vault_entries: &'a [vault::VaultEntry],
    vault_stays_open: bool,
    vault_can_stay_open: bool,
    profiles: &'a [fill::Profile],
    never_save: &'a [String],
    site_local_storage: &'a [(String, String)],
    site_cookies: &'a [(String, String)],
    viewport_preset: &'a str,
    blocked_count: u64,
    agents: &'a agent::Agents,
    /// The language into which the person most likely wants to translate.
    translate_to: &'a str,
    connection_supported: bool,
    /// Another connection was chosen than the one that Zivar started with.
    connection_waits: bool,
}

struct Tab {
    id: u32,
    title: String,
    url: String,
    loading: bool,
    incognito: bool,
    pinned: bool,
    muted: bool,
    sleeping: bool,
    zoom: f64,
    workspace: String,
    container: Option<String>,
    container_color: Option<String>,
    /// Where its cookies and sign-ins are kept, see `PersistedData::jar`.
    jar: Option<String>,
    devtools_open: bool,
    last_active_at: u64,
    can_go_back: bool,
    can_go_forward: bool,
    audible: bool,
    group: Option<u32>,
    /// Of the page, or empty when it is not clear.
    language: String,
    translation: Option<translate::Translation>,
    /// The tab whose page opened this one.
    opener: Option<u32>,
    /// Whether a page ever loaded here. A tab made only to start a download never gets one.
    has_page: bool,
    /// Shows an error page of Zivar instead of a website.
    error_page: bool,
    /// The page crashed, and the crash page took its place. `url` is still the page's own.
    crashed: bool,
    /// The website on which the person lets AI agents use this tab.
    agent_site: Option<String>,
    /// Until when the tab stays awake for an AI agent that uses it.
    agent_until: Option<Instant>,
    /// Until when the page must be able to notice a click on its notification.
    notifying_until: Option<Instant>,
    webview: WebView,
}

impl ExtraUiState {
    /// The saved logins, or `None` while the vault is locked.
    fn logins(&self) -> Option<&[vault::VaultEntry]> {
        self.vault_unlocked.then_some(self.vault_entries.as_slice())
    }

    fn open_vault(&mut self, master: String, stay: bool) -> Result<(), String> {
        self.vault_entries = vault::unlock_or_create(&master)?;
        self.vault_unlocked = true;
        if stay && !self.vault_stays_open {
            self.vault_stays_open = vault::stay_open(&master).is_ok();
        }
        self.vault_master = Some(master);
        Ok(())
    }
}

impl Tab {
    /// Whether it shows one of Zivar's own pages, such as the settings.
    fn is_own_page(&self) -> bool {
        pages::is_own(&self.url)
    }

    /// Whether AI agents may use the tab: their own ones, and shared ones on the shared site.
    fn is_open_to_agents(&self) -> bool {
        if self.container.as_deref() == Some(agent::CONTAINER) {
            return true;
        }
        let Some(shared) = &self.agent_site else { return false };
        // A sleeping tab shows about:blank but keeps its own address.
        let url = if self.sleeping { Ok(self.url.clone()) } else { self.webview.url() };
        url.is_ok_and(|url| agent::site_of(&url).as_ref() == Some(shared))
    }

    fn is_notifying(&self) -> bool {
        self.notifying_until.is_some_and(|until| Instant::now() < until)
    }

    /// Ends the time that the tab stays awake for an AI agent.
    fn rest_from_agent(&mut self) {
        if self.agent_until.take().is_some() {
            #[cfg(target_os = "windows")]
            agent::stay_awake(&self.webview, false);
        }
    }

    /// Whether the tab is in a group that is folded away.
    fn is_folded(&self, groups: &[TabGroup]) -> bool {
        groups.iter().any(|g| Some(g.id) == self.group && g.collapsed)
    }

    fn session(&self, groups: &[TabGroup]) -> storage::SessionTab {
        storage::SessionTab {
            url: self.url.clone(),
            title: self.title.clone(),
            pinned: self.pinned,
            workspace: self.workspace.clone(),
            container: self.container.clone(),
            group: groups.iter().find(|g| Some(g.id) == self.group).cloned(),
            active: false,
        }
    }
}

/// The tabs to bring back after a restart. Incognito tabs leave no trace.
fn session_tabs(
    tabs: &HashMap<u32, Tab>,
    order: &[u32],
    active_tab: u32,
    groups: &[TabGroup],
) -> Vec<storage::SessionTab> {
    order
        .iter()
        .filter_map(|id| tabs.get(id))
        .filter(|t| !t.incognito && t.url != NEWTAB_URL)
        .map(|t| storage::SessionTab { active: t.id == active_tab, ..t.session(groups) })
        .collect()
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        position: Position::Logical(LogicalPosition::new(x, y)),
        size: Size::Logical(WryLogicalSize::new(w.max(1.0), h.max(1.0))),
    }
}

/// WebView2 loads custom schemes through a stand-in http address. This gives the real one back.
fn public_url(url: String) -> String {
    if let Some(page) = pages::from_empty_page(&url) {
        return page;
    }
    if url.starts_with("http://rustbrowser.") { NEWTAB_URL.to_string() } else { url }
}

/// The page of the toolbar with all of its parts in it.
fn chrome_html() -> String {
    let mut html = CHROME_HTML.to_string();
    for (name, css) in CHROME_STYLES {
        let link = format!("<link rel=\"stylesheet\" href=\"{name}\" />");
        html = html.replacen(&link, &format!("<style>\n{css}</style>"), 1);
    }
    for (name, js) in CHROME_SCRIPTS {
        let link = format!("<script src=\"{name}\"></script>");
        html = html.replacen(&link, &format!("<script>\n{js}</script>"), 1);
    }
    lang::page(&html)
        .replacen("const MESSAGES = {};", &format!("const MESSAGES = {};", lang::messages()), 1)
        .replacen("const LANGUAGE_SIZES = {};", &format!("const LANGUAGE_SIZES = {};", translate::languages()), 1)
}

/// Whether a page is there at once, so that nothing has to show that it loads.
fn is_instant(url: &str) -> bool {
    url == NEWTAB_URL || pages::is_own(url)
}

/// The website that tools work on. A page of Zivar works on the tab that was in front before it.
fn page_tab(tabs: &HashMap<u32, Tab>, active_tab: u32) -> Option<u32> {
    let active = tabs.get(&active_tab)?;
    if !active.is_own_page() {
        return Some(active_tab);
    }
    let before = tabs.get(&active.opener?)?;
    (before.workspace == active.workspace && !before.is_own_page()).then_some(before.id)
}

/// The opposite of `public_url`. wry translates only the first address of a tab, and WebView2
/// ignores custom schemes that it is asked to open later.
fn loadable_url(url: &str) -> String {
    let own_page = pages::empty_page(url);
    let url = own_page.as_deref().unwrap_or(url);
    match url.strip_prefix("rustbrowser://") {
        Some(rest) if cfg!(target_os = "windows") => format!("http://rustbrowser.{rest}"),
        _ => url.to_string(),
    }
}

/// Whether an address without a scheme points to this computer or the local network, where
/// servers rarely have https.
fn is_local_address(address: &str) -> bool {
    let Ok(url) = Url::parse(&format!("http://{address}")) else { return false };
    match url.host() {
        Some(url::Host::Domain(host)) => {
            host == "localhost"
                || [".localhost", ".local", ".test"].iter().any(|end| host.ends_with(end))
                // "laptop:8080" is a server, "todo:beli susu" is a search.
                || (!host.contains('.') && url.port().is_some())
        }
        // Url also reads plain numbers such as "2026" as an address, so ask for all four parts.
        Some(url::Host::Ipv4(ip)) => {
            address.split(['/', ':', '?', '#']).next().is_some_and(|h| h.split('.').count() == 4)
                && (ip.is_loopback() || ip.is_private() || ip.is_link_local())
        }
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn normalize_url(input: &str, search_engine: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("newtab") {
        return NEWTAB_URL.to_string();
    }
    if trimmed.starts_with("rustbrowser://") {
        return trimmed.to_string();
    }
    if let Some(page) = pages::typed(trimmed) {
        return page;
    }
    if let Ok(parsed) = Url::parse(trimmed) {
        if matches!(parsed.scheme(), "http" | "https" | "about" | "data" | "file" | "blob") {
            return parsed.to_string();
        }
    }
    let is_windows_path = trimmed.as_bytes().get(1..3) == Some(br":\");
    if (is_windows_path || trimmed.starts_with('/')) && std::path::Path::new(trimmed).exists() {
        if let Ok(file) = Url::from_file_path(trimmed) {
            return file.to_string();
        }
    }
    if !trimmed.contains(' ') && is_local_address(trimmed) {
        return format!("http://{trimmed}");
    }
    // Search bangs: !yt, !gh, !w, !g, !ddg
    let bangs = [
        ("!yt ", "https://www.youtube.com/results", "search_query"),
        ("!gh ", "https://github.com/search", "q"),
        ("!w ", "https://en.wikipedia.org/w/index.php", "search"),
        ("!g ", "https://www.google.com/search", "q"),
        ("!ddg ", "https://duckduckgo.com", "q"),
    ];
    for (prefix, base, param) in bangs {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let mut u = Url::parse(base).expect("valid bang URL");
            u.query_pairs_mut().append_pair(param, rest.trim());
            return u.to_string();
        }
    }
    if trimmed.contains('.') && !trimmed.contains(' ') {
        let candidate = format!("https://{trimmed}");
        if let Ok(parsed) = Url::parse(&candidate) {
            return parsed.to_string();
        }
    }
    let (base, param) = match search_engine {
        "google" => ("https://www.google.com/search", "q"),
        "brave" => ("https://search.brave.com/search", "q"),
        "bing" => ("https://www.bing.com/search", "q"),
        _ => ("https://duckduckgo.com", "q"),
    };
    let mut search = Url::parse(base).expect("valid search URL");
    search.query_pairs_mut().append_pair(param, trimmed);
    search.to_string()
}

const MAX_OVERLAYS: usize = 6;
const OVERLAY_RADIUS: f64 = 10.0;

/// A panel of the browser UI beside the page. It takes room from the page.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
struct SidePanel {
    left: bool,
    width: f64,
}

/// How much of the window the browser UI covers, as reported by chrome.html (logical pixels).
#[derive(Debug, Clone, Copy, PartialEq)]
struct ChromeLayout {
    /// Height of the docked toolbar. The page starts below it.
    height: f64,
    /// A full-page panel (settings, history, ...) covers the page.
    full: bool,
    side: Option<SidePanel>,
    /// Open popups as `[x, y, width, height]`, drawn over the page without moving it.
    overlays: [Option<[f64; 4]>; MAX_OVERLAYS],
}

impl ChromeLayout {
    fn docked(height: f64) -> Self {
        Self {
            height,
            full: false,
            side: None,
            overlays: [None; MAX_OVERLAYS],
        }
    }

    fn with_overlays(mut self, boxes: &[[f64; 4]]) -> Self {
        for (slot, b) in self.overlays.iter_mut().zip(boxes) {
            *slot = Some(*b);
        }
        self
    }

    /// Space the page gives up at the top. Only Windows can clip the UI webview to its popups,
    /// so on other systems an open popup or panel still pushes the page down.
    fn docked_height(&self, win_h: f64) -> f64 {
        let mut height = self.height;
        if !cfg!(target_os = "windows") {
            if self.full {
                return win_h.max(TOPBAR_HEIGHT);
            }
            for [_, y, _, h] in self.overlays.iter().flatten() {
                height = height.max(y + h);
            }
        }
        height.clamp(TOPBAR_HEIGHT, (win_h * 0.72).max(TOPBAR_HEIGHT))
    }

    /// Size the UI webview needs so that it holds the docked part and every popup.
    fn chrome_size(&self, docked: (f64, f64), win: (f64, f64)) -> (f64, f64) {
        if self.full || self.side.is_some() {
            return win;
        }
        self.overlays
            .iter()
            .flatten()
            .fold(docked, |(w, h), [x, y, bw, bh]| {
                (w.max(x + bw).min(win.0), h.max(y + bh).min(win.1))
            })
    }

    /// Where the side panel is, as `[x, y, width, height]`: under the toolbar, or beside it when
    /// the toolbar is a column at the left.
    fn side_box(&self, docked: (f64, f64), win: (f64, f64)) -> Option<[f64; 4]> {
        let side = self.side?;
        let (x, y) = if docked.1 < win.1 { (0.0, docked.1) } else { (docked.0, 0.0) };
        let width = side.width.min(win.0 - x);
        Some([if side.left { x } else { win.0 - width }, y, width, win.1 - y])
    }

    /// Takes the side panel off the space for pages, given as its left edge and width.
    fn beside_panel(&self, x: f64, width: f64) -> (f64, f64) {
        let Some(side) = self.side else { return (x, width) };
        let taken = side.width.min(width - 1.0).max(0.0);
        (if side.left { x + taken } else { x }, width - taken)
    }
}

/// Moves a tab in front of `before`, or to the end when there is none.
fn move_tab(order: &mut Vec<u32>, id: u32, before: Option<u32>) {
    if before == Some(id) || !order.contains(&id) {
        return;
    }
    order.retain(|t| *t != id);
    let at = before
        .and_then(|b| order.iter().position(|t| *t == b))
        .unwrap_or(order.len());
    order.insert(at, id);
}

/// Whether one tab stands before another. Split view shows its two pages in this order.
fn comes_before(order: &[u32], first: u32, second: u32) -> bool {
    let at = |id| order.iter().position(|t| *t == id);
    at(first) < at(second)
}

/// The tab next to `active` in the same workspace, for split view: the one after it, or else the
/// one before.
fn split_partner(shown: &[u32], active: u32) -> Option<u32> {
    let at = shown.iter().position(|t| *t == active)?;
    shown.get(at + 1).or_else(|| shown[..at].last()).copied()
}

/// The tab that shares split view with `tab`, if it is one of the pair.
fn other_side(pair: Option<(u32, u32)>, tab: u32) -> Option<u32> {
    match pair? {
        (a, b) if a == tab => Some(b),
        (a, b) if b == tab => Some(a),
        _ => None,
    }
}

fn viewport_dimensions(preset: &str) -> Option<(f64, f64)> {
    match preset {
        "mobile" => Some((390.0, 844.0)),
        "tablet" => Some((768.0, 1024.0)),
        "laptop" => Some((1280.0, 800.0)),
        _ => None,
    }
}

fn clamp_viewport(x: f64, y: f64, avail_w: f64, avail_h: f64, preset: &str) -> Rect {
    if let Some((pw, ph)) = viewport_dimensions(preset) {
        let w = pw.min(avail_w).max(1.0);
        let h = ph.min(avail_h).max(1.0);
        let cx = x + ((avail_w - w) / 2.0).max(0.0);
        rect(cx, y, w, h)
    } else {
        rect(x, y, avail_w, avail_h)
    }
}

fn compute_rects(
    win_w: f64,
    win_h: f64,
    settings: &storage::AppSettings,
    chrome: ChromeLayout,
    has_split: bool,
    viewport_preset: &str,
) -> (Rect, Rect, Option<Rect>) {
    if settings.sidebar_mode {
        let sb_w = if settings.sidebar_collapsed {
            SIDEBAR_COLLAPSED_WIDTH
        } else {
            SIDEBAR_WIDTH
        };
        let chrome_r = rect(0.0, 0.0, sb_w, win_h);
        let (content_x, content_w) = chrome.beside_panel(sb_w, (win_w - sb_w).max(1.0));
        if has_split {
            let half = (content_w / 2.0).max(1.0);
            (
                chrome_r,
                rect(content_x, 0.0, half, win_h),
                Some(rect(content_x + half, 0.0, content_w - half, win_h)),
            )
        } else {
            (chrome_r, clamp_viewport(content_x, 0.0, content_w, win_h, viewport_preset), None)
        }
    } else {
        let chrome_h = chrome.docked_height(win_h);
        let chrome_r = rect(0.0, 0.0, win_w, chrome_h);
        let content_h = (win_h - chrome_h).max(1.0);
        let (content_x, content_w) = chrome.beside_panel(0.0, win_w);
        if has_split {
            let half = (content_w / 2.0).max(1.0);
            (
                chrome_r,
                rect(content_x, chrome_h, half, content_h),
                Some(rect(content_x + half, chrome_h, content_w - half, content_h)),
            )
        } else {
            (chrome_r, clamp_viewport(content_x, chrome_h, content_w, content_h, viewport_preset), None)
        }
    }
}

/// The size to lay out for. A minimized window has almost none, and an AI agent may still use a
/// page in it, so the last real size counts then.
fn layout_size(window: &Window) -> LogicalSize<f64> {
    thread_local!(static LAST: std::cell::Cell<Option<LogicalSize<f64>>> = const { std::cell::Cell::new(None) });
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    if window.is_minimized() {
        return LAST.get().unwrap_or(size);
    }
    LAST.set(Some(size));
    size
}

fn hash_hex(algo: &str, text: &str) -> String {
    use sha2::{Digest, Sha256, Sha512};
    let bytes = match algo {
        "SHA-512" => Sha512::digest(text).to_vec(),
        _ => Sha256::digest(text).to_vec(),
    };
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Sizes the UI webview, keeps it above the page and shows only its docked part and popups.
fn place_chrome(window: &Window, webview: &WebView, docked: Rect, chrome: ChromeLayout) {
    let scale = window.scale_factor();
    let win = layout_size(window);
    let docked = docked.size.to_logical::<f64>(scale);
    let docked = (docked.width, docked.height);
    let win = (win.width, win.height);
    let (w, h) = chrome.chrome_size(docked, win);
    let clip = !chrome.full && (w, h) != docked;
    // Clip before growing and unclip after shrinking, so the page is never covered for a frame.
    if clip {
        clip_chrome(webview, scale, Some((docked, chrome.side_box(docked, win), &chrome.overlays)));
    }
    let _ = webview.set_bounds(rect(0.0, 0.0, w, h));
    if !clip {
        clip_chrome(webview, scale, None);
    }
}

/// The docked part, the side panel and the popups.
type ChromeClip<'a> = ((f64, f64), Option<[f64; 4]>, &'a [Option<[f64; 4]>]);

#[cfg(target_os = "windows")]
fn clip_chrome(webview: &WebView, scale: f64, clip: Option<ChromeClip>) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, RGN_OR, SetWindowRgn,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };

    let px = |v: f64| (v * scale).round() as i32;
    let mut hwnd = HWND::default();
    unsafe {
        if webview.controller().ParentWindow(&mut hwnd).is_err() {
            return;
        }
        let region = clip.map(|((w, h), side, overlays)| {
            let region = CreateRectRgn(0, 0, px(w), px(h));
            if let Some([x, y, sw, sh]) = side {
                let panel = CreateRectRgn(px(x), px(y), px(x + sw), px(y + sh));
                CombineRgn(Some(region), Some(region), Some(panel), RGN_OR);
                let _ = DeleteObject(panel.into());
            }
            for [x, y, bw, bh] in overlays.iter().flatten() {
                let d = px(OVERLAY_RADIUS * 2.0);
                // The right and bottom edges of a region are exclusive.
                let popup =
                    CreateRoundRectRgn(px(*x), px(*y), px(x + bw) + 1, px(y + bh) + 1, d, d);
                CombineRgn(Some(region), Some(region), Some(popup), RGN_OR);
                let _ = DeleteObject(popup.into());
            }
            region
        });
        // The window owns the region from here on.
        SetWindowRgn(hwnd, region, true);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOP),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn clip_chrome(_webview: &WebView, _scale: f64, _clip: Option<ChromeClip>) {}

/// Tells the UI the window size, which it cannot see from its own smaller webview.
fn sync_window_state(window: &Window, chrome_webview: &WebView) {
    let size = layout_size(window);
    let _ = chrome_webview.evaluate_script(&format!(
        "if(window.onWindowState) window.onWindowState({{width:{},height:{},maximized:{}}});",
        size.width,
        size.height,
        window.is_maximized()
    ));
}

/// Asks whether to import from another browser. Nothing is copied before the answer.
/// Tells the settings page whether a DNS server or proxy was saved.
fn report_connection(chrome_webview: &WebView, part: &str, answer: Result<(), String>) {
    let error = serde_json::json!(answer.err());
    let _ = chrome_webview
        .evaluate_script(&format!("if(window.onConnectionSaved) window.onConnectionSaved(\"{part}\", {error});"));
}

fn show_import_offer(chrome_webview: &WebView, offer: &import::ImportOffer) {
    if let Ok(json) = serde_json::to_string(offer) {
        let _ = chrome_webview.evaluate_script(&format!("window.onImportOffer({json});"));
    }
}

/// Shows the questions of sites that want to send notifications, each with its own tab.
#[cfg(target_os = "windows")]
fn show_notification_asks(chrome_webview: &WebView, asks: &[push::Ask]) {
    if let Ok(json) = serde_json::to_string(asks) {
        let _ = chrome_webview.evaluate_script(&format!("window.onNotificationAsks({json});"));
    }
}

/// A webview that reaches the service workers of a jar. The toolbar shares its profile with the
/// first workspace, but other workspaces and containers need one of their own tabs.
#[cfg(target_os = "windows")]
fn push_webview<'a>(
    jar: Option<&str>,
    toolbar: &'a WebView,
    tabs: &'a HashMap<u32, Tab>,
    active_tab: u32,
) -> Option<&'a WebView> {
    let Some(jar) = jar else { return Some(toolbar) };
    tabs.values()
        .filter(|t| t.jar.as_deref() == Some(jar))
        .min_by_key(|t| (t.sleeping, t.id != active_tab))
        .map(|t| &t.webview)
}

#[cfg(target_os = "windows")]
fn is_window_in_front(window: &Window) -> bool {
    use tao::platform::windows::WindowExtWindows;
    let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    front.0 as isize == window.hwnd()
}

#[cfg(target_os = "windows")]
fn show_window(window: &Window) {
    if window.is_minimized() {
        window.set_minimized(false);
    }
    window.set_focus();
}

/// The theme and search engine as Zivar's own pages use them, safe to put into their markup.
fn own_page_settings(settings: &storage::AppSettings) -> (String, String) {
    let clean = |s: &str| -> String { s.chars().filter(char::is_ascii_alphanumeric).collect() };
    (clean(&settings.theme), clean(&settings.search_engine))
}

fn own_page_settings_script(settings: &storage::AppSettings) -> String {
    let (theme, search) = own_page_settings(settings);
    format!(
        "Object.assign(document.documentElement.dataset, {{theme:'{theme}',search:'{search}'}});"
    )
}

/// Applies theme and search engine to the new tab and error pages, including those already open.
fn sync_newtab_settings(settings: &storage::AppSettings, tabs: &HashMap<u32, Tab>) {
    let (theme, search) = own_page_settings(settings);
    if let Ok(mut attrs) = NEWTAB_ATTRS.write() {
        *attrs = format!("data-theme=\"{theme}\" data-search=\"{search}\"");
    }
    let script = own_page_settings_script(settings);
    for tab in tabs.values().filter(|t| is_instant(&t.url) || t.error_page || t.crashed) {
        let _ = tab.webview.evaluate_script(&script);
    }
}

#[cfg(target_os = "windows")]
fn stop_loading(webview: &WebView) {
    unsafe {
        let _ = webview.webview().Stop();
    }
}

#[cfg(not(target_os = "windows"))]
fn stop_loading(webview: &WebView) {
    let _ = webview.evaluate_script("window.stop()");
}

fn apply_layout(
    window: &Window,
    chrome_webview: &WebView,
    tabs: &HashMap<u32, Tab>,
    tab_order: &[u32],
    active_tab: u32,
    split_tab: Option<u32>,
    settings: &storage::AppSettings,
    chrome: ChromeLayout,
    viewport_preset: &str,
) {
    let size = layout_size(window);
    let (chrome_r, left_r, right_r) = compute_rects(
        size.width,
        size.height,
        settings,
        chrome,
        split_tab.is_some(),
        viewport_preset,
    );
    let fullscreen = FULLSCREEN.load(Ordering::Relaxed);
    let split_tab = split_tab.filter(|_| !fullscreen);
    let (active_r, split_r) = match right_r.zip(split_tab) {
        _ if fullscreen => (rect(0.0, 0.0, size.width, size.height), None),
        Some((right_r, split)) if comes_before(tab_order, split, active_tab) => (right_r, Some(left_r)),
        _ => (left_r, right_r),
    };
    let _ = chrome_webview.set_visible(!fullscreen);
    place_chrome(window, chrome_webview, chrome_r, chrome);

    let opener = tabs.get(&active_tab).and_then(|t| t.opener);
    for (&id, tab) in tabs {
        if id == active_tab {
            resume_webview(&tab.webview, settings.eco_ram_mode);
            let _ = tab.webview.set_bounds(active_r);
            let _ = tab.webview.set_visible(true);
        } else if Some(id) == split_tab {
            if let Some(split_r) = split_r {
                resume_webview(&tab.webview, settings.eco_ram_mode);
                let _ = tab.webview.set_bounds(split_r);
                let _ = tab.webview.set_visible(true);
            }
        } else if tab.agent_until.is_some() {
            // Behind the tab in front, so an AI agent can use it while the person looks elsewhere.
            // A hidden page would not draw, and clicks and screenshots would wait forever.
            resume_webview(&tab.webview, settings.eco_ram_mode);
            let _ = tab.webview.set_bounds(active_r);
            send_to_back(&tab.webview);
            let _ = tab.webview.set_visible(true);
        } else {
            let _ = tab.webview.set_visible(false);
            // Suspending would cut off the sound, leave the page half loaded, or keep a login
            // window waiting for an answer from the page that opened it. A page that shows a
            // notification would also miss the click on it.
            if settings.eco_ram_mode
                && !tab.audible
                && !tab.loading
                && !tab.is_notifying()
                && Some(id) != opener
            {
                suspend_webview(&tab.webview);
            } else {
                set_webview_low_memory(&tab.webview);
            }
        }
    }
    set_webview_low_memory(chrome_webview);
}

/// Puts a tab below all other tabs, without moving or focusing it.
#[cfg(target_os = "windows")]
fn send_to_back(webview: &WebView) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BOTTOM, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };
    let mut hwnd = HWND::default();
    unsafe {
        if webview.controller().ParentWindow(&mut hwnd).is_ok() {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = SetWindowPos(hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn send_to_back(_webview: &WebView) {}

/// Whether containers and workspaces can share the normal tabs' WebView2 processes, each in its own
/// profile. On a runtime without profile support wry ignores the profile name, which would mix
/// their cookies with those of normal tabs, so they keep their own data folder there.
#[cfg(target_os = "windows")]
fn container_profiles_supported() -> bool {
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        wry::webview_version().is_ok_and(|v| storage::runtime_supports_profiles(&v))
    })
}

#[cfg(not(target_os = "windows"))]
fn container_profiles_supported() -> bool {
    false
}

/// Picks the web context and WebView2 profile that hold a jar, see `PersistedData::jar`.
fn jar_context<'a>(
    jar: Option<&str>,
    normal_ctx: &'a mut WebContext,
    container_contexts: &'a mut HashMap<String, WebContext>,
) -> (&'a mut WebContext, Option<String>) {
    let Some(name) = jar else { return (normal_ctx, None) };
    if container_profiles_supported() {
        return (normal_ctx, Some(storage::jar_profile_name(name)));
    }
    let ctx = container_contexts
        .entry(name.to_string())
        .or_insert_with(|| {
            let dir = storage::jar_data_dir(name);
            #[cfg(target_os = "windows")]
            connection::prepare_folder(&dir);
            WebContext::new(Some(dir))
        });
    (ctx, None)
}

#[allow(clippy::too_many_arguments)]
fn create_tab(
    id: u32,
    initial_url: &str,
    incognito: bool,
    window: &Window,
    bounds: Rect,
    proxy: &EventLoopProxy<UserEvent>,
    web_context: &mut WebContext,
    adblock_flag: &Arc<AtomicBool>,
    force_dark: bool,
    next_download_id: &Arc<std::sync::atomic::AtomicU32>,
    user_agent: &str,
    container_profile: Option<&str>,
    opener: Option<&Tab>,
    focused: bool,
) -> wry::Result<Tab> {
    let title_proxy = proxy.clone();
    let nav_proxy = proxy.clone();
    let load_proxy = proxy.clone();
    let shortcut_proxy = proxy.clone();
    let ab_flag = Arc::clone(adblock_flag);

    // First, so that it can keep the original error page's script errors out of the dev log.
    let mut init_script = error_page::script(&NEWTAB_ATTRS.read().map(|a| a.clone()).unwrap_or_default());
    init_script.push_str(CONTENT_SHORTCUT_JS);
    init_script.push_str(DEV_INSPECTOR_JS);
    init_script.push_str(PASSKEY_BRIDGE_JS);
    init_script.push_str(fill::PAGE_JS);
    init_script.push_str(translate::DETECT_JS);
    #[cfg(target_os = "windows")]
    init_script.push_str(push::PAGE_JS);
    #[cfg(not(target_os = "windows"))]
    if notifications_enabled() {
        init_script.push_str(NOTIFICATION_BRIDGE_JS);
    }
    if adblock_flag.load(Ordering::Relaxed) {
        init_script.push_str(adblock::COSMETIC_FILTER_JS);
    }
    if force_dark {
        init_script.push_str(FORCE_DARK_ON_JS);
    }

    let mut builder = WebViewBuilder::new_with_web_context(web_context)
        .with_custom_protocol("rustbrowser".into(), |_webview_id, req| {
            let address = req.uri().to_string();
            let attrs = NEWTAB_ATTRS.read().map(|a| a.clone()).unwrap_or_default();
            let html = if error_page::is_crash_page(&address) {
                error_page::CRASH_HTML.to_string()
            } else if pages::is_empty_page(&address) {
                pages::empty_html(&attrs)
            } else {
                lang::page(&NEWTAB_HTML.replacen(NEWTAB_DEFAULT_ATTRS, &attrs, 1))
            };
            Response::builder()
                .status(StatusCode::OK)
                .header("Content-Type", "text/html; charset=utf-8")
                .body(html.into_bytes().into())
                .unwrap()
        })
        .with_bounds(bounds)
        .with_focused(focused)
        .with_hotkeys_zoom(true)
        .with_devtools(true)
        .with_initialization_script(&init_script)
        // Two lists under one field would cover each other.
        .with_general_autofill_enabled(!fill::HAS_PROFILES.load(Ordering::Relaxed))
        .with_ipc_handler(move |req| {
            if let Ok(msg) = serde_json::from_str::<ContentIpc>(req.body()) {
                match msg {
                    ContentIpc::Video(asked) => {
                        let _ = shortcut_proxy.send_event(UserEvent::VideoAsked(id, asked));
                    }
                    ContentIpc::PageLanguage { language } => {
                        let _ = shortcut_proxy.send_event(UserEvent::PageLanguage(id, language));
                    }
                    ContentIpc::Translate { token, batch, lines } => {
                        let _ = shortcut_proxy.send_event(UserEvent::Translate { tab: id, token, batch, lines });
                    }
                    ContentIpc::Fill(event) => {
                        let address = req.uri().to_string();
                        let _ = shortcut_proxy.send_event(UserEvent::Fill { tab: id, address, event });
                    }
                    ContentIpc::Shortcut { action } if action == "middle_down" => {
                        #[cfg(target_os = "windows")]
                        tab_events::middle_button_pressed();
                    }
                    ContentIpc::Shortcut { action } => {
                        let _ = shortcut_proxy.send_event(UserEvent::ContentShortcut(action));
                    }
                    ContentIpc::DevLog { kind, message } => {
                        let _ = shortcut_proxy.send_event(UserEvent::DevLog(id, kind, message));
                    }
                    ContentIpc::SiteStorage {
                        local_storage,
                        cookies,
                    } => {
                        let _ = shortcut_proxy
                            .send_event(UserEvent::SiteStorage(local_storage, cookies));
                    }
                    ContentIpc::MarkdownExport { title, markdown } => {
                        let _ = shortcut_proxy
                            .send_event(UserEvent::MarkdownExport(title, markdown));
                    }
                    ContentIpc::WebNotification { title, body } => {
                        let _ = shortcut_proxy
                            .send_event(UserEvent::WebNotification(title, body));
                    }
                    ContentIpc::AudioSpectrum { bins } => {
                        let _ = shortcut_proxy
                            .send_event(UserEvent::AudioSpectrum(id, bins));
                    }
                    ContentIpc::PasskeyCreated {
                        rp_id,
                        rp_name,
                        user_name,
                        credential_id,
                        public_key_jwk,
                        private_key_jwk,
                    } => {
                        let _ = shortcut_proxy.send_event(UserEvent::PasskeyCreated(
                            storage::PasskeyRecord {
                                id: 0,
                                rp_id,
                                rp_name,
                                user_name,
                                credential_id,
                                public_key_jwk,
                                private_key_jwk,
                                sign_count: 0,
                                created_at: storage::now_secs(),
                            },
                        ));
                    }
                    ContentIpc::PasskeyUsed { credential_id } => {
                        let _ = shortcut_proxy.send_event(UserEvent::PasskeyUsed(credential_id));
                    }
                    #[cfg(target_os = "windows")]
                    ContentIpc::Push(request) => {
                        let address = req.uri().to_string();
                        let _ = shortcut_proxy
                            .send_event(UserEvent::PushRequest { tab: id, address, request });
                    }
                    #[cfg(target_os = "windows")]
                    ContentIpc::FocusTab => {
                        let _ = shortcut_proxy.send_event(UserEvent::FocusTab(id));
                    }
                    #[cfg(target_os = "windows")]
                    ContentIpc::PageFocused => {
                        let _ = shortcut_proxy.send_event(UserEvent::PageFocused(id));
                    }
                    #[cfg(target_os = "windows")]
                    ContentIpc::NotificationShown { stays } => {
                        let _ = shortcut_proxy.send_event(UserEvent::NotificationShown(id, stays));
                    }
                    #[cfg(target_os = "windows")]
                    ContentIpc::NotificationsClosed => {
                        let _ = shortcut_proxy.send_event(UserEvent::NotificationsClosed(id));
                    }
                }
            }
        })
        .with_document_title_changed_handler(move |title| {
            let _ = title_proxy.send_event(UserEvent::TitleChanged(id, title));
        })
        .with_on_page_load_handler(move |event, _url| {
            let loading = matches!(event, PageLoadEvent::Started);
            let _ = load_proxy.send_event(UserEvent::PageLoading(id, loading));
        })
        .with_navigation_handler(move |url| {
            if ab_flag.load(Ordering::Relaxed) && adblock::should_block_url(&url) {
                let _ = nav_proxy.send_event(UserEvent::AdBlocked);
                return false;
            }
            // On Windows tab_events reports the address once the page really changed.
            #[cfg(not(target_os = "windows"))]
            let _ = nav_proxy.send_event(UserEvent::UrlChanged { id, url, same_page: false });
            true
        })
        .with_permission_handler(|kind| match kind {
            // `push::attach` asks the person, which takes longer than an answer from here may.
            #[cfg(target_os = "windows")]
            PermissionKind::Notifications => PermissionResponse::Default,
            #[cfg(not(target_os = "windows"))]
            PermissionKind::Notifications => {
                if notifications_enabled() {
                    PermissionResponse::Allow
                } else {
                    PermissionResponse::Deny
                }
            }
            PermissionKind::Autoplay => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        });

    if download_rules::in_use().video_button {
        // Players often sit in a frame of another website.
        builder = builder.with_initialization_script_for_main_only(lang::script(VIDEO_JS), false);
    }
    if !user_agent.is_empty() {
        builder = builder.with_user_agent(user_agent);
    }
    #[cfg(target_os = "windows")]
    {
        builder = builder
            .with_browser_accelerator_keys(false)
            .with_additional_browser_args(webview_args());
        if let Some(profile) = container_profile {
            builder = builder.with_profile_name(profile);
        }
        // The page that opened this tab loads the address, so that both stay linked.
        builder = match opener {
            Some(opener) => builder.with_environment(opener.webview.environment()),
            None => builder.with_url(loadable_url(initial_url)),
        };
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (container_profile, opener);
        let new_win_proxy = proxy.clone();
        builder = builder.with_url(loadable_url(initial_url)).with_new_window_req_handler(move |url, _| {
            let _ = new_win_proxy.send_event(UserEvent::OpenNewTab { opener: id, url });
            wry::NewWindowResponse::Deny
        });
        builder = report_downloads(builder, id, proxy, next_download_id);
    }

    // A page can open an empty window and fill it by script. Any other tab that a page opens
    // is empty only when its address turns out to be a download.
    let filled_by_opener = opener.is_some() && initial_url == "about:blank";

    let webview = builder.build_as_child(window)?;
    attach_windows_hotkeys(&webview, proxy);
    attach_request_blocker(&webview, adblock_flag);
    #[cfg(target_os = "windows")]
    {
        tab_events::attach(&webview, id, proxy);
        let may_be_only_download = opener.is_some() && !filled_by_opener;
        downloads::attach(&webview, id, proxy, next_download_id, may_be_only_download);
        push::attach(&webview, id, incognito, proxy);
    }

    Ok(Tab {
        id,
        title: match pages::title(initial_url) {
            Some(title) => title.to_string(),
            None if initial_url == NEWTAB_URL => "New Tab".to_string(),
            None => "Loading...".to_string(),
        },
        url: initial_url.to_string(),
        loading: !is_instant(initial_url),
        incognito,
        pinned: false,
        muted: false,
        sleeping: false,
        zoom: 1.0,
        workspace: "Default".to_string(),
        container: None,
        container_color: None,
        jar: None,
        devtools_open: false,
        last_active_at: storage::now_secs(),
        can_go_back: false,
        can_go_forward: false,
        audible: false,
        group: None,
        language: String::new(),
        translation: None,
        opener: opener.map(|t| t.id),
        has_page: filled_by_opener,
        error_page: false,
        crashed: false,
        agent_site: None,
        agent_until: None,
        notifying_until: None,
        webview,
    })
}

/// Saves downloads and reports their start and end where WebView2 is not available.
#[cfg(not(target_os = "windows"))]
fn report_downloads<'a>(
    builder: WebViewBuilder<'a>,
    tab_id: u32,
    proxy: &EventLoopProxy<UserEvent>,
    next_download_id: &Arc<std::sync::atomic::AtomicU32>,
) -> WebViewBuilder<'a> {
    use std::sync::Mutex;
    let running: Arc<Mutex<HashMap<PathBuf, (u32, String)>>> = Arc::default();
    let started = Arc::clone(&running);
    let next_id = Arc::clone(next_download_id);
    let (start_proxy, done_proxy) = (proxy.clone(), proxy.clone());
    builder
        .with_download_started_handler(move |url, path| {
            let Ok(mut running) = started.lock() else { return false };
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let reserved = running.keys().cloned().collect();
            *path = downloads::unique_path(&storage::downloads_dir(), &name, &reserved);
            let id = next_id.fetch_add(1, Ordering::Relaxed);
            running.insert(path.clone(), (id, url.clone()));
            let _ = start_proxy.send_event(UserEvent::Download(DownloadEvent::Started {
                id,
                tab_id,
                filename: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                url,
                path: path.to_string_lossy().into_owned(),
                total: None,
            }));
            true
        })
        .with_download_completed_handler(move |url, path, success| {
            let Ok(mut running) = running.lock() else { return };
            // Some systems leave out the path, so fall back to the address.
            let key = path.filter(|p| running.contains_key(p)).or_else(|| {
                running.iter().find(|(_, (_, u))| *u == url).map(|(p, _)| p.clone())
            });
            if let Some((id, _)) = key.and_then(|k| running.remove(&k)) {
                let state = if success { downloads::DONE } else { downloads::FAILED };
                let _ = done_proxy
                    .send_event(UserEvent::Download(DownloadEvent::Finished { id, state }));
            }
        })
}

/// Picks the tab to show after the one at `closed` went away: the tab that opened it, or else
/// its neighbor, always within the same workspace. Tabs in folded groups come last.
fn tab_after_closing(
    tabs: &HashMap<u32, Tab>,
    order: &[u32],
    closed: usize,
    workspace: &str,
    opener: Option<u32>,
    groups: &[TabGroup],
) -> Option<u32> {
    let here = |id: &u32| tabs.get(id).is_some_and(|t| t.workspace == workspace);
    let visible = |id: &u32| here(id) && !tabs[id].is_folded(groups);
    let (before, after) = order.split_at(closed.min(order.len()));
    let mut nearest = after.iter().chain(before.iter().rev()).copied();
    opener
        .filter(here)
        .or_else(|| nearest.clone().find(visible))
        .or_else(|| nearest.find(here))
}

fn has_active_download(downloads: &[storage::DownloadItem], tab_id: u32) -> bool {
    downloads.iter().any(|d| d.tab_id == tab_id && d.state == downloads::ACTIVE)
}

/// Whether a download is still to be finished. One that waits for the person to keep or discard
/// the file has nothing more to do.
fn is_busy(item: &storage::DownloadItem) -> bool {
    match item.state.as_str() {
        downloads::ACTIVE => !item.needs_confirm,
        downloads::QUEUED | downloads::ASKING => true,
        _ => false,
    }
}

/// Whether the file is there and only waits for the person to keep or discard it, which can also
/// be done the next time that Zivar runs.
fn is_undecided(item: &storage::DownloadItem) -> bool {
    item.own && item.needs_confirm && !item.incognito
}

/// Writes what the engine tells about a download into the list.
fn take_report(item: &mut storage::DownloadItem, report: download_engine::Report) {
    item.state = report.state.to_string();
    item.kind = download_rules::kind_of(&report.filename).to_string();
    item.filename = report.filename;
    item.path = report.path;
    item.url = report.url;
    item.received = report.received;
    item.total = report.total.unwrap_or(if report.state == downloads::DONE { report.received } else { 0 });
    item.resumable = report.resumable;
    item.needs_confirm = report.needs_confirm;
    item.awaits_link = report.awaits_link;
    item.error = report.error;
    item.own = !matches!(report.state, downloads::DONE | downloads::CANCELED);
}

/// A download of a video for the list, and the same for the engine.
fn video_download(
    id: u32,
    (name, address): (&str, String),
    ask: &VideoAsk,
    (plan, folder): (video::Plan, &str),
    now: bool,
) -> (storage::DownloadItem, download_engine::New) {
    let filename = download_rules::safe_name(&format!("{}.{}", name.trim(), plan.choice.extension()));
    let item = storage::DownloadItem {
        id,
        kind: download_rules::kind_of(&filename).to_string(),
        filename: filename.clone(),
        url: address.clone(),
        state: if now { downloads::QUEUED } else { downloads::PAUSED }.to_string(),
        total: plan.choice.size,
        page: ask.asked.page.clone(),
        jar: ask.jar.clone(),
        own: true,
        resumable: true,
        video: true,
        added: storage::now_secs(),
        incognito: ask.incognito,
        ..Default::default()
    };
    let new = download_engine::New {
        url: address,
        page: item.page.clone(),
        name: Some(filename),
        dir: storage::downloads_dir(),
        private: item.incognito,
        total: Some(plan.choice.size).filter(|&size| size > 0),
        resumable: true,
        video: Some(plan),
        folder: folder.to_string(),
    };
    (item, new)
}

/// What the icon beside the clock says while only downloads are left of Zivar.
#[cfg(target_os = "windows")]
fn background_tip(items: &[storage::DownloadItem], waits: Option<&str>) -> String {
    let left: Vec<_> = items.iter().filter(|item| is_busy(item)).collect();
    let files = if left.len() == 1 { "1 file".to_string() } else { format!("{} files", left.len()) };
    if let Some(from) = waits.filter(|_| left.iter().all(|item| item.state != downloads::ACTIVE)) {
        return lang::say(&format!("Zivar downloads {files} at {from}"));
    }
    let (received, total) = left.iter().filter(|item| item.total > 0).fold((0, 0), |(received, total), item| (received + item.received, total + item.total));
    match (received * 100).checked_div(total) {
        Some(percent) => lang::say(&format!("Zivar downloads {files}, {percent}% done")),
        None => lang::say(&format!("Zivar downloads {files}")),
    }
}

fn finished_download(downloads: &[storage::DownloadItem], id: u32) -> Option<&storage::DownloadItem> {
    downloads.iter().find(|d| d.id == id && d.state == downloads::DONE)
}

/// Forgets the oldest downloads that are over once there are many.
fn trim_downloads(downloads: &mut Vec<storage::DownloadItem>) {
    let mut finished = 0;
    downloads.retain(|item| {
        finished += usize::from(!downloads::is_unfinished(&item.state));
        downloads::is_unfinished(&item.state) || finished <= MAX_DOWNLOADS
    });
}

/// Gets the additional tools for the question with this number about a video.
fn install_tools(proxy: &EventLoopProxy<UserEvent>, ask: u32) {
    let proxy = proxy.clone();
    std::thread::spawn(move || {
        let result = video_tools::install(&|percent| {
            let _ = proxy.send_event(UserEvent::VideoToolsProgress { ask, percent });
        });
        let _ = proxy.send_event(UserEvent::VideoToolsReady { ask, result: result.map(drop) });
    });
}

/// Tells the page about Zivar about the additional tools. `percent` is set while they arrive.
fn tell_tools(chrome_webview: &WebView, percent: Option<u32>, problem: Option<String>) {
    let state = serde_json::json!({
        "tools": video_tools::list(),
        "canInstall": video_tools::can_install(),
        "megabytes": video_tools::DOWNLOAD_MB,
        "percent": percent,
        "problem": problem,
    });
    let _ = chrome_webview.evaluate_script(&format!("window.onTools({state});"));
}

/// Shows a message outside of the window.
fn notify(title: String, body: String) {
    std::thread::spawn(move || {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            let esc = |s: &str| {
                s.replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
                    .replace('"', "&quot;")
                    .replace('\'', "&apos;")
            };
            let t = esc(&title);
            let b = esc(&body);
            let ps = format!(
                "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null; \
                 [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null; \
                 $xml = New-Object Windows.Data.Xml.Dom.XmlDocument; \
                 $xml.LoadXml('<toast><visual><binding template=\"ToastGeneric\"><text>{t}</text><text>{b}</text></binding></visual></toast>'); \
                 $toast = [Windows.UI.Notifications.ToastNotification]::new($xml); \
                 [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('Zivar Browser').Show($toast)"
            );
            let _ = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
                .creation_flags(0x0800_0000)
                .status();
        }
        #[cfg(target_os = "macos")]
        {
            let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
            let script = format!(
                "display notification \"{}\" with title \"{}\"",
                esc(&body),
                esc(&title)
            );
            let _ = std::process::Command::new("osascript")
                .args(["-e", &script])
                .status();
        }
        #[cfg(target_os = "linux")]
        {
            let _ = std::process::Command::new("notify-send")
                .args([title.as_str(), body.as_str()])
                .status();
        }
    });
}

/// Shows a short message in the browser's own interface.
/// Runs a script in a page without counting as a click by the person, which would let the page
/// open pop-ups.
fn run_quietly(webview: &WebView, script: &str) {
    #[cfg(target_os = "windows")]
    {
        let run = serde_json::json!({ "expression": script, "userGesture": false, "silent": true });
        network::call(&webview.webview(), "", "Runtime.evaluate", &run.to_string(), |_| {});
    }
    #[cfg(not(target_os = "windows"))]
    let _ = webview.evaluate_script(script);
}

/// Tells the card about a translation what happens in a tab. `null` when it is over.
fn show_translate_step(chrome_webview: &WebView, step: serde_json::Value) {
    let _ = chrome_webview.evaluate_script(&format!("window.onTranslateStep({step});"));
}

/// Tells the page about Zivar which languages were downloaded.
fn tell_languages(chrome_webview: &WebView, problem: Option<String>) {
    let state = serde_json::json!({ "languages": translate::list(), "problem": problem });
    let _ = chrome_webview.evaluate_script(&format!("window.onLanguages({state});"));
}

fn toast(chrome_webview: &WebView, message: &str) {
    if let Ok(json) = serde_json::to_string(message) {
        let _ = chrome_webview
            .evaluate_script(&format!("if(window.onToast) window.onToast({json});"));
    }
}

fn inject_matching_userscripts(tab: &Tab, userscripts: &[storage::Userscript]) {
    let host = Url::parse(&tab.url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .unwrap_or_default();
    if host.is_empty() && !userscripts.iter().any(|u| u.enabled && u.domain == "*") {
        return;
    }
    for us in userscripts.iter().filter(|u| u.enabled) {
        let pat = us.domain.trim().to_ascii_lowercase();
        let matched = pat == "*" || (!host.is_empty() && (host == pat || host.ends_with(&format!(".{pat}"))));
        if !matched {
            continue;
        }
        if us.kind == "css" {
            if let Ok(css_json) = serde_json::to_string(&us.code) {
                let script = format!(
                    "(function(){{const s=document.createElement('style');s.textContent={css_json};(document.head||document.documentElement).appendChild(s);}})();"
                );
                let _ = tab.webview.evaluate_script(&script);
            }
        } else {
            let _ = tab.webview.evaluate_script(&us.code);
        }
    }
}

/// Mutes the whole tab, including frames from other sites.
#[cfg(target_os = "windows")]
fn apply_tab_mute(webview: &WebView, muted: bool) {
    tab_events::set_muted(webview, muted);
}

#[cfg(not(target_os = "windows"))]
fn apply_tab_mute(webview: &WebView, muted: bool) {
    let script = format!(
        r#"(function(){{
  const m = {muted};
  window.__zvTabMuted = m;
  document.querySelectorAll('video, audio').forEach(el => {{ el.muted = m; }});
  if (m && !window.__zvMuteObs) {{
    window.__zvMuteObs = new MutationObserver(() => {{
      if (window.__zvTabMuted) {{
        document.querySelectorAll('video, audio').forEach(el => {{ if (!el.muted) el.muted = true; }});
      }}
    }});
    if (document.documentElement) window.__zvMuteObs.observe(document.documentElement, {{ childList: true, subtree: true }});
  }}
}})();"#
    );
    let _ = webview.evaluate_script(&script);
}

fn sync_net_config(webview: &WebView, rules: &[storage::MockRule], throttle: &str) {
    if let (Ok(rules_json), Ok(th_json)) = (
        serde_json::to_string(rules),
        serde_json::to_string(throttle),
    ) {
        let script = format!(
            "window.__zvNetRules = {rules_json}; window.__zvNetThrottle = {th_json};"
        );
        let _ = webview.evaluate_script(&script);
    }
}

fn sync_passkey_config(webview: &WebView, enabled: bool, passkeys: &[storage::PasskeyRecord]) {
    if let Ok(pk_json) = serde_json::to_string(passkeys) {
        let flag = if enabled { "true" } else { "false" };
        let script = format!(
            "window.__zvVirtualPasskey = {flag}; window.__zvStoredPasskeys = {pk_json};"
        );
        let _ = webview.evaluate_script(&script);
    }
}

#[cfg(target_os = "windows")]
fn attach_windows_hotkeys(webview: &WebView, proxy: &EventLoopProxy<UserEvent>) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
        COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
    };
    use webview2_com::AcceleratorKeyPressedEventHandler;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
    };

    let controller = webview.controller();
    let hk_proxy = proxy.clone();
    unsafe {
        let mut token = 0i64;
        let _ = controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                args.KeyEventKind(&mut kind)?;
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                {
                    return Ok(());
                }
                let mut vk = 0u32;
                args.VirtualKey(&mut vk)?;
                let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                let alt = (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;

                let action = match (ctrl, shift, alt, vk) {
                    (true, true, false, 0x4E) => Some("new_incognito"), // Ctrl+Shift+N
                    (true, true, false, 0x54) => Some("reopen_closed"), // Ctrl+Shift+T
                    (true, true, false, 0x42) => Some("bookmarks_bar"), // Ctrl+Shift+B
                    (true, true, false, 0x45) => Some("network_panel"), // Ctrl+Shift+E
                    (true, false, false, 0x54) => Some("new_tab"),      // Ctrl+T
                    (true, false, false, 0x57 | 0x73) => Some("close_tab"), // Ctrl+W / Ctrl+F4
                    (true, false, false, 0x4C) => Some("focus_url"),    // Ctrl+L
                    (false, false, true, 0x44) => Some("focus_url"),    // Alt+D
                    (false, false, false, 0x75) => Some("focus_url"),   // F6
                    (true, false, false, 0x50) => Some("print"),        // Ctrl+P
                    (true, false, false, 0x53) => Some("save_page"),    // Ctrl+S
                    (true, false, false, 0x44) => Some("bookmark"),     // Ctrl+D
                    (true, false, false, 0x48) => Some("history"),      // Ctrl+H
                    (true, false, false, 0x4A) => Some("downloads"),    // Ctrl+J
                    (true, true, false, 0x4F) => Some("bookmarks"),     // Ctrl+Shift+O
                    (true, true, false, 0x2E) => Some("clear_data"),    // Ctrl+Shift+Delete
                    (true, false, false, 0x47) | (false, false, false, 0x72) => {
                        Some("find_next") // Ctrl+G / F3
                    }
                    (true, true, false, 0x47) | (false, true, false, 0x72) => {
                        Some("find_prev") // Ctrl+Shift+G / Shift+F3
                    }
                    (true, true, false, 0x52)                           // Ctrl+Shift+R
                    | (true, false, false, 0x74)                        // Ctrl+F5
                    | (false, true, false, 0x74) => Some("hard_reload"), // Shift+F5
                    (true, true, false, 0x09) => Some("prev_tab"),      // Ctrl+Shift+Tab
                    (true, false, false, 0x22) => Some("next_tab"),     // Ctrl+PageDown
                    (true, false, false, 0x21) => Some("prev_tab"),     // Ctrl+PageUp
                    (false, false, true, 0x24) => Some("home"),         // Alt+Home
                    (false, false, false, 0x7A) => Some("fullscreen"),  // F11
                    (true, false, false, 0x31) => Some("tab_1"),
                    (true, false, false, 0x32) => Some("tab_2"),
                    (true, false, false, 0x33) => Some("tab_3"),
                    (true, false, false, 0x34) => Some("tab_4"),
                    (true, false, false, 0x35) => Some("tab_5"),
                    (true, false, false, 0x36) => Some("tab_6"),
                    (true, false, false, 0x37) => Some("tab_7"),
                    (true, false, false, 0x38) => Some("tab_8"),
                    (true, false, false, 0x39) => Some("tab_9"),        // Last tab
                    (true, false, false, 0x4B) => Some("command_palette"), // Ctrl+K
                    (true, false, false, 0x46) => Some("find"),         // Ctrl+F
                    (true, false, false, 0x52) => Some("reload"),       // Ctrl+R
                    (true, false, false, 0x09) => Some("next_tab"),     // Ctrl+Tab
                    (true, _, false, 0xBB | 0x6B) => Some("zoom_in"),   // Ctrl+= / Ctrl++
                    (true, _, false, 0xBD | 0x6D) => Some("zoom_out"),  // Ctrl+-
                    (true, false, false, 0x30 | 0x60) => Some("zoom_reset"), // Ctrl+0
                    (false, false, true, 0x25) => Some("back"),         // Alt+Left
                    (false, false, true, 0x27) => Some("forward"),      // Alt+Right
                    (false, false, false, 0x74) => Some("reload"),      // F5
                    (false, false, false, 0x7B) => Some("devtools"),    // F12
                    _ => None,
                };
                if let Some(act) = action {
                    let _ = args.SetHandled(true);
                    let _ = hk_proxy.send_event(UserEvent::ContentShortcut(act.to_string()));
                }
                Ok(())
            })),
            &mut token,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_windows_hotkeys(_webview: &WebView, _proxy: &EventLoopProxy<UserEvent>) {}

/// Stops ad and tracker requests before they are downloaded, so they cost no memory.
#[cfg(target_os = "windows")]
fn attach_request_blocker(webview: &WebView, adblock_flag: &Arc<AtomicBool>) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL, ICoreWebView2_22,
    };
    use webview2_com::{take_pwstr, WebResourceRequestedEventHandler};
    use windows::core::{w, Interface, HSTRING, PWSTR};

    let core = webview.webview();
    let env = webview.environment();
    let enabled = Arc::clone(adblock_flag);
    // The newer call also covers cross-site iframes and workers.
    let core_22 = core.cast::<ICoreWebView2_22>().ok();
    unsafe {
        for pattern in adblock::request_filters() {
            let pattern = HSTRING::from(pattern);
            let _ = match &core_22 {
                Some(core_22) => core_22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &pattern,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                ),
                None => core
                    .AddWebResourceRequestedFilter(&pattern, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL),
            };
        }

        let mut token = 0i64;
        let _ = core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                let (Some(sender), Some(args)) = (sender, args) else { return Ok(()) };
                if !enabled.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let mut uri = PWSTR::null();
                args.Request()?.Uri(&mut uri)?;
                let uri = take_pwstr(uri);
                let mut page = PWSTR::null();
                sender.Source(&mut page)?;
                let page = take_pwstr(page);
                let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                args.ResourceContext(&mut context)?;
                let is_document = context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT;

                if adblock::should_block_request(&uri, &page, is_document) {
                    let response =
                        env.CreateWebResourceResponse(None, 403, w!("Blocked"), w!(""))?;
                    args.SetResponse(&response)?;
                    adblock::count_blocked_request();
                }
                Ok(())
            })),
            &mut token,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_request_blocker(_webview: &WebView, _adblock_flag: &Arc<AtomicBool>) {}

/// Turns the suggestions of WebView2 itself on or off, from the next page on.
#[cfg(target_os = "windows")]
fn set_general_autofill(webview: &WebView, on: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings4;
    use windows::core::Interface;
    unsafe {
        let settings = webview.controller().CoreWebView2().and_then(|w| w.Settings());
        if let Ok(settings) = settings.and_then(|s| s.cast::<ICoreWebView2Settings4>()) {
            let _ = settings.SetIsGeneralAutofillEnabled(on);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn set_general_autofill(_webview: &WebView, _on: bool) {}

#[cfg(target_os = "windows")]
fn set_webview_low_memory(webview: &WebView) {
    let _ = webview.set_memory_usage_level(wry::MemoryUsageLevel::Low);
}

#[cfg(not(target_os = "windows"))]
fn set_webview_low_memory(_webview: &WebView) {}

#[cfg(target_os = "windows")]
fn suspend_webview(webview: &WebView) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use webview2_com::TrySuspendCompletedHandler;
    use windows::core::Interface;
    let _ = webview.set_memory_usage_level(wry::MemoryUsageLevel::Low);
    if let Ok(wv3) = webview.webview().cast::<ICoreWebView2_3>() {
        unsafe {
            let _ = wv3.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(()))));
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn suspend_webview(_webview: &WebView) {}

#[cfg(target_os = "windows")]
fn resume_webview(webview: &WebView, eco_mode: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use windows::core::Interface;
    if let Ok(wv3) = webview.webview().cast::<ICoreWebView2_3>() {
        unsafe {
            let _ = wv3.Resume();
        }
    }
    let level = if eco_mode {
        wry::MemoryUsageLevel::Low
    } else {
        wry::MemoryUsageLevel::Normal
    };
    let _ = webview.set_memory_usage_level(level);
}

#[cfg(not(target_os = "windows"))]
fn resume_webview(_webview: &WebView, _eco_mode: bool) {}

#[cfg(target_os = "windows")]
fn trim_host_working_set() {
    use windows::Win32::System::Memory::{
        SetProcessWorkingSetSizeEx, SETPROCESSWORKINGSETSIZEEX_FLAGS,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let _ = SetProcessWorkingSetSizeEx(
            GetCurrentProcess(),
            usize::MAX,
            usize::MAX,
            SETPROCESSWORKINGSETSIZEEX_FLAGS(0),
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn trim_host_working_set() {}

fn sync_chrome_ui(
    chrome_webview: &WebView,
    tabs: &HashMap<u32, Tab>,
    tab_order: &[u32],
    active_tab: u32,
    split_tab: Option<u32>,
    data: &storage::PersistedData,
    downloads: &[storage::DownloadItem],
    active_workspace: &str,
    dev_logs: &[DevLogEntry],
    extra: &ExtraUiState,
    viewport_preset: &str,
    blocked_count: u64,
) {
    let state = BrowserState {
        version: update::VERSION,
        active_tab_id: active_tab,
        page_tab_id: page_tab(tabs, active_tab),
        split_tab_id: split_tab,
        split_pair: extra.split_pair,
        always_on_top: extra.always_on_top,
        tabs: tab_order
            .iter()
            .filter_map(|id| tabs.get(id))
            .map(|t| TabInfo {
                id: t.id,
                // Zivar's own pages have a name in the language of the person.
                title: match pages::title(&t.url) {
                    Some(title) => lang::say(title),
                    None if t.url == NEWTAB_URL => lang::say("New Tab"),
                    None => t.title.clone(),
                },
                url: t.url.clone(),
                loading: t.loading,
                incognito: t.incognito,
                pinned: t.pinned,
                muted: t.muted,
                sleeping: t.sleeping,
                zoom: t.zoom,
                workspace: t.workspace.clone(),
                container: t.container.clone(),
                container_color: t.container_color.clone(),
                can_go_back: t.can_go_back,
                can_go_forward: t.can_go_forward,
                audible: t.audible,
                agent: data.settings.agent_access && t.is_open_to_agents(),
                group: t.group,
                language: t.language.clone(),
                translated_from: t.translation.as_ref().map(|shown| shown.from.clone()),
                translated_to: t.translation.as_ref().map(|shown| shown.to.clone()),
            })
            .collect(),
        tab_groups: &extra.tab_groups,
        bookmarks: &data.bookmarks,
        history: &data.history,
        downloads,
        download_queue: &extra.download_queue,
        downloads_wait: extra.downloads_wait,
        after_downloads: extra.after_downloads,
        networks_supported: networks::are_supported(),
        download_capture: cfg!(target_os = "windows"),
        settings: &data.settings,
        userscripts: &data.userscripts,
        mock_rules: &data.mock_rules,
        passkeys: data
            .passkeys
            .iter()
            .map(|p| PasskeySummary {
                id: p.id,
                rp_id: p.rp_id.clone(),
                rp_name: p.rp_name.clone(),
                user_name: p.user_name.clone(),
                credential_id: p.credential_id.clone(),
                sign_count: p.sign_count,
                created_at: p.created_at,
            })
            .collect(),
        net_throttle: if extra.net_throttle.is_empty() {
            "online"
        } else {
            &extra.net_throttle
        },
        workspaces: data
            .workspaces
            .iter()
            .filter_map(|name| Some((name, data.workspace_info.get(name)?)))
            .map(|(name, info)| WorkspaceSummary { name, color: &info.color, jar: info.jar.as_deref() })
            .collect(),
        active_workspace,
        containers: &data.containers,
        dev_logs,
        vault_exists: vault::vault_exists(),
        vault_unlocked: extra.vault_unlocked,
        vault_entries: if extra.vault_unlocked {
            &extra.vault_entries
        } else {
            &[]
        },
        vault_stays_open: extra.vault_stays_open,
        vault_can_stay_open: vault::CAN_STAY_OPEN,
        profiles: &data.profiles,
        never_save: &data.never_save,
        site_local_storage: &extra.site_local_storage,
        site_cookies: &extra.site_cookies,
        viewport_preset,
        blocked_count,
        agents: &extra.agents,
        translate_to: if data.settings.translate_to.is_empty() { translate::usual_target() } else { &data.settings.translate_to },
        connection_supported: connection::SUPPORTED,
        connection_waits: connection::SUPPORTED
            && data.settings.connection.needs_restart(connection::in_use()),
    };

    if let Ok(json) = serde_json::to_string(&state) {
        let script = format!("window.updateBrowserState({json});");
        let _ = chrome_webview.evaluate_script(&script);
    }
}

fn main() -> wry::Result<()> {
    // An AI agent starts Zivar like this to reach the window that is already open.
    if std::env::args().nth(1).as_deref() == Some("--mcp") {
        mcp::run();
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    {
        connection::wait_for_earlier();
        background::take_over();
    }
    update::clean_up();
    std::thread::spawn(video_tools::clean_up);
    let mut data = storage::load_data();
    lang::choose(&data.settings.language);
    #[cfg(target_os = "windows")]
    connection::start(&data.settings.connection);
    data.complete_workspaces();
    let adblock_flag = Arc::new(AtomicBool::new(data.settings.adblock_enabled));
    NOTIFICATIONS_ENABLED.store(data.settings.notifications_enabled, Ordering::Relaxed);
    #[cfg(target_os = "windows")]
    tab_events::BLOCK_POPUPS.store(data.settings.block_popups, Ordering::Relaxed);
    storage::set_downloads_dir(&data.settings.download_dir);
    download_rules::use_settings(&data.settings.downloads);
    fill::HAS_PROFILES.store(!data.profiles.is_empty(), Ordering::Relaxed);
    let next_download_id = Arc::new(std::sync::atomic::AtomicU32::new(
        data.downloads.iter().map(|d| d.id).max().unwrap_or(0) + 1,
    ));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let engine_proxy = std::sync::Mutex::new(proxy.clone());
    let engine = download_engine::Engine::new(
        storage::app_data_dir().join("downloads"),
        &data.settings.downloads,
        move |event| {
            if let Ok(proxy) = engine_proxy.lock() {
                let _ = proxy.send_event(UserEvent::Engine(event));
            }
        },
    );
    engine.restore(|id| {
        let item = data.downloads.iter().find(|d| d.id == id);
        item.is_some_and(|d| d.state == downloads::FAILED || downloads::is_unfinished(&d.state))
    });
    // The engine goes on with its own downloads. Others that still ran can no longer finish.
    for item in &mut data.downloads {
        item.own = engine.has(item.id);
        if downloads::is_unfinished(&item.state) {
            item.state = if item.own { downloads::PAUSED } else { downloads::FAILED }.to_string();
        }
    }

    let app_icon = Icon::from_rgba(APP_ICON_RGBA.to_vec(), 64, 64).ok();
    let mut win_builder = WindowBuilder::new()
        .with_title("Zivar Browser")
        .with_decorations(false)
        .with_window_icon(app_icon.clone())
        .with_inner_size(LogicalSize::new(1280.0, 820.0))
        .with_min_inner_size(LogicalSize::new(500.0, 360.0));
    #[cfg(target_os = "windows")]
    {
        // The shadow frame also gives the window its resizable edges and rounded corners.
        win_builder = win_builder
            .with_taskbar_icon(app_icon)
            .with_undecorated_shadow(true);
    }
    let window = win_builder
        .build(&event_loop)
        .expect("failed to build window");

    let mut normal_ctx = WebContext::new(Some(storage::normal_data_dir()));
    let incognito_dir = storage::incognito_data_dir();
    #[cfg(target_os = "windows")]
    connection::prepare_folder(&incognito_dir);
    let mut incognito_ctx = WebContext::new(Some(incognito_dir));
    let mut container_contexts: HashMap<String, WebContext> = HashMap::new();

    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    let mut chrome_height = ChromeLayout::docked(TOPBAR_HEIGHT);
    let mut split_tab: Option<u32> = None;
    let mut viewport_preset = String::from("desktop");
    let (chrome_r, content_r, _) = compute_rects(
        size.width,
        size.height,
        &data.settings,
        chrome_height,
        false,
        &viewport_preset,
    );

    let ipc_proxy = proxy.clone();
    let mut chrome_builder = WebViewBuilder::new_with_web_context(&mut normal_ctx)
        .with_html(chrome_html())
        .with_bounds(chrome_r)
        .with_asynchronous_custom_protocol(translate::SCHEME.into(), |_webview_id, request, responder| {
            // Reading a model takes a moment, in which the window would stand still.
            std::thread::spawn(move || {
                let (status, kind, bytes) = match translate::serve(request.uri().path()) {
                    Some((kind, bytes)) => (StatusCode::OK, kind, bytes),
                    None => (StatusCode::NOT_FOUND, "text/plain", Vec::new()),
                };
                let answer = Response::builder()
                    .status(status)
                    .header("Content-Type", kind)
                    // The window has no address of its own.
                    .header("Access-Control-Allow-Origin", "*")
                    .body(bytes);
                if let Ok(answer) = answer {
                    responder.respond(answer);
                }
            });
        })
        .with_ipc_handler(move |req| {
            if let Ok(cmd) = serde_json::from_str::<IpcCommand>(req.body()) {
                let _ = ipc_proxy.send_event(UserEvent::IpcMessage(cmd));
            }
        });
    #[cfg(target_os = "windows")]
    {
        chrome_builder = chrome_builder
            .with_browser_accelerator_keys(false)
            .with_additional_browser_args(webview_args());
    }
    let chrome_webview = chrome_builder.build_as_child(&window)?;
    attach_windows_hotkeys(&chrome_webview, &proxy);
    #[cfg(target_os = "windows")]
    tab_events::on_focus(&chrome_webview, &proxy, || UserEvent::ToolbarEntered);
    #[cfg(target_os = "windows")]
    tab_events::sign_in_to_proxy(&chrome_webview);
    set_webview_low_memory(&chrome_webview);

    // Lightweight background Auto Memory Saver ticker (every 30s)
    let mem_proxy = proxy.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(30));
        if mem_proxy.send_event(UserEvent::MemoryTick).is_err() {
            break;
        }
    });

    let mut next_tab_id: u32 = 1;
    let mut tabs: HashMap<u32, Tab> = HashMap::new();
    sync_newtab_settings(&data.settings, &tabs);
    let mut tab_order: Vec<u32> = Vec::new();
    // Lets Ctrl+Shift+T bring back the last session, also when it is not restored by itself.
    let after_update = std::env::args().any(|arg| arg == update::RESTORE_ARG);
    let restore_session =
        (data.settings.startup == "restore" || after_update) && !data.session.is_empty();
    let mut closed_tabs: Vec<storage::SessionTab> =
        if restore_session { Vec::new() } else { data.session.clone() };
    let mut downloads: Vec<storage::DownloadItem> = data.downloads.clone();
    // Closed tabs whose downloads are still running. Dropping them would stop the download.
    let mut downloading_tabs: Vec<Tab> = Vec::new();
    let mut page_fullscreen = false;
    let mut window_fullscreen = false;
    let mut quit_warning_shown = false;
    let mut video_ask: Option<VideoAsk> = None;
    let mut grab: Option<Grab> = None;
    // The countdown to what the person chose for the end of all downloads.
    let mut countdown: Option<(u32, system::AfterAll)> = None;
    let mut next_countdown = 0;
    #[cfg(target_os = "windows")]
    let mut background: Option<background::Background> = None;
    #[cfg(target_os = "windows")]
    let mut last_copied = String::new();
    // The window is closed, but downloads go on.
    #[cfg(target_os = "windows")]
    let mut stays_behind = false;
    #[cfg(target_os = "windows")]
    let mut is_behind = false;
    let mut last_find = String::new();
    let mut dev_logs: Vec<DevLogEntry> = Vec::new();
    let mut extra_ui = ExtraUiState {
        net_throttle: "online".to_string(),
        agents: agent::Agents::new(),
        ..ExtraUiState::default()
    };
    if data.settings.agent_access && extra_ui.agents.supported {
        extra_ui.agents.enable(true, &proxy);
    }
    extra_ui.vault_stays_open = vault::stays_open();
    if let Some((master, entries)) = vault::open_by_itself() {
        extra_ui.vault_unlocked = true;
        extra_ui.vault_master = Some(master);
        extra_ui.vault_entries = entries;
    }
    let mut logins = fill::Logins::default();
    // The number of the latest translation of a page, and whether a language is on its way.
    let mut last_translation = 0u32;
    let mut language_download = false;
    // The field with the list of logins or details under it.
    let mut fill_field: Option<fill::Field> = None;
    // Closed tabs of the last session still know their groups, so new ones need other ids.
    let mut next_group_id: u32 =
        data.session.iter().filter_map(|t| t.group.as_ref()).map(|g| g.id).max().unwrap_or(0) + 1;
    let mut next_mock_id: u32 = data.mock_rules.iter().map(|r| r.id).max().unwrap_or(0) + 1;
    let mut next_passkey_id: u32 = data.passkeys.iter().map(|p| p.id).max().unwrap_or(0) + 1;
    let mut active_workspace = data
        .workspaces
        .first()
        .cloned()
        .unwrap_or_else(|| "Default".to_string());
    let mut next_userscript_id: u32 = data.userscripts.iter().map(|u| u.id).max().unwrap_or(0) + 1;
    let mut blocked_count: u64 = 0;
    // Made when the API client is first opened.
    let mut api_client: Option<api_client::ApiClient> = None;
    let mut network_open = false;
    #[cfg(target_os = "windows")]
    let mut network_monitor: Option<network::Monitor> = None;
    #[cfg(target_os = "windows")]
    let mut push = push::Push::load(
        &data.settings.push_server,
        data.settings.notifications_enabled,
        &proxy,
    );
    #[cfg(target_os = "windows")]
    let notification_pages = push::OpenedPages::watch(&chrome_webview, &proxy);
    #[cfg(target_os = "windows")]
    let mut notification_asks: Vec<push::Ask> = Vec::new();
    #[cfg(target_os = "windows")]
    let mut quitting = false;
    // Set when the person closes Zivar to open it again, for a new version or connection.
    #[cfg(target_os = "windows")]
    let mut restarting = false;
    // The tab in front and since when.
    #[cfg(target_os = "windows")]
    let mut in_front = (0u32, std::time::Instant::now());
    // The page that has the focus, or had it until the person left for another program.
    #[cfg(target_os = "windows")]
    let mut entered_page: Option<u32> = None;

    let first_tabs = if restore_session {
        data.session.clone()
    } else {
        vec![storage::SessionTab {
            url: data.settings.home_url.clone(),
            title: String::new(),
            pinned: false,
            workspace: active_workspace.clone(),
            container: None,
            group: None,
            active: true,
        }]
    };
    let first_active = first_tabs.iter().position(|t| t.active).unwrap_or(0);

    let mut active_tab: u32 = 1;
    // The tab that was last in front in each workspace.
    let mut front_tabs: HashMap<String, u32> = HashMap::new();
    for (idx, saved) in first_tabs.into_iter().enumerate() {
        let id = next_tab_id;
        next_tab_id += 1;
        let is_active = idx == first_active;
        let jar = data.jar(saved.container.as_deref(), &saved.workspace);
        let (ctx, profile) =
            jar_context(jar.as_deref(), &mut normal_ctx, &mut container_contexts);
        if let Ok(mut tab) = create_tab(
            id,
            // Other tabs sleep until they are opened, so a large session costs little memory.
            if is_active { &saved.url } else { "about:blank" },
            false,
            &window,
            content_r,
            &proxy,
            ctx,
            &adblock_flag,
            data.settings.force_dark_mode,
            &next_download_id,
            &data.settings.user_agent,
            profile.as_deref(),
            None,
            true,
        ) {
            if is_active {
                active_tab = id;
                active_workspace = saved.workspace.clone();
            } else {
                tab.sleeping = true;
                tab.loading = false;
                tab.has_page = true;
                tab.url = saved.url;
                tab.title = saved.title;
            }
            tab.pinned = saved.pinned;
            tab.workspace = saved.workspace;
            tab.container_color = saved.container.as_ref().and_then(|name| {
                data.containers.iter().find(|c| c.name == *name).map(|c| c.color.clone())
            });
            tab.container = saved.container;
            tab.jar = jar;
            if let Some(group) = saved.group {
                tab.group = Some(group.id);
                if !extra_ui.tab_groups.iter().any(|g| g.id == group.id) {
                    extra_ui.tab_groups.push(group);
                }
            }
            tabs.insert(id, tab);
            tab_order.push(id);
        }
    }

    apply_layout(
        &window,
        &chrome_webview,
        &tabs,
        &tab_order,
        active_tab,
        split_tab,
        &data.settings,
        chrome_height,
        &viewport_preset,
    );
    sync_chrome_ui(
        &chrome_webview,
        &tabs,
        &tab_order,
        active_tab,
        split_tab,
        &data,
        &downloads,
        &active_workspace,
        &dev_logs,
        &extra_ui,
        &viewport_preset,
        blocked_count,
    );

    let _ = proxy.send_event(UserEvent::GoOnWithDownloads);

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        macro_rules! relayout {
            () => {
                apply_layout(
                    &window,
                    &chrome_webview,
                    &tabs,
                    &tab_order,
                    active_tab,
                    split_tab,
                    &data.settings,
                    chrome_height,
                    &viewport_preset,
                )
            };
        }
        // The tabs in the tab strip: those of this workspace, without the ones in folded groups.
        // A page on screen keeps its tab there, also when its group is folded.
        macro_rules! shown_tabs {
            () => {
                tab_order
                    .iter()
                    .copied()
                    .filter(|id| {
                        let on_screen = *id == active_tab || Some(*id) == split_tab;
                        tabs.get(id).is_some_and(|t| {
                            t.workspace == active_workspace
                                && (on_screen || !t.is_folded(&extra_ui.tab_groups))
                        })
                    })
                    .collect::<Vec<u32>>()
            };
        }
        // Puts the tabs back in order after one was added, moved, pinned or grouped.
        macro_rules! arrange_tabs {
            () => {
                groups::arrange(&mut tab_order, |id| {
                    tabs.get(&id).map_or((false, None), |t| (t.pinned, t.group))
                });
            };
        }
        // Puts a tab in front, with the other side of split view if it has one.
        macro_rules! activate {
            ($tab:expr) => {
                let before = page_tab(&tabs, active_tab);
                active_tab = $tab;
                split_tab = other_side(extra_ui.split_pair, active_tab);
                front_tabs.insert(active_workspace.clone(), active_tab);
                // A page of Zivar works on the website that was in front before it. Coming from
                // another workspace, it goes on with the one that it had.
                let before = before
                    .filter(|id| tabs.get(id).is_some_and(|t| t.workspace == active_workspace));
                if let Some(tab) = tabs.get_mut(&active_tab).filter(|t| t.is_own_page()) {
                    tab.opener = before.or(tab.opener);
                }
            };
        }
        // Gives the focus to a tab. Zivar's own pages are drawn by the toolbar's webview.
        macro_rules! focus_tab {
            () => {
                if let Some(tab) = tabs.get(&active_tab) {
                    let target = if tab.is_own_page() { &chrome_webview } else { &tab.webview };
                    let _ = target.focus();
                }
            };
        }
        // Makes a tab in the workspace in use and gives its id. It still has to be put in front.
        macro_rules! make_tab {
            ($url:expr) => {{
                let id = next_tab_id;
                next_tab_id += 1;
                let size = window.inner_size().to_logical::<f64>(window.scale_factor());
                let (_, content, _) = compute_rects(
                    size.width,
                    size.height,
                    &data.settings,
                    chrome_height,
                    split_tab.is_some(),
                    &viewport_preset,
                );
                let jar = data.jar(None, &active_workspace);
                let (ctx, profile) =
                    jar_context(jar.as_deref(), &mut normal_ctx, &mut container_contexts);
                let created = create_tab(
                    id,
                    $url,
                    false,
                    &window,
                    content,
                    &proxy,
                    ctx,
                    &adblock_flag,
                    data.settings.force_dark_mode,
                    &next_download_id,
                    &data.settings.user_agent,
                    profile.as_deref(),
                    None,
                    true,
                );
                created.ok().map(|mut tab| {
                    tab.workspace = active_workspace.clone();
                    tab.jar = jar;
                    tabs.insert(id, tab);
                    tab_order.push(id);
                    id
                })
            }};
        }
        // Ends split view if a tab that goes away was a side of it.
        macro_rules! unsplit {
            ($tab:expr) => {
                if other_side(extra_ui.split_pair, $tab).is_some() {
                    extra_ui.split_pair = None;
                    split_tab = None;
                }
            };
        }
        macro_rules! wake_tab {
            ($tab:expr) => {
                if let Some(tab) = tabs.get_mut(&$tab) {
                    tab.last_active_at = storage::now_secs();
                    resume_webview(&tab.webview, data.settings.eco_ram_mode);
                    if tab.sleeping {
                        tab.sleeping = false;
                        tab.loading = true;
                        let _ = tab.webview.load_url(&loadable_url(&tab.url));
                    }
                }
            };
        }
        // Fills the pages in front again if they sleep.
        macro_rules! wake_shown {
            () => {
                wake_tab!(active_tab);
                if let Some(other) = split_tab {
                    wake_tab!(other);
                }
            };
        }
        macro_rules! sync {
            () => {
                sync_chrome_ui(
                    &chrome_webview,
                    &tabs,
                    &tab_order,
                    active_tab,
                    split_tab,
                    &data,
                    &downloads,
                    &active_workspace,
                    &dev_logs,
                    &extra_ui,
                    &viewport_preset,
                    blocked_count,
                )
            };
        }
        macro_rules! send {
            ($command:expr) => {
                let _ = proxy.send_event(UserEvent::IpcMessage($command));
            };
        }
        macro_rules! show_login_asks {
            () => {
                let cards = logins.cards(extra_ui.logins());
                let _ = chrome_webview.evaluate_script(&format!("window.onLoginAsks({cards});"));
            };
        }
        // Whether Zivar may help on this page. An AI agent must not get to anything saved.
        // Has a page translated, or once more with another language.
        macro_rules! show_translation {
            ($tab:expr, $translation:expr) => {
                if let Some(tab) = tabs.get_mut(&$tab) {
                    last_translation += 1;
                    let translation = translate::Translation { token: Some(last_translation), ..$translation };
                    run_quietly(&tab.webview, &translate::page_script(last_translation, &translation.to));
                    tab.translation = Some(translation);
                    sync!();
                }
            };
        }
        macro_rules! may_fill {
            ($tab:expr) => {
                !(data.settings.agent_access && $tab.is_open_to_agents())
            };
        }
        // Fills in the login of a page that asks for one, when it is clear which one.
        macro_rules! fill_by_itself {
            ($tab:expr) => {
                if let (Some((site, form)), Some(tab)) = (logins.forms.get(&$tab), tabs.get(&$tab)) {
                    let wanted = data.settings.fill_passwords && *form != fill::FormKind::New && !tab.incognito;
                    let entry = extra_ui.logins().and_then(|entries| fill::only_login(entries, site));
                    if let Some(entry) = entry.filter(|_| wanted && may_fill!(tab)) {
                        let _ = tab.webview.evaluate_script(&fill::login_script(entry, site, true));
                    }
                }
            };
        }
        // Offers to save the login that was typed in this tab.
        macro_rules! offer_login {
            ($tab:expr) => {
                if let Some(ask) = logins.worked($tab) {
                    let is_known = extra_ui.logins().is_some_and(|entries| {
                        fill::change(entries, &ask.host, &ask.username, &ask.password) == fill::Change::Nothing
                    });
                    if !is_known {
                        logins.ask(ask);
                        show_login_asks!();
                    }
                }
            };
        }
        macro_rules! close_fill {
            () => {
                if fill_field.take().is_some() {
                    let _ = chrome_webview.evaluate_script("window.onFill(null);");
                }
            };
        }
        // Shows the list for `fill_field`, or none when there is nothing to put in it.
        macro_rules! show_fill {
            ($by_key:expr) => {
                let shown = fill_field.as_ref().and_then(|field| Some((field, tabs.get(&field.tab)?)));
                let shown = shown.filter(|(field, tab)| {
                    (field.tab == active_tab || split_tab == Some(field.tab)) && may_fill!(tab)
                });
                let card = shown.and_then(|(field, tab)| {
                    let scale = window.scale_factor();
                    let place = tab.webview.bounds().ok()?.position.to_logical::<f64>(scale);
                    field.card(extra_ui.logins(), &data.profiles, (place.x, place.y), tab.zoom)
                });
                match card {
                    Some(card) => {
                        if $by_key {
                            let _ = chrome_webview.focus();
                        }
                        let _ = chrome_webview.evaluate_script(&format!("window.onFill({card}, {});", $by_key));
                    }
                    None => close_fill!(),
                }
            };
        }
        // Does what has waited for the vault.
        macro_rules! after_unlock {
            () => {
                let known: Vec<u32> = logins.asks.iter().filter(|ask| {
                    let change = fill::change(&extra_ui.vault_entries, &ask.host, &ask.username, &ask.password);
                    change == fill::Change::Nothing
                }).map(|ask| ask.id).collect();
                logins.asks.retain(|ask| !known.contains(&ask.id));
                show_login_asks!();
                let waiting: Vec<u32> = logins.forms.keys().copied().collect();
                for id in waiting {
                    fill_by_itself!(id);
                }
            };
        }
        #[cfg(target_os = "windows")]
        if in_front.0 != active_tab {
            in_front = (active_tab, std::time::Instant::now());
        }
        #[cfg(target_os = "windows")]
        macro_rules! answer_push {
            ($reply:expr) => {
                if let Some(reply) = $reply {
                    if let Some(tab) = tabs.get(&reply.0.tab) {
                        push::answer(&tab.webview, &reply);
                    }
                }
            };
        }
        #[cfg(target_os = "windows")]
        macro_rules! deliver_push {
            () => {
                push.deliver(|container| {
                    push_webview(container, &chrome_webview, &tabs, active_tab)
                })
            };
        }
        // Drops the questions of a tab that closed or went to another page.
        #[cfg(target_os = "windows")]
        macro_rules! drop_asks {
            ($tab:expr) => {
                if notification_asks.iter().any(|ask| ask.tab == $tab) {
                    for ask in notification_asks.extract_if(.., |ask| ask.tab == $tab) {
                        push::answer_ask(ask.id, None);
                    }
                    show_notification_asks(&chrome_webview, &notification_asks);
                }
            };
        }
        // Drops a closed tab, on Windows only after its notifications are gone.
        macro_rules! drop_tab {
            ($tab:expr) => {
                let tab = $tab;
                #[cfg(target_os = "windows")]
                {
                    let is_last = !tabs.values().any(|t| t.jar == tab.jar);
                    push.close_tab(&chrome_webview, tab, is_last);
                }
                #[cfg(not(target_os = "windows"))]
                drop(tab);
            };
        }
        // Closes a tab that was taken out of `tabs`. A running download keeps it alive.
        macro_rules! discard_tab {
            ($tab:expr) => {
                let removed = $tab;
                if logins.close(removed.id) {
                    show_login_asks!();
                }
                if fill_field.as_ref().is_some_and(|field| field.tab == removed.id) {
                    close_fill!();
                }
                #[cfg(target_os = "windows")]
                {
                    drop_asks!(removed.id);
                    push.release(&removed.webview);
                }
                let _ = removed.webview.set_visible(false);
                #[cfg(target_os = "windows")]
                let is_needed = downloads::is_offering(removed.id);
                #[cfg(not(target_os = "windows"))]
                let is_needed = false;
                if is_needed || has_active_download(&downloads, removed.id) {
                    downloading_tabs.push(removed);
                } else {
                    drop_tab!(removed);
                }
            };
        }
        #[cfg(target_os = "windows")]
        macro_rules! bring_forward {
            ($tab:expr) => {
                let id = $tab;
                if let Some(tab) = tabs.get(&id) {
                    if tab.workspace != active_workspace {
                        active_workspace = tab.workspace.clone();
                    }
                    send!(IpcCommand::SwitchTab { id });
                    show_window(&window);
                }
            };
        }
        // Makes the other side of split view the one in use. Both pages stay where they are, and
        // so does the focus: the person may be typing in the address bar by now.
        #[cfg(target_os = "windows")]
        macro_rules! follow_split {
            () => {
                if let Some(other) = split_tab.filter(|_| !page_fullscreen) {
                    activate!(other);
                    wake_tab!(other);
                    sync!();
                }
            };
        }
        // Follows both ways into full screen: a page's video, and F11 for the whole window.
        macro_rules! update_fullscreen {
            () => {
                let fullscreen = page_fullscreen || window_fullscreen;
                FULLSCREEN.store(fullscreen, Ordering::Relaxed);
                window.set_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)));
                relayout!();
            };
        }
        // Takes back what AI agents may use once none is left.
        macro_rules! after_agent_left {
            () => {
                if !extra_ui.agents.any_allowed() {
                    for tab in tabs.values_mut() {
                        tab.agent_site = None;
                        tab.rest_from_agent();
                    }
                    relayout!();
                }
                sync!();
            };
        }
        macro_rules! save_downloads {
            () => {
                let is_kept = |d: &&storage::DownloadItem| !d.incognito && d.state != downloads::ASKING;
                data.downloads = downloads.iter().filter(is_kept).cloned().collect();
                storage::save_data(&data);
            };
        }
        // Lets go of closed tabs whose downloads are over.
        macro_rules! drop_downloading_tabs {
            () => {
                #[cfg(target_os = "windows")]
                let is_needed = |id| downloads::is_offering(id) || has_active_download(&downloads, id);
                #[cfg(not(target_os = "windows"))]
                let is_needed = |id| has_active_download(&downloads, id);
                for tab in downloading_tabs.extract_if(.., |tab| !is_needed(tab.id)) {
                    drop_tab!(tab);
                }
            };
        }
        // A link that opens a new tab only to download leaves that tab empty.
        macro_rules! close_empty_tab {
            ($tab:expr) => {
                let id = $tab;
                if tabs.get(&id).is_some_and(|t| !t.has_page && t.opener.is_some()) {
                    send!(IpcCommand::CloseTab { id });
                }
            };
        }
        // Does what the person wants with the sign-ins of the right profile. Reading them takes a
        // moment, so `DownloadEvent::LoggedIn` carries it out.
        macro_rules! with_logins {
            ($jar:expr, $incognito:expr, $urls:expr, $wish:expr) => {
                let (jar, incognito, urls, wish): (Option<String>, bool, Vec<String>, _) = ($jar, $incognito, $urls, $wish);
                #[cfg(target_os = "windows")]
                {
                    let mut inside: Vec<_> = tabs.values().filter(|t| t.jar == jar && t.incognito == incognito).collect();
                    inside.sort_by_key(|t| t.sleeping);
                    let toolbar = (jar.is_none() && !incognito).then_some(&chrome_webview);
                    if let Some(webview) = toolbar.or(inside.first().map(|t| &t.webview)) {
                        let proxy = proxy.clone();
                        downloads::read_logins(webview, &urls, move |logins| {
                            let _ = proxy.send_event(UserEvent::Download(DownloadEvent::LoggedIn(wish, logins)));
                        });
                    } else {
                        let logins = vec![download_engine::Login::default(); urls.len()];
                        let _ = proxy.send_event(UserEvent::Download(DownloadEvent::LoggedIn(wish, logins)));
                    }
                }
                #[cfg(not(target_os = "windows"))]
                {
                    let _ = (jar, incognito);
                    let logins = vec![download_engine::Login::default(); urls.len()];
                    let _ = proxy.send_event(UserEvent::Download(DownloadEvent::LoggedIn(wish, logins)));
                }
            };
        }
        // Looks for the qualities of the video that the person asked for.
        macro_rules! look_for_video {
            () => {
                if let Some(ask) = &mut video_ask {
                    let addresses = ask.asked.addresses();
                    if addresses.is_empty() {
                        ask.show(&chrome_webview, VideoStep::Failed { message: "This page is no website" });
                    } else if video_tools::find().is_some() {
                        ask.stopper = video::Stopper::default();
                        ask.show(&chrome_webview, VideoStep::Looking);
                        if let Some(list) = video::playlist_of(&ask.asked.page).filter(|_| ask.wants_list) {
                            with_logins!(ask.jar.clone(), ask.incognito, vec![list], Wish::Playlist(ask.id));
                            return;
                        }
                        with_logins!(ask.jar.clone(), ask.incognito, addresses, Wish::Video(ask.id));
                    } else if video_tools::can_install() {
                        ask.show(&chrome_webview, VideoStep::Tools { megabytes: video_tools::DOWNLOAD_MB });
                    } else {
                        ask.show(&chrome_webview, VideoStep::Failed { message: "This video needs additional tools. The page About Zivar shows which ones to install" });
                    }
                }
            };
        }
        macro_rules! ask_for_video {
            ($asked:expr, $jar:expr, $incognito:expr) => {
                let (asked, jar, incognito): (video::Asked, Option<String>, bool) = ($asked.tidy(), $jar, $incognito);
                if let Some(earlier) = video_ask.take() {
                    earlier.stopper.stop();
                }
                let id = next_download_id.fetch_add(1, Ordering::Relaxed);
                let src = asked.src.clone();
                let wants_list = video::is_only_playlist(&asked.page);
                let ask = VideoAsk { id, asked, jar, incognito, logins: Vec::new(), found: None, wants_list, list: None, stopper: Default::default() };
                if src.is_empty() {
                    video_ask = Some(ask);
                    look_for_video!();
                } else {
                    // A plain file needs no other programs.
                    ask.show(&chrome_webview, VideoStep::Looking);
                    with_logins!(ask.jar.clone(), ask.incognito, vec![src], Wish::VideoFile(id));
                    video_ask = Some(ask);
                }
            };
        }
        macro_rules! close_video_ask {
            () => {
                if let Some(ask) = video_ask.take() {
                    ask.stopper.stop();
                    let _ = chrome_webview.evaluate_script("window.onVideo(null);");
                }
            };
        }
        macro_rules! resume_download {
            ($item:expr) => {
                let item: &storage::DownloadItem = $item;
                with_logins!(item.jar.clone(), item.incognito, vec![item.url.clone()], Wish::Resume(item.id));
            };
        }
        // Takes finished downloads off the list, and what is left of failed ones off the disk.
        macro_rules! clear_downloads {
            () => {
                downloads.retain(|d| {
                    let stays = downloads::is_unfinished(&d.state);
                    if !stays && d.own {
                        engine.cancel(d.id);
                    }
                    stays
                });
                save_downloads!();
            };
        }
        // Pauses all downloads before Zivar closes. With `goes_on` they start again by themselves
        // the next time.
        macro_rules! rest_downloads {
            ($goes_on:expr) => {
                for item in downloads.iter_mut().filter(|d| d.own && downloads::is_unfinished(&d.state)) {
                    item.goes_on = $goes_on && is_busy(item) || is_undecided(item);
                    if item.state != downloads::ASKING {
                        item.state = downloads::PAUSED.to_string();
                    }
                }
                engine.rest();
                save_downloads!();
            };
        }
        macro_rules! quit {
            () => {
                #[cfg(target_os = "windows")]
                let (goes_on, may_stay) = (restarting, data.settings.downloads.keep_going && !restarting);
                #[cfg(not(target_os = "windows"))]
                let (goes_on, may_stay) = (false, false);
                let stays = |d: &storage::DownloadItem| may_stay && d.own && !d.incognito && is_busy(d) && d.state != downloads::ASKING;
                let is_running = |d: &&storage::DownloadItem| matches!(d.state.as_str(), downloads::ACTIVE | downloads::QUEUED) && !stays(d) && !is_undecided(d);
                if downloads.iter().any(|d| is_running(&d)) && !quit_warning_shown {
                    quit_warning_shown = true;
                    let will_go_on = downloads.iter().filter(is_running).all(|d| d.own && !d.incognito);
                    toast(&chrome_webview, if will_go_on {
                        "Downloads are still running. Close again to pause them and quit."
                    } else {
                        "Some downloads need this window. Close again to stop them and quit."
                    });
                } else {
                    window.set_visible(false);
                    #[cfg(target_os = "windows")]
                    {
                        stays_behind = downloads.iter().any(stays);
                    }
                    if downloads.iter().any(stays) {
                        for item in downloads.iter_mut() {
                            item.goes_on = stays(item) || is_undecided(item);
                            if item.own && downloads::is_unfinished(&item.state) && (item.incognito || item.state == downloads::ASKING) {
                                engine.cancel(item.id);
                            } else if !item.own && downloads::is_unfinished(&item.state) {
                                item.state = downloads::FAILED.to_string();
                            }
                        }
                        downloads.retain(|d| !d.incognito && d.state != downloads::ASKING);
                        save_downloads!();
                    } else {
                        rest_downloads!(goes_on || data.settings.downloads.schedule.on);
                    }
                    if let Some(grab) = &grab {
                        grab.stop.stop();
                    }
                    data.session = session_tabs(&tabs, &tab_order, active_tab, &extra_ui.tab_groups);
                    storage::save_data(&data);
                    #[cfg(target_os = "windows")]
                    {
                        push::hide_notifications(&chrome_webview);
                        for tab in downloading_tabs.drain(..) {
                            drop_tab!(tab);
                        }
                        push.close_all(
                            &chrome_webview,
                            |container| push_webview(container, &chrome_webview, &tabs, active_tab),
                            tabs.values().filter(|t| t.notifying_until.is_some()),
                        );
                        quitting = true;
                        // An update waits until the downloads are over as well.
                        if !stays_behind && !update::finish_after_exit(restarting) && restarting {
                            connection::reopen_after_exit(true);
                        }
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        *control_flow = ControlFlow::Exit;
                    }
                }
            };
        }
        // Lets downloads run or wait, as the schedule says.
        macro_rules! follow_schedule {
            () => {
                let waits = !data.settings.downloads.schedule.is_open(system::local_time());
                if waits != extra_ui.downloads_wait {
                    extra_ui.downloads_wait = waits;
                    engine.set_open(!waits);
                }
            };
        }
        // Tells that a download was added, and when it starts if that is not now.
        macro_rules! tell_added {
            ($what:expr) => {
                if extra_ui.downloads_wait {
                    toast(&chrome_webview, &format!("{} waits until {}", $what, data.settings.downloads.schedule.from));
                } else {
                    toast(&chrome_webview, &format!("Downloading {}", $what));
                }
            };
        }
        // Begins what the person chose for the end of all downloads, once a download is over.
        macro_rules! follow_downloads {
            ($is_over:expr) => {
                let is_busy = downloads.iter().any(is_busy);
                if is_busy && countdown.take().is_some() {
                    let _ = chrome_webview.evaluate_script("window.onAfterDownloads(null);");
                } else if $is_over && !is_busy && countdown.is_none() {
                    match std::mem::take(&mut extra_ui.after_downloads) {
                        system::AfterAll::Nothing => {}
                        system::AfterAll::Quit => {
                            quit_warning_shown = true;
                            quit!();
                        }
                        action => {
                            next_countdown += 1;
                            countdown = Some((next_countdown, action));
                            let (proxy, number) = (proxy.clone(), next_countdown);
                            std::thread::spawn(move || {
                                std::thread::sleep(COUNTDOWN);
                                let _ = proxy.send_event(UserEvent::AfterDownloads(number));
                            });
                            let card = serde_json::json!({ "action": action, "seconds": COUNTDOWN.as_secs() });
                            let _ = chrome_webview.evaluate_script(&format!("window.onAfterDownloads({card});"));
                            if !window.is_focused() {
                                window.request_user_attention(Some(UserAttentionType::Critical));
                            }
                        }
                    }
                }
            };
        }
        macro_rules! run_after_downloads {
            () => {
                if let Some((_, action)) = countdown.take() {
                    let _ = chrome_webview.evaluate_script("window.onAfterDownloads(null);");
                    if action.run().is_err() {
                        toast(&chrome_webview, "Your system did not allow this");
                    } else if action == system::AfterAll::ShutDown {
                        quit_warning_shown = true;
                        quit!();
                    }
                }
            };
        }
        #[cfg(target_os = "windows")]
        macro_rules! background {
            () => {{
                if background.is_none() {
                    let proxy = proxy.clone();
                    background = background::Background::new(move |event| {
                        let _ = proxy.send_event(UserEvent::Background(event));
                    })
                    .ok();
                }
                background.as_mut()
            }};
        }
        #[cfg(target_os = "windows")]
        macro_rules! follow_clipboard {
            () => {
                let listens = data.settings.downloads.clipboard;
                if listens || background.is_some() {
                    if let Some(background) = background!() {
                        background.listen(listens);
                    }
                }
            };
        }

        // Without its window, Zivar has nothing to show and only finishes its downloads.
        #[cfg(target_os = "windows")]
        if is_behind {
            use background::BackgroundEvent;

            let Event::UserEvent(event) = event else { return };
            let mut is_over = false;
            match event {
                UserEvent::Engine(download_engine::Event::Progress { id, received, total, .. }) => {
                    if let Some(item) = downloads.iter_mut().find(|d| d.id == id) {
                        item.received = received;
                        item.total = total.unwrap_or(item.total);
                    }
                }
                UserEvent::Engine(download_engine::Event::Changed(report)) => {
                    let Some(item) = downloads.iter_mut().find(|d| d.id == report.id) else { return };
                    let before = (item.state.clone(), item.needs_confirm);
                    take_report(item, *report);
                    if (item.state.as_str(), item.needs_confirm) == (before.0.as_str(), before.1) {
                        return;
                    }
                    let news = match item.state.as_str() {
                        downloads::DONE => "Downloaded",
                        _ if item.needs_confirm => "Open Zivar to keep or discard this file",
                        downloads::FAILED => "Download failed",
                        _ => "",
                    };
                    is_over = !news.is_empty();
                    if is_over && data.settings.downloads.notify && data.settings.notifications_enabled {
                        notify(lang::say(news), item.filename.clone());
                    }
                    save_downloads!();
                }
                UserEvent::MemoryTick => {
                    follow_schedule!();
                }
                UserEvent::AfterDownloads(number) => {
                    if let Some((_, action)) = countdown.take_if(|(running, _)| *running == number) {
                        let _ = action.run();
                    }
                }
                UserEvent::Background(BackgroundEvent::MessageClicked) => countdown = None,
                UserEvent::Background(BackgroundEvent::Open) => {
                    rest_downloads!(true);
                    if !update::finish_after_exit(true) {
                        connection::reopen_after_exit(false);
                    }
                    background = None;
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                UserEvent::Background(event @ (BackgroundEvent::HandOver | BackgroundEvent::Quit)) => {
                    rest_downloads!(event == BackgroundEvent::HandOver);
                    if event == BackgroundEvent::Quit {
                        update::finish_after_exit(false);
                    }
                    background = None;
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                _ => return,
            }
            let is_busy = downloads.iter().any(is_busy);
            if is_over && !is_busy && countdown.is_none() {
                let action = std::mem::take(&mut extra_ui.after_downloads);
                let text = match action {
                    system::AfterAll::Sleep => "The computer goes to sleep in a minute. Click here to stop that.",
                    system::AfterAll::ShutDown => "The computer shuts down in a minute. Click here to stop that.",
                    system::AfterAll::Nothing | system::AfterAll::Quit => "",
                };
                if !text.is_empty() {
                    next_countdown += 1;
                    countdown = Some((next_countdown, action));
                    let (proxy, number) = (proxy.clone(), next_countdown);
                    std::thread::spawn(move || {
                        std::thread::sleep(COUNTDOWN);
                        let _ = proxy.send_event(UserEvent::AfterDownloads(number));
                    });
                    if let Some(background) = &background {
                        background.say(&lang::say("All downloads are over"), &lang::say(text));
                    }
                }
            }
            if !is_busy && countdown.is_none() {
                // The last message still has to get to the screen.
                std::thread::sleep(std::time::Duration::from_secs(2));
                rest_downloads!(true);
                update::finish_after_exit(false);
                background = None;
                *control_flow = ControlFlow::Exit;
            } else if let Some(background) = &background {
                let waits = extra_ui.downloads_wait.then_some(data.settings.downloads.schedule.from.as_str());
                background.set_tip(&background_tip(&downloads, waits));
            }
            return;
        }

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                quit!();
            }
            Event::WindowEvent {
                event: WindowEvent::Resized(_),
                ..
            } => {
                apply_layout(
                    &window,
                    &chrome_webview,
                    &tabs,
                    &tab_order,
                    active_tab,
                    split_tab,
                    &data.settings,
                    chrome_height,
                    &viewport_preset,
                );
                sync_window_state(&window, &chrome_webview);
            }
            Event::UserEvent(user_event) => match user_event {
                UserEvent::TitleChanged(id, title) => {
                    if let Some(tab) = tabs.get_mut(&id) {
                        if !tab.sleeping && !tab.crashed && !tab.is_own_page() {
                            tab.title = if title.is_empty() {
                                tab.url.clone()
                            } else {
                                title
                            };
                            if !tab.incognito
                                && storage::set_history_title(&mut data, &tab.url, &tab.title)
                            {
                                storage::save_data(&data);
                            }
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                }
                UserEvent::UrlChanged { id, url, same_page } => {
                    let crash_page = error_page::is_crash_page(&url);
                    let url = public_url(url);
                    if let Some(tab) = tabs.get_mut(&id) {
                        tab.crashed = crash_page;
                        // A sleeping tab shows about:blank but keeps its own address.
                        let real = !crash_page && (url != "about:blank" || !tab.has_page);
                        if !tab.sleeping && real {
                            tab.has_page = true;
                            tab.url = url.clone();
                            if let Some(title) = pages::title(&url) {
                                tab.title = title.to_string();
                                tab.loading = false;
                            }
                            if !tab.incognito {
                                let title =
                                    if same_page { tab.title.clone() } else { String::new() };
                                storage::record_history(&mut data, title, url);
                                storage::save_data(&data);
                            }
                            // Going back can lead a side of split view to a page of Zivar.
                            if tab.is_own_page() && split_tab.is_some() {
                                unsplit!(id);
                                relayout!();
                            }
                        }
                        sync!();
                    }
                }
                UserEvent::PageLoading(id, loading) => {
                    if loading {
                        if let Some(tab) = tabs.get_mut(&id) {
                            tab.language.clear();
                            if let Some(translation) = &mut tab.translation {
                                translation.token = None;
                            }
                        }
                        logins.leaves(id);
                        if fill_field.as_ref().is_some_and(|field| field.tab == id) {
                            close_fill!();
                        }
                    } else if logins.waits(id) {
                        let later = proxy.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(fill::SETTLES_IN);
                            let _ = later.send_event(UserEvent::LoginSettled(id));
                        });
                    }
                    #[cfg(target_os = "windows")]
                    if loading {
                        drop_asks!(id);
                    } else if let Some(tab) = tabs.get(&id) {
                        if let Some(jar) = &tab.jar {
                            notification_pages.learn_container(&tab.webview, jar);
                            deliver_push!();
                        }
                    }
                    #[cfg(target_os = "windows")]
                    if loading && network_monitor.as_ref().is_some_and(|m| m.tab == id) {
                        let url = tabs.get(&id).and_then(|t| t.webview.url().ok());
                        if let Ok(url) = serde_json::to_string(&url.unwrap_or_default()) {
                            let _ = chrome_webview
                                .evaluate_script(&format!("window.onNetworkPageChanged({id},{url});"));
                        }
                    }
                    blocked_count += adblock::take_blocked_requests();
                    if let Some(tab) = tabs.get_mut(&id) {
                        tab.loading = loading && !tab.sleeping && !tab.is_own_page();
                        if loading {
                            tab.error_page = false;
                            // A reload that overtakes the crash page brings the page back without
                            // a change of address, so `UrlChanged` alone would miss it.
                            tab.crashed =
                                tab.webview.url().is_ok_and(|url| error_page::is_crash_page(&url));
                        } else if tab.error_page || tab.crashed {
                            // The tab may have been made before the theme was changed.
                            let script = own_page_settings_script(&data.settings);
                            let _ = tab.webview.evaluate_script(&script);
                        }
                        if !loading && !tab.sleeping && !tab.crashed {
                            // An address that turned out to be a download leaves the page as it was.
                            if let Ok(url) = tab.webview.url().map(public_url) {
                                if !url.is_empty() && url != "about:blank" {
                                    tab.url = url;
                                }
                            }
                            if tab.title == "Loading..." {
                                tab.title.clone_from(&tab.url);
                            }
                            if !tab.error_page {
                                inject_matching_userscripts(tab, &data.userscripts);
                            }
                            // WebView2 counts every script run from here as a click by the person,
                            // which lets pop-ups through, so only send settings that are in use.
                            if !data.mock_rules.is_empty() || extra_ui.net_throttle != "online" {
                                sync_net_config(
                                    &tab.webview,
                                    &data.mock_rules,
                                    &extra_ui.net_throttle,
                                );
                            }
                            if data.settings.virtual_passkey_enabled {
                                sync_passkey_config(&tab.webview, true, &data.passkeys);
                            }
                            if tab.muted {
                                apply_tab_mute(&tab.webview, true);
                            }
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                }
                UserEvent::DevLog(tab_id, kind, message) => {
                    dev_logs.insert(0, DevLogEntry { tab_id, kind, message });
                    if dev_logs.len() > 80 {
                        dev_logs.truncate(80);
                    }
                    sync_chrome_ui(
                        &chrome_webview,
                        &tabs,
                        &tab_order,
                        active_tab,
                        split_tab,
                        &data,
                        &downloads,
                        &active_workspace,
                        &dev_logs,
                        &extra_ui,
                        &viewport_preset,
                        blocked_count,
                    );
                }
                UserEvent::ApiClient(message) => {
                    let script = format!("if(window.onApiClient) window.onApiClient({message});");
                    let _ = chrome_webview.evaluate_script(&script);
                }
                UserEvent::DnsChecked(dns, answer) => {
                    if answer.is_ok() {
                        data.settings.connection.dns = dns;
                        storage::save_data(&data);
                        sync!();
                    }
                    report_connection(&chrome_webview, "dns", answer);
                }
                UserEvent::Update(state) => {
                    if let Ok(json) = serde_json::to_string(&state) {
                        let script = format!("if(window.onUpdateState) window.onUpdateState({json});");
                        let _ = chrome_webview.evaluate_script(&script);
                    }
                }
                UserEvent::SiteStorage(ls, cookies) => {
                    extra_ui.site_local_storage = ls;
                    extra_ui.site_cookies = cookies;
                    sync_chrome_ui(
                        &chrome_webview,
                        &tabs,
                        &tab_order,
                        active_tab,
                        split_tab,
                        &data,
                        &downloads,
                        &active_workspace,
                        &dev_logs,
                        &extra_ui,
                        &viewport_preset,
                        blocked_count,
                    );
                }
                UserEvent::MarkdownExport(title, markdown) => {
                    let safe: String = title
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
                        .collect::<String>()
                        .trim_matches('-')
                        .chars()
                        .take(40)
                        .collect();
                    let stem = if safe.is_empty() { "zivar-clip" } else { &safe };
                    let out_path = storage::downloads_dir()
                        .join(format!("{stem}-{}.md", storage::now_secs()));
                    let msg = match std::fs::write(&out_path, markdown) {
                        Ok(()) => format!("Saved Markdown: {}", out_path.to_string_lossy()),
                        Err(e) => format!("Markdown export failed: {e}"),
                    };
                    if let Ok(msg_json) = serde_json::to_string(&msg) {
                        let _ = chrome_webview.evaluate_script(&format!(
                            "if(window.onToast) window.onToast({msg_json});"
                        ));
                    }
                }
                UserEvent::WebNotification(title, body) => {
                    if data.settings.notifications_enabled {
                        let summary = if body.is_empty() {
                            format!("Notification: {title}")
                        } else {
                            format!("{title} — {body}")
                        };
                        if let Ok(msg_json) = serde_json::to_string(&summary) {
                            let _ = chrome_webview.evaluate_script(&format!(
                                "if(window.onToast) window.onToast({msg_json});"
                            ));
                        }
                        notify(title, body);
                    }
                }
                UserEvent::AudioSpectrum(tab_id, bins) => {
                    extra_ui.last_media_tab_id = Some(tab_id);
                    if let Ok(bins_json) = serde_json::to_string(&bins) {
                        let _ = chrome_webview.evaluate_script(&format!(
                            "if(window.onAudioSpectrum) window.onAudioSpectrum({bins_json});"
                        ));
                    }
                }
                UserEvent::PasskeyCreated(mut rec) => {
                    rec.id = next_passkey_id;
                    next_passkey_id += 1;
                    let summary = format!("Passkey saved for {} ({})", rec.rp_id, rec.user_name);
                    data.passkeys.insert(0, rec);
                    storage::save_data(&data);
                    for tab in tabs.values() {
                        if !tab.sleeping {
                            sync_passkey_config(
                                &tab.webview,
                                data.settings.virtual_passkey_enabled,
                                &data.passkeys,
                            );
                        }
                    }
                    sync_chrome_ui(
                        &chrome_webview,
                        &tabs,
                        &tab_order,
                        active_tab,
                        split_tab,
                        &data,
                        &downloads,
                        &active_workspace,
                        &dev_logs,
                        &extra_ui,
                        &viewport_preset,
                        blocked_count,
                    );
                    if let Ok(msg_json) = serde_json::to_string(&summary) {
                        let _ = chrome_webview.evaluate_script(&format!(
                            "if(window.onToast) window.onToast({msg_json});"
                        ));
                    }
                }
                UserEvent::PasskeyUsed(cred_id) => {
                    if let Some(pk) = data.passkeys.iter_mut().find(|p| p.credential_id == cred_id) {
                        pk.sign_count += 1;
                        let msg = format!("Authenticated with Passkey: {} ({})", pk.rp_id, pk.user_name);
                        storage::save_data(&data);
                        if let Ok(msg_json) = serde_json::to_string(&msg) {
                            let _ = chrome_webview.evaluate_script(&format!(
                                "if(window.onToast) window.onToast({msg_json});"
                            ));
                        }
                    }
                    sync_chrome_ui(
                        &chrome_webview,
                        &tabs,
                        &tab_order,
                        active_tab,
                        split_tab,
                        &data,
                        &downloads,
                        &active_workspace,
                        &dev_logs,
                        &extra_ui,
                        &viewport_preset,
                        blocked_count,
                    );
                }
                UserEvent::ScreenshotDone(msg) => {
                    if let Ok(msg_json) = serde_json::to_string(&msg) {
                        let script = format!("if(window.onToast) window.onToast({msg_json});");
                        let _ = chrome_webview.evaluate_script(&script);
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::ErrorPageShown(id) => {
                    if let Some(tab) = tabs.get_mut(&id) {
                        tab.error_page = true;
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::PageCrashed(id) => {
                    if let Some(tab) = tabs.get_mut(&id) {
                        // When the crash page itself cannot run, trying again would never end.
                        if !tab.sleeping && !tab.crashed {
                            tab.crashed = true;
                            tab.audible = false;
                            if tab.title == "Loading..." {
                                tab.title.clone_from(&tab.url);
                            }
                            let _ = tab.webview.load_url(&loadable_url(&error_page::crash_url(&tab.url)));
                        }
                    }
                }
                UserEvent::AdBlocked => {
                    blocked_count += 1;
                    sync_chrome_ui(
                        &chrome_webview,
                        &tabs,
                        &tab_order,
                        active_tab,
                        split_tab,
                        &data,
                        &downloads,
                        &active_workspace,
                        &dev_logs,
                        &extra_ui,
                        &viewport_preset,
                        blocked_count,
                    );
                }
                UserEvent::Download(event) => match event {
                    DownloadEvent::Started { id, tab_id, filename, url, path, total } => {
                        quit_warning_shown = false;
                        let tab = tabs.get(&tab_id).or(downloading_tabs.iter().find(|t| t.id == tab_id));
                        downloads.insert(
                            0,
                            storage::DownloadItem {
                                id,
                                kind: download_rules::kind_of(&filename).to_string(),
                                filename,
                                url,
                                path,
                                state: downloads::ACTIVE.to_string(),
                                total: total.unwrap_or(0),
                                page: tab.map(|t| t.url.clone()).unwrap_or_default(),
                                jar: tab.and_then(|t| t.jar.clone()),
                                added: storage::now_secs(),
                                tab_id,
                                incognito: tab.is_some_and(|t| t.incognito),
                                ..Default::default()
                            },
                        );
                        trim_downloads(&mut downloads);
                        close_empty_tab!(tab_id);
                        sync!();
                        toast(&chrome_webview, &format!("Downloading {}", downloads[0].filename));
                    }
                    DownloadEvent::Progress { id, received } => {
                        if let Some(item) = downloads.iter_mut().find(|d| d.id == id) {
                            item.received = received;
                            // Only the numbers change, so the whole interface is not sent again.
                            let _ = chrome_webview.evaluate_script(&format!(
                                "if(window.onDownloadProgress) window.onDownloadProgress({id},{received},0,0);"
                            ));
                        }
                    }
                    DownloadEvent::NeedsConfirm { id } => {
                        if let Some(item) = downloads.iter_mut().find(|d| d.id == id) {
                            item.needs_confirm = true;
                            sync!();
                            send!(IpcCommand::OpenPage { page: "downloads".to_string() });
                        }
                    }
                    DownloadEvent::Finished { id, state } => {
                        if let Some(item) = downloads.iter_mut().find(|d| d.id == id) {
                            item.needs_confirm = false;
                            item.state = state.to_string();
                            if state == downloads::DONE {
                                if let Ok(file) = std::fs::metadata(&item.path) {
                                    item.received = file.len();
                                    item.total = file.len();
                                }
                                toast(&chrome_webview, &format!("Downloaded {}", item.filename));
                            } else if state == downloads::FAILED {
                                toast(
                                    &chrome_webview,
                                    &format!("Download failed: {}", item.filename),
                                );
                            }
                        }
                        save_downloads!();
                        drop_downloading_tabs!();
                        follow_downloads!(matches!(state, downloads::DONE | downloads::FAILED));
                        sync!();
                    }
                    DownloadEvent::Offered(offer) => {
                        let earlier = engine.with_address(&offer.url);
                        if let Some(id) = earlier.or_else(|| engine.awaiting(offer.total)) {
                            #[cfg(target_os = "windows")]
                            downloads::decide(offer.id, true);
                            close_empty_tab!(offer.tab_id);
                            let state = downloads.iter().find(|d| d.id == id).map(|d| d.state.as_str());
                            if earlier.is_none() {
                                engine.change_address(id, &offer.url, offer.login);
                                toast(&chrome_webview, "Going on with the new link");
                            } else if matches!(state, Some(downloads::PAUSED | downloads::FAILED)) {
                                engine.resume(id, offer.login);
                                toast(&chrome_webview, "Going on with the earlier download of this file");
                            } else if state != Some(downloads::ASKING) {
                                toast(&chrome_webview, "This file is already downloading");
                            }
                            drop_downloading_tabs!();
                        } else {
                            let proxy = proxy.clone();
                            engine.look_up(offer.url.clone(), offer.page.clone(), offer.login.clone(), move |found| {
                                let _ = proxy.send_event(UserEvent::Download(DownloadEvent::LookedUp(offer, found)));
                            });
                        }
                    }
                    DownloadEvent::LookedUp(offer, found) => {
                        // A link that works only once, or a form, gives something else the second
                        // time. WebView2 then finishes what it has already begun.
                        let found = found.ok().filter(|found| found.total.unwrap_or(0) == offer.total);
                        #[cfg(target_os = "windows")]
                        downloads::decide(offer.id, found.is_some());
                        if let Some(found) = found {
                            let offer = *offer;
                            quit_warning_shown = false;
                            let ask = data.settings.downloads.ask || offer.must_ask;
                            let tab = tabs.get(&offer.tab_id).or(downloading_tabs.iter().find(|t| t.id == offer.tab_id));
                            let (jar, incognito) = offer.owner.clone().unwrap_or_else(|| {
                                (tab.and_then(|t| t.jar.clone()), tab.is_some_and(|t| t.incognito))
                            });
                            let item = storage::DownloadItem {
                                id: offer.id,
                                kind: download_rules::kind_of(&offer.filename).to_string(),
                                filename: offer.filename.clone(),
                                url: offer.url.clone(),
                                state: if ask { downloads::ASKING } else { downloads::QUEUED }.to_string(),
                                total: offer.total,
                                page: offer.page.clone(),
                                jar: jar.clone(),
                                own: true,
                                harmful: downloads::can_harm(std::path::Path::new(&offer.filename)),
                                resumable: found.resumable,
                                added: storage::now_secs(),
                                incognito,
                                ..Default::default()
                            };
                            let new = download_engine::New {
                                url: offer.url,
                                page: offer.page,
                                name: Some(offer.filename),
                                dir: storage::downloads_dir(),
                                private: item.incognito,
                                total: found.total,
                                resumable: found.resumable,
                                video: None,
                                folder: String::new(),
                            };
                            if !ask {
                                tell_added!(item.filename);
                            } else if !window.is_focused() {
                                window.request_user_attention(Some(UserAttentionType::Informational));
                            }
                            downloads.insert(0, item);
                            trim_downloads(&mut downloads);
                            let begin = if ask { download_engine::Begin::Ask } else { download_engine::Begin::Now };
                            engine.add(offer.id, new, offer.login, begin);
                            close_empty_tab!(offer.tab_id);
                            sync!();
                        }
                        drop_downloading_tabs!();
                    }
                    DownloadEvent::LoggedIn(wish, mut logins) => {
                        for login in &mut logins {
                            if !data.settings.user_agent.is_empty() {
                                login.user_agent.clone_from(&data.settings.user_agent);
                            } else if login.user_agent.is_empty() {
                                login.user_agent = download_engine::USER_AGENT.to_string();
                            }
                        }
                        match wish {
                            Wish::Resume(id) => engine.resume(id, logins.pop().unwrap_or_default()),
                            Wish::ChangeAddress(id, url) => {
                                engine.change_address(id, &url, logins.pop().unwrap_or_default());
                            }
                            Wish::Video(id) => {
                                if let Some(ask) = video_ask.as_mut().filter(|ask| ask.id == id)
                                    && let Some(tools) = video_tools::find()
                                {
                                    ask.logins = logins;
                                    let (asked, logins, private) = (ask.asked.clone(), ask.logins.clone(), ask.incognito);
                                    let (stopper, proxy) = (ask.stopper.clone(), proxy.clone());
                                    std::thread::spawn(move || {
                                        let found = video::look_up(&tools, &asked, &logins, private, &stopper);
                                        let _ = proxy.send_event(UserEvent::VideoFound { ask: id, found });
                                        // Ready for the next video, so that nobody has to wait for it.
                                        video_tools::renew(false);
                                    });
                                }
                            }
                            Wish::VideoFile(id) => {
                                if let Some(ask) = video_ask.as_ref().filter(|ask| ask.id == id) {
                                    let (proxy, login) = (proxy.clone(), logins.pop().unwrap_or_default());
                                    engine.look_up(ask.asked.src.clone(), ask.asked.page.clone(), login.clone(), move |found| {
                                        let _ = proxy.send_event(UserEvent::VideoFile { ask: id, login, found });
                                    });
                                }
                            }
                            Wish::Add { links, jar, incognito, now } => {
                                quit_warning_shown = false;
                                let mut added = Vec::new();
                                for ((url, page), login) in links.into_iter().zip(logins) {
                                    if engine.with_address(&url).is_some() {
                                        continue;
                                    }
                                    let id = next_download_id.fetch_add(1, Ordering::Relaxed);
                                    let filename = download_rules::name_from_url(&url);
                                    downloads.insert(0, storage::DownloadItem {
                                        id,
                                        kind: download_rules::kind_of(&filename).to_string(),
                                        filename,
                                        url: url.clone(),
                                        state: if now { downloads::QUEUED } else { downloads::PAUSED }.to_string(),
                                        page: page.clone(),
                                        jar: jar.clone(),
                                        own: true,
                                        added: storage::now_secs(),
                                        incognito,
                                        ..Default::default()
                                    });
                                    let new = download_engine::New {
                                        url,
                                        page,
                                        name: None,
                                        dir: storage::downloads_dir(),
                                        private: incognito,
                                        total: None,
                                        resumable: false,
                                        video: None,
                                        folder: String::new(),
                                    };
                                    added.push((id, new, login));
                                }
                                if added.is_empty() {
                                    toast(&chrome_webview, "Already in the list");
                                } else if now && extra_ui.downloads_wait {
                                    tell_added!(if added.len() == 1 { downloads[0].filename.clone() } else { format!("{} files: the download", added.len()) });
                                }
                                for (id, new, login) in added {
                                    let begin = if now { download_engine::Begin::Now } else { download_engine::Begin::Later };
                                    engine.add(id, new, login, begin);
                                }
                                trim_downloads(&mut downloads);
                                extra_ui.download_queue = engine.queue();
                                save_downloads!();
                                sync!();
                            }
                            Wish::Playlist(id) => {
                                if let Some(ask) = video_ask.as_mut().filter(|ask| ask.id == id)
                                    && let (Some(tools), Some(address)) = (video_tools::find(), video::playlist_of(&ask.asked.page))
                                {
                                    ask.logins = logins;
                                    let (login, private) = (ask.logins.first().cloned().unwrap_or_default(), ask.incognito);
                                    let (stopper, proxy) = (ask.stopper.clone(), proxy.clone());
                                    std::thread::spawn(move || {
                                        let found = video::look_up_playlist(&tools, &address, &login, private, &stopper);
                                        let _ = proxy.send_event(UserEvent::PlaylistFound { ask: id, found });
                                    });
                                }
                            }
                            Wish::Copied { url, jar } => {
                                let (proxy, login) = (proxy.clone(), logins.pop().unwrap_or_default());
                                let id = next_download_id.fetch_add(1, Ordering::Relaxed);
                                engine.look_up(url.clone(), String::new(), login.clone(), move |found| {
                                    // A page about the file is not the file.
                                    let Some(found) = found.ok().filter(|found| !found.mime.starts_with("text/html")) else { return };
                                    let offer = downloads::Offer {
                                        id,
                                        tab_id: 0,
                                        filename: found.file_name(),
                                        url,
                                        page: String::new(),
                                        total: found.total.unwrap_or(0),
                                        login,
                                        owner: Some((jar, false)),
                                        must_ask: true,
                                    };
                                    let _ = proxy.send_event(UserEvent::Download(DownloadEvent::LookedUp(Box::new(offer), Ok(found))));
                                });
                            }
                            Wish::Grab(id, order) => {
                                if let Some(grab) = grab.as_ref().filter(|grab| grab.id == id) {
                                    let (stop, proxy) = (grab.stop.clone(), proxy.clone());
                                    let mut reader = download_engine::PageReader::new(logins.pop().unwrap_or_default());
                                    reader.stop = stop.clone();
                                    std::thread::spawn(move || {
                                        let result = grabber::grab(&reader, &order, |step| {
                                            proxy.send_event(UserEvent::GrabStep(id, step)).is_ok() && !stop.is_stopped()
                                        });
                                        let _ = proxy.send_event(UserEvent::GrabDone(id, result));
                                    });
                                }
                            }
                        }
                    }
                },
                UserEvent::GrabStep(id, step) => {
                    if let Some(grab) = grab.as_mut().filter(|grab| grab.id == id) {
                        if let Ok(json) = serde_json::to_string(&step) {
                            let _ = chrome_webview.evaluate_script(&format!("window.onGrabStep({json});"));
                        }
                        grab.links.extend(step.links);
                    }
                }
                UserEvent::GrabDone(id, result) => {
                    if grab.as_ref().is_some_and(|grab| grab.id == id) {
                        let problem = serde_json::json!(result.err());
                        let _ = chrome_webview.evaluate_script(&format!("window.onGrabDone({problem});"));
                    }
                }
                UserEvent::GoOnWithDownloads => {
                    follow_schedule!();
                    #[cfg(target_os = "windows")]
                    follow_clipboard!();
                    // The oldest goes first, as it did before.
                    for item in downloads.iter_mut().rev() {
                        if std::mem::take(&mut item.goes_on) && item.own && item.state == downloads::PAUSED {
                            resume_download!(item);
                        }
                    }
                }
                UserEvent::AfterDownloads(number) => {
                    if countdown.is_some_and(|(running, _)| running == number) {
                        run_after_downloads!();
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::Background(event) => {
                    let background::BackgroundEvent::Copied(text) = event else { return };
                    let link = text.trim();
                    let is_link = Url::parse(link).is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host());
                    let is_known = link == last_copied || downloads.iter().any(|d| d.url == link) || tabs.values().any(|t| t.url == link);
                    if !is_link || link.contains(char::is_whitespace) || is_known || quitting {
                        return;
                    }
                    last_copied = link.to_string();
                    let (url, jar) = (last_copied.clone(), data.jar(None, &active_workspace));
                    if video::is_video_page(&url) {
                        ask_for_video!(video::Asked { page: url, ..Default::default() }, jar, false);
                        if !window.is_focused() {
                            window.request_user_attention(Some(UserAttentionType::Informational));
                        }
                    } else if data.settings.downloads.has_type(&download_rules::name_from_url(&url)) {
                        with_logins!(jar.clone(), false, vec![url.clone()], Wish::Copied { url, jar });
                    }
                }
                UserEvent::Fill { tab: id, address, event } => {
                    use fill::PageEvent;
                    let Some(tab) = tabs.get(&id) else { return };
                    let Some(site) = fill::Site::of(&address).filter(|_| may_fill!(tab)) else { return };
                    match event {
                        PageEvent::Form { form } => {
                            if logins.form(id, site, form) {
                                show_login_asks!();
                            }
                            fill_by_itself!(id);
                        }
                        PageEvent::Typed { form, username, password } => {
                            let is_wanted = data.settings.offer_passwords && !tab.incognito;
                            if is_wanted && !fill::is_skipped(&data.never_save, &site.host) {
                                logins.typed(id, site, form, &username, &password);
                            }
                        }
                        PageEvent::Done => {
                            offer_login!(id);
                        }
                        PageEvent::Field { x, y, width, height, kinds, by_key } => {
                            fill_field = Some(fill::Field { tab: id, site, kinds, area: [x, y, width, height] });
                            show_fill!(by_key);
                        }
                        PageEvent::Left => {
                            if fill_field.as_ref().is_some_and(|field| field.tab == id) {
                                close_fill!();
                            }
                        }
                    }
                }
                UserEvent::LoginSettled(id) => {
                    if logins.waits(id) {
                        offer_login!(id);
                    }
                }
                UserEvent::VideoAsked(tab, asked) => {
                    if let Some(tab) = tabs.get(&tab) {
                        ask_for_video!(asked, tab.jar.clone(), tab.incognito);
                    }
                }
                UserEvent::VideoFile { ask: id, login, found } => {
                    if let Some(ask) = video_ask.as_mut().filter(|ask| ask.id == id) {
                        let is_file = |found: &download_engine::Found| {
                            ["video/", "audio/", "application/octet-stream", "binary/octet-stream"].iter().any(|kind| found.mime.starts_with(kind))
                        };
                        match found {
                            Ok(found) if is_file(&found) => {
                                let url = std::mem::take(&mut ask.asked.src);
                                if engine.with_address(&url).is_some() {
                                    toast(&chrome_webview, "This video is already in the list of downloads");
                                } else {
                                    let offer = downloads::Offer {
                                        id,
                                        tab_id: 0,
                                        filename: video::Asked { src: url.clone(), ..ask.asked.clone() }.file_name(&found.mime),
                                        url,
                                        page: ask.asked.page.clone(),
                                        total: found.total.unwrap_or(0),
                                        login,
                                        owner: Some((ask.jar.clone(), ask.incognito)),
                                        must_ask: false,
                                    };
                                    let _ = proxy.send_event(UserEvent::Download(DownloadEvent::LookedUp(Box::new(offer), Ok(found))));
                                }
                                close_video_ask!();
                            }
                            _ => {
                                // It may still be found in another way.
                                ask.asked.src.clear();
                                look_for_video!();
                            }
                        }
                    }
                }
                UserEvent::VideoFound { ask: id, found } => {
                    if let Some(ask) = video_ask.as_mut().filter(|ask| ask.id == id && !ask.stopper.is_stopped()) {
                        match found {
                            Ok(found) => {
                                ask.found = Some(found);
                                let Some(found) = &ask.found else { return };
                                ask.show(&chrome_webview, VideoStep::Choose {
                                    name: &found.title,
                                    choices: &found.choices,
                                    subtitles: &found.subtitles,
                                    in_playlist: video::playlist_of(&ask.asked.page).is_some(),
                                });
                            }
                            Err(message) => ask.show(&chrome_webview, VideoStep::Failed { message: &message }),
                        }
                    }
                }
                UserEvent::PlaylistFound { ask: id, found } => {
                    if let Some(ask) = video_ask.as_mut().filter(|ask| ask.id == id && !ask.stopper.is_stopped()) {
                        match found {
                            Ok(list) => {
                                ask.show(&chrome_webview, VideoStep::List { name: &list.title, videos: &list.videos, choices: &video::usual_choices() });
                                ask.list = Some(list);
                            }
                            Err(message) => ask.show(&chrome_webview, VideoStep::Failed { message: &message }),
                        }
                    }
                }
                UserEvent::PageLanguage(id, language) => {
                    let Some(tab) = tabs.get_mut(&id) else { return };
                    if is_instant(&tab.url) || tab.sleeping || tab.error_page || tab.crashed {
                        return;
                    }
                    tab.language = language;
                    // Whoever reads one page of a website in another language reads the next one so too.
                    match tab.translation.take().filter(|t| t.from == tab.language) {
                        Some(translation) => show_translation!(id, translation),
                        None => sync!(),
                    }
                }
                UserEvent::Translate { tab: id, token, batch, lines } => {
                    let translation = tabs.get(&id).and_then(|tab| tab.translation.as_ref());
                    if let Some(translation) = translation.filter(|t| t.token == Some(token)) {
                        let job = serde_json::json!({
                            "tab": id, "token": token, "batch": batch, "models": translation.models, "lines": lines,
                        });
                        let _ = chrome_webview.evaluate_script(&format!("window.onTranslate?.({job});"));
                    }
                }
                UserEvent::LanguageProgress { tab, from, to, percent } => {
                    show_translate_step(&chrome_webview, serde_json::json!({
                        "tab": tab, "step": "installing", "from": from, "to": to, "percent": percent,
                    }));
                }
                UserEvent::LanguageReady { tab: id, address, from, to, result } => {
                    language_download = false;
                    tell_languages(&chrome_webview, None);
                    if let Err(message) = result {
                        show_translate_step(&chrome_webview, serde_json::json!({
                            "tab": id, "step": "failed", "from": from, "to": to, "message": message, "agreed": true,
                        }));
                        return;
                    }
                    show_translate_step(&chrome_webview, serde_json::Value::Null);
                    if tabs.get(&id).is_some_and(|tab| tab.url == address) {
                        send!(IpcCommand::TranslatePage { id, from, to, download: false });
                    } else {
                        toast(&chrome_webview, "The language is ready");
                    }
                }
                UserEvent::LanguagesRemoved(result) => tell_languages(&chrome_webview, result.err()),
                UserEvent::ToolsRemoved(result) => {
                    tell_tools(&chrome_webview, None, result.err());
                }
                UserEvent::VideoToolsProgress { ask: id, percent } => {
                    tell_tools(&chrome_webview, Some(percent), None);
                    if let Some(ask) = video_ask.as_ref().filter(|ask| ask.id == id) {
                        ask.show(&chrome_webview, VideoStep::Installing { percent });
                    }
                }
                UserEvent::VideoToolsReady { ask: id, result } => {
                    tell_tools(&chrome_webview, None, result.as_ref().err().cloned());
                    if let Some(ask) = video_ask.as_ref().filter(|ask| ask.id == id) {
                        match result {
                            Ok(()) => {
                                look_for_video!();
                            }
                            Err(message) => ask.show(&chrome_webview, VideoStep::Failed { message: &message }),
                        }
                    }
                }
                UserEvent::Engine(event) => match event {
                    download_engine::Event::Progress { id, received, total, speed, connections, networks } => {
                        if let Some(item) = downloads.iter_mut().find(|d| d.id == id) {
                            item.received = received;
                            item.total = total.unwrap_or(item.total);
                            let total = item.total;
                            let networks = serde_json::to_string(&*networks).unwrap_or_default();
                            let _ = chrome_webview.evaluate_script(&format!(
                                "if(window.onDownloadProgress) window.onDownloadProgress({id},{received},{speed},{connections},{total},{networks});"
                            ));
                        }
                    }
                    download_engine::Event::Changed(report) => {
                        let queue = engine.queue();
                        let queue_changed = queue != extra_ui.download_queue;
                        extra_ui.download_queue = queue;
                        // Removed downloads report once more that they are canceled.
                        if let Some(item) = downloads.iter_mut().find(|d| d.id == report.id) {
                            let before = item.clone();
                            take_report(item, *report);
                            let after = item.clone();
                            if after.state == downloads::CANCELED && before.state == downloads::ASKING {
                                downloads.retain(|d| d.id != after.id);
                            }
                            if after.needs_confirm && !before.needs_confirm {
                                send!(IpcCommand::OpenPage { page: "downloads".to_string() });
                                follow_downloads!(true);
                            }
                            if after.state != before.state {
                                let news = match after.state.as_str() {
                                    downloads::DONE => "Downloaded",
                                    downloads::FAILED => "Download failed:",
                                    _ => "",
                                };
                                if !news.is_empty() {
                                    if !window.is_focused() && data.settings.downloads.notify && !after.incognito {
                                        let title = lang::say(news.trim_end_matches(':'));
                                        let _ = proxy.send_event(UserEvent::WebNotification(title, after.filename.clone()));
                                    } else {
                                        toast(&chrome_webview, &format!("{news} {}", after.filename));
                                    }
                                }
                                save_downloads!();
                                follow_downloads!(!news.is_empty());
                            }
                            if after != before || queue_changed {
                                sync!();
                            }
                        }
                    }
                    download_engine::Event::Sum { id, result } => match result {
                        Ok((method, sum)) => {
                            if let Some(item) = downloads.iter_mut().find(|d| d.id == id) {
                                item.sum = Some((method.to_string(), sum));
                                save_downloads!();
                                sync!();
                            }
                        }
                        Err(_) => toast(&chrome_webview, "The file was moved or deleted"),
                    },
                },
                #[cfg(target_os = "windows")]
                UserEvent::PushRequest { tab, address, request } => {
                    if let Some(tab) = tabs.get(&tab) {
                        answer_push!(push.request(tab, &address, request));
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::PushPermission { page, scope, key, allowed } => {
                    answer_push!(push.subscribe(page, scope, key, allowed));
                }
                #[cfg(target_os = "windows")]
                UserEvent::Push(event) => {
                    let (reply, has_messages) = push.received(event);
                    answer_push!(reply);
                    if has_messages {
                        deliver_push!();
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::PushDeliver => deliver_push!(),
                #[cfg(target_os = "windows")]
                UserEvent::NotificationsClosed(id) => push.page_closed(id),
                #[cfg(target_os = "windows")]
                UserEvent::PushClosing => {
                    if push.is_closed() && quitting {
                        // They may have been finished in the meantime.
                        if stays_behind && downloads.iter().any(is_busy) && background!().is_some() {
                            is_behind = true;
                            network_monitor = None;
                            api_client = None;
                            tabs.clear();
                            // All of WebView2 closes with its last webview.
                            let _ = unsafe { chrome_webview.controller().Close() };
                            if let Some(background) = &mut background {
                                background.listen(false);
                                let waits = extra_ui.downloads_wait.then_some(data.settings.downloads.schedule.from.as_str());
                                background.show_icon(&background_tip(&downloads, waits));
                                if !data.settings.background_told {
                                    data.settings.background_told = true;
                                    storage::save_data(&data);
                                    background.say(&lang::say("Zivar goes on with your downloads"), &lang::say("It closes by itself when they are over. Click the icon to open the window again."));
                                }
                            }
                        } else {
                            if stays_behind {
                                rest_downloads!(true);
                                update::finish_after_exit(false);
                            }
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::PushRevoked(channel) => push.revoked(&channel),
                #[cfg(target_os = "windows")]
                UserEvent::NotificationAsk(ask) => {
                    if tabs.contains_key(&ask.tab) {
                        notification_asks.push(ask);
                        show_notification_asks(&chrome_webview, &notification_asks);
                    } else {
                        push::answer_ask(ask.id, None);
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::NotificationSites(container, sites) => {
                    if let Ok(json) = serde_json::to_string(&(container, sites)) {
                        let _ = chrome_webview
                            .evaluate_script(&format!("window.onNotificationSites(...{json});"));
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::NotificationPage { url, container } => {
                    let container = container.filter(|c| {
                        data.containers.iter().any(|k| k.name == *c)
                            || data.workspace_with_jar(Some(c)).is_some()
                    });
                    let open = tabs
                        .values()
                        .find(|t| !t.incognito && t.jar == container && t.url == url)
                        .map(|t| t.id);
                    if let Some(id) = open {
                        bring_forward!(id);
                    } else {
                        if let Some(workspace) = data.workspace_with_jar(container.as_deref()) {
                            active_workspace.clone_from(workspace);
                            send!(IpcCommand::NewTab { url: Some(url), incognito: Some(false), group: None });
                        } else if let Some(container) = container {
                            send!(IpcCommand::NewContainerTab { container, url: Some(url) });
                        } else {
                            send!(IpcCommand::NewTab { url: Some(url), incognito: Some(false), group: None });
                        }
                        show_window(&window);
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::FocusTab(id) => {
                    if tabs.get(&id).is_some_and(|t| t.agent_until.is_none()) {
                        bring_forward!(id);
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::NotificationShown(id, stays) => {
                    if let Some(tab) = tabs.get_mut(&id) {
                        let time = std::time::Duration::from_secs(if stays { 300 } else { 30 });
                        tab.notifying_until = Some(Instant::now() + time);
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::PageFocused(id) => {
                    // Switching tabs also focuses a page, but by then it is the tab in front. A
                    // late event from the tab before must not undo the switch.
                    let settled = in_front.1.elapsed() > std::time::Duration::from_millis(500);
                    let hidden = id != active_tab && Some(id) != split_tab;
                    // A page that an AI agent uses is made to act as if it had the focus.
                    let by_agent = tabs.get(&id).is_none_or(|t| t.agent_until.is_some());
                    if by_agent {
                        return;
                    }
                    if (hidden && settled) || (!hidden && !is_window_in_front(&window)) {
                        bring_forward!(id);
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::PageEntered(id) => {
                    // A page that a tab switch hides reports the focus once more, after the page
                    // that really got it. Nobody can enter a page that is not on screen.
                    if id != active_tab && split_tab != Some(id) {
                        return;
                    }
                    entered_page = Some(id);
                    let _ = proxy.send_event(UserEvent::FollowPage(id));
                }
                #[cfg(target_os = "windows")]
                UserEvent::ToolbarEntered => {
                    // The toolbar now has to act on the page that was in use until this moment.
                    if entered_page.take().is_some_and(|id| split_tab == Some(id)) {
                        follow_split!();
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::FollowPage(id) => {
                    // The address bar and the lit tab follow the side of split view in use.
                    if split_tab != Some(id) || entered_page != Some(id) {
                        return;
                    }
                    // Here too, a late event must not undo a switch. A quick click looks the same
                    // and sends nothing more, so see later whether the page still has the focus.
                    let wait = std::time::Duration::from_millis(500);
                    if in_front.1.elapsed() > wait {
                        follow_split!();
                    } else {
                        let later = proxy.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(wait);
                            let _ = later.send_event(UserEvent::FollowPage(id));
                        });
                    }
                }
                UserEvent::MemoryTick => {
                    #[cfg(target_os = "windows")]
                    deliver_push!();
                    engine.forget_late_links();
                    let waited = extra_ui.downloads_wait;
                    follow_schedule!();
                    let newly_blocked = adblock::take_blocked_requests();
                    blocked_count += newly_blocked;
                    let mut changed = newly_blocked > 0 || extra_ui.downloads_wait != waited;
                    // Keeps the session for Ctrl+Shift+T even if Zivar or the computer crashes.
                    let session = session_tabs(&tabs, &tab_order, active_tab, &extra_ui.tab_groups);
                    if session != data.session {
                        data.session = session;
                        storage::save_data(&data);
                    }
                    let mut agent_rested = false;
                    for tab in tabs.values_mut() {
                        if tab.agent_until.is_some_and(|until| until < Instant::now()) {
                            tab.rest_from_agent();
                            agent_rested = true;
                        }
                    }
                    if agent_rested {
                        relayout!();
                    }
                    if data.settings.eco_ram_mode {
                        let now = storage::now_secs();
                        let opener = tabs.get(&active_tab).and_then(|t| t.opener);
                        for (&tid, tab) in tabs.iter_mut() {
                            let is_visible = tid == active_tab || Some(tid) == split_tab;
                            if is_visible {
                                tab.last_active_at = now;
                                set_webview_low_memory(&tab.webview);
                            } else if tab.agent_until.is_some() || tab.is_notifying() {
                                // An AI agent is using it, or its notification can be clicked.
                                tab.last_active_at = now;
                            } else if Some(tid) == opener {
                                // The active page may still need an answer from this one.
                                tab.last_active_at = now;
                            } else if !tab.sleeping
                                && !tab.pinned
                                && !tab.audible
                                && Some(tid) != extra_ui.last_media_tab_id
                                && !is_instant(&tab.url)
                                && now.saturating_sub(tab.last_active_at) >= 180
                            {
                                tab.sleeping = true;
                                tab.loading = false;
                                let _ = tab.webview.load_url("about:blank");
                                suspend_webview(&tab.webview);
                                changed = true;
                            } else if !tab.audible && !tab.loading {
                                suspend_webview(&tab.webview);
                            }
                        }
                        set_webview_low_memory(&chrome_webview);
                        trim_host_working_set();
                    }
                    if changed {
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                }
                // `NewWindow` links the tab to the page that opened it, `OpenNewTab` cannot.
                UserEvent::OpenNewTab { opener, url } => {
                    let Some(source) = tabs.get(&opener) else { return };
                    if let Some(container) = source.container.clone() {
                        send!(IpcCommand::NewContainerTab { container, url: Some(url) });
                    } else {
                        let incognito = Some(source.incognito);
                        send!(IpcCommand::NewTab { url: Some(url), incognito, group: None });
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::NewWindow { opener, url, background, request } => {
                    let blocked = data.settings.adblock_enabled && adblock::should_block_url(&url);
                    if blocked {
                        blocked_count += 1;
                    }
                    let Some(source) = tabs.get(&opener).filter(|_| !blocked) else {
                        tab_events::finish_new_window(request, None);
                        return;
                    };
                    let (ctx, profile) = if source.incognito {
                        (&mut incognito_ctx, None)
                    } else {
                        jar_context(source.jar.as_deref(), &mut normal_ctx, &mut container_contexts)
                    };
                    // A click by an AI agent must not take the person away from their page.
                    let by_agent = opener != active_tab && source.agent_until.is_some();
                    let background = background || by_agent;
                    let id = next_tab_id;
                    next_tab_id += 1;
                    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
                    let (_, content, _) = compute_rects(
                        size.width,
                        size.height,
                        &data.settings,
                        chrome_height,
                        split_tab.is_some(),
                        &viewport_preset,
                    );
                    let created = create_tab(
                        id,
                        if url.is_empty() { "about:blank" } else { &url },
                        source.incognito,
                        &window,
                        content,
                        &proxy,
                        ctx,
                        &adblock_flag,
                        data.settings.force_dark_mode,
                        &next_download_id,
                        &data.settings.user_agent,
                        profile.as_deref(),
                        Some(source),
                        !background,
                    );
                    let Ok(mut tab) = created else {
                        tab_events::finish_new_window(request, None);
                        return;
                    };
                    tab.workspace = source.workspace.clone();
                    tab.container = source.container.clone();
                    tab.container_color = source.container_color.clone();
                    tab.jar = source.jar.clone();
                    tab.group = source.group;
                    tab.loading = !url.is_empty() && url != "about:blank";
                    tab_events::finish_new_window(request, Some(&tab.webview));
                    // Next to the page it came from, after the tabs that page opened before.
                    let after_opener = tab_order
                        .iter()
                        .position(|&t| t == opener)
                        .map_or(tab_order.len(), |i| i + 1);
                    let partner = other_side(extra_ui.split_pair, opener);
                    let pinned_or_sibling = |id: &u32| {
                        Some(*id) == partner
                            || tabs.get(id).is_some_and(|t| t.pinned || t.opener == Some(opener))
                    };
                    let skip =
                        tab_order[after_opener..].iter().take_while(|t| pinned_or_sibling(t)).count();
                    tab_order.insert(after_opener + skip, id);
                    tabs.insert(id, tab);
                    arrange_tabs!();
                    if !background {
                        activate!(id);
                    }
                    relayout!();
                    if let Some(tab) = tabs.get(&active_tab).filter(|_| !by_agent) {
                        let _ = tab.webview.focus();
                    }
                    sync!();
                }
                #[cfg(target_os = "windows")]
                UserEvent::PopupBlocked(url) => {
                    let site = Url::parse(&url)
                        .ok()
                        .and_then(|u| u.host_str().map(str::to_string))
                        .unwrap_or_else(|| "this page".to_string());
                    toast(
                        &chrome_webview,
                        &format!("Blocked a pop-up from {site}. You can allow pop-ups in Settings."),
                    );
                }
                #[cfg(target_os = "windows")]
                UserEvent::HistoryChanged { id, can_go_back, can_go_forward } => {
                    if let Some(tab) = tabs.get_mut(&id).filter(|t| !t.sleeping) {
                        tab.can_go_back = can_go_back;
                        tab.can_go_forward = can_go_forward;
                        sync!();
                    }
                }
                UserEvent::Agent(agent::Event::Ask { session, name, answer }) => {
                    if extra_ui.agents.ask(session, name, answer) {
                        // The question is in this window, which may be behind the agent's own.
                        window.request_user_attention(Some(UserAttentionType::Informational));
                        sync!();
                    }
                }
                UserEvent::Agent(agent::Event::Gone { session }) => {
                    extra_ui.agents.forget(session);
                    after_agent_left!();
                }
                UserEvent::Agent(agent::Event::Do { session, action, reply }) => {
                    let open = |id: u32| {
                        tabs.get(&id).filter(|t| t.is_open_to_agents()).ok_or(agent::Refusal::from(
                            "You may not use this tab. It is closed, belongs to the person, or left \
                             the website that was shared. list_tabs shows the tabs you may use.",
                        ))
                    };
                    let answer: agent::Reply = if !extra_ui.agents.is_allowed(session) {
                        Err(agent::Refusal::Stopped)
                    } else {
                        match action {
                            Action::List => Ok(tab_order
                                .iter()
                                .filter_map(|id| tabs.get(id))
                                .filter(|t| t.is_open_to_agents())
                                .map(|t| {
                                    serde_json::json!({
                                        "tab": t.id, "title": t.title, "url": t.url,
                                        "shared": t.agent_site.is_some(), "inFront": t.id == active_tab,
                                    })
                                })
                                .collect()),
                            Action::Open { url } => {
                                let own = |t: &&Tab| t.container.as_deref() == Some(agent::CONTAINER);
                                if tabs.values().filter(own).count() >= agent::MAX_TABS {
                                    Err("Too many tabs are open. Close some with close_tab.".into())
                                } else {
                                    let (ctx, profile) = jar_context(
                                        Some(agent::CONTAINER),
                                        &mut normal_ctx,
                                        &mut container_contexts,
                                    );
                                    let id = next_tab_id;
                                    next_tab_id += 1;
                                    let sz = layout_size(&window);
                                    let (_, content, _) = compute_rects(
                                        sz.width,
                                        sz.height,
                                        &data.settings,
                                        chrome_height,
                                        split_tab.is_some(),
                                        &viewport_preset,
                                    );
                                    let created = create_tab(
                                        id,
                                        &url,
                                        false,
                                        &window,
                                        content,
                                        &proxy,
                                        ctx,
                                        &adblock_flag,
                                        data.settings.force_dark_mode,
                                        &next_download_id,
                                        &data.settings.user_agent,
                                        profile.as_deref(),
                                        None,
                                        false,
                                    );
                                    match created {
                                        Ok(mut tab) => {
                                            tab.workspace = active_workspace.clone();
                                            tab.container = Some(agent::CONTAINER.to_string());
                                            tab.jar = tab.container.clone();
                                            tab.container_color =
                                                Some(agent::CONTAINER_COLOR.to_string());
                                            tabs.insert(id, tab);
                                            tab_order.push(id);
                                            relayout!();
                                            sync!();
                                            Ok(id.into())
                                        }
                                        Err(e) => Err(agent::Refusal::Because(e.to_string())),
                                    }
                                }
                            }
                            Action::Use { tab: id } => match open(id).err() {
                                Some(refusal) => Err(refusal),
                                None => {
                                    let mut woke = false;
                                    if let Some(tab) = tabs.get_mut(&id) {
                                        woke = tab.agent_until.is_none();
                                        tab.agent_until = Some(Instant::now() + agent::REST_AFTER);
                                        tab.last_active_at = storage::now_secs();
                                    }
                                    if woke {
                                        relayout!();
                                    }
                                    let slept = tabs.get_mut(&id).filter(|t| t.sleeping).map(|tab| {
                                        tab.sleeping = false;
                                        tab.loading = true;
                                        let _ = tab.webview.load_url(&loadable_url(&tab.url));
                                    });
                                    if slept.is_some() {
                                        sync!();
                                    }
                                    let tab = &tabs[&id];
                                    #[cfg(target_os = "windows")]
                                    if woke {
                                        agent::stay_awake(&tab.webview, true);
                                    }
                                    Ok(serde_json::json!({
                                        "title": tab.title, "url": tab.url, "loading": tab.loading,
                                        "zoom": tab.zoom, "site": tab.agent_site,
                                    }))
                                }
                            },
                            Action::Go { tab: id, to } => match open(id) {
                                Err(refusal) => Err(refusal),
                                Ok(tab) => {
                                    let leaves = |url: &str| {
                                        tab.agent_site.is_some() && agent::site_of(url) != tab.agent_site
                                    };
                                    match to {
                                        Destination::Address(url) if leaves(&url) => Err(
                                            "This tab is shared only for the website it is on. Use \
                                             open_tab for other websites."
                                                .into(),
                                        ),
                                        to => {
                                            if to != Destination::Back && to != Destination::Forward {
                                                if let Some(tab) = tabs.get_mut(&id) {
                                                    tab.loading = true;
                                                }
                                            }
                                            let webview = &tabs[&id].webview;
                                            match to {
                                                Destination::Address(url) => {
                                                    let _ = webview.load_url(&url);
                                                }
                                                Destination::Reload => {
                                                    let _ = webview.reload();
                                                }
                                                #[cfg(target_os = "windows")]
                                                Destination::Back => tab_events::go_back(webview),
                                                #[cfg(target_os = "windows")]
                                                Destination::Forward => tab_events::go_forward(webview),
                                                #[cfg(not(target_os = "windows"))]
                                                Destination::Back | Destination::Forward => {}
                                            }
                                            sync!();
                                            Ok(serde_json::Value::Null)
                                        }
                                    }
                                }
                            },
                            Action::Close { tab: id } => match open(id) {
                                Err(refusal) => Err(refusal),
                                Ok(tab) if tab.agent_site.is_some() || tab.pinned => {
                                    Err("The person wants to keep this tab open.".into())
                                }
                                Ok(_) => {
                                    send!(IpcCommand::CloseTab { id });
                                    Ok(serde_json::Value::Null)
                                }
                            },
                            Action::Call { tab: id, method, params } => match open(id)
                                .and_then(|tab| agent::check_call(method, tab.error_page).map(|()| tab))
                            {
                                Err(refusal) => Err(refusal),
                                #[cfg(target_os = "windows")]
                                Ok(tab) => {
                                    agent::call_devtools(&tab.webview, method, &params, reply);
                                    return;
                                }
                                #[cfg(not(target_os = "windows"))]
                                Ok(_) => {
                                    let _ = (method, params);
                                    Err("Agents can use Zivar only on Windows for now.".into())
                                }
                            },
                        }
                    };
                    let _ = reply.send(answer);
                }
                UserEvent::ImportRead(found) => {
                    let result = found.map(|found| import::merge(&mut data, found));
                    if result.is_ok() {
                        data.import_offered = true;
                        storage::save_data(&data);
                        sync!();
                    }
                    let json = match &result {
                        Ok(report) => serde_json::to_string(report),
                        Err(error) => serde_json::to_string(&serde_json::json!({ "error": error })),
                    };
                    if let Ok(json) = json {
                        let _ = chrome_webview.evaluate_script(&format!("window.onImportDone({json});"));
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::PageFullscreen(id, on) => {
                    if id == active_tab || !on {
                        page_fullscreen = on;
                        update_fullscreen!();
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::PageClosedItself(id) => {
                    send!(IpcCommand::CloseTab { id });
                }
                #[cfg(target_os = "windows")]
                UserEvent::AudioPlaying(id, playing) => {
                    if let Some(tab) = tabs.get_mut(&id) {
                        tab.audible = playing;
                        sync!();
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::ZoomChanged(id, factor) => {
                    if let Some(tab) = tabs.get_mut(&id) {
                        if (tab.zoom - factor).abs() > 0.001 {
                            tab.zoom = factor;
                            sync!();
                        }
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::NetworkActivity => {
                    if let Ok(json) = serde_json::to_string(&network::take_updates()) {
                        let _ = chrome_webview
                            .evaluate_script(&format!("window.onNetworkUpdates({json});"));
                    }
                }
                #[cfg(target_os = "windows")]
                UserEvent::NetworkBody { tab, session, id, body } => {
                    let reply = (tab, session, id, body);
                    if let Ok(json) = serde_json::to_string(&reply) {
                        let _ = chrome_webview
                            .evaluate_script(&format!("window.onNetworkBody(...{json});"));
                    }
                }
                UserEvent::ContentShortcut(action) => match action.as_str() {
                    "new_tab" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::NewTab {
                            url: None,
                            incognito: Some(false),
                            group: None,
                        }));
                    }
                    "new_incognito" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::NewTab {
                            url: None,
                            incognito: Some(true),
                            group: None,
                        }));
                    }
                    "reopen_closed" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::ReopenClosedTab));
                    }
                    "bookmarks_bar" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::ToggleBookmarksBar));
                    }
                    "network_panel" => {
                        let _ = chrome_webview.evaluate_script("window.toggleNetworkPanel()");
                    }
                    "command_palette" => {
                        let _ = chrome_webview.focus();
                        let _ = chrome_webview.evaluate_script("window.openCommandPalette()");
                    }
                    "close_tab" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::CloseTab {
                            id: active_tab,
                        }));
                    }
                    "focus_url" => {
                        let _ = chrome_webview.focus();
                        let _ = chrome_webview.evaluate_script("window.focusUrlBar()");
                    }
                    "reload" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::Reload));
                    }
                    "find" => {
                        let _ = chrome_webview.focus();
                        let _ = chrome_webview.evaluate_script("window.openFindBar()");
                    }
                    "next_tab" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::NextTab));
                    }
                    "zoom_in" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::Zoom { delta: 0.1 }));
                    }
                    "zoom_out" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::Zoom { delta: -0.1 }));
                    }
                    "zoom_reset" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::Zoom { delta: 0.0 }));
                    }
                    "devtools" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::ToggleDevtools));
                    }
                    "back" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::Back));
                    }
                    "forward" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::Forward));
                    }
                    "prev_tab" => {
                        send!(IpcCommand::PrevTab);
                    }
                    "hard_reload" => {
                        send!(IpcCommand::HardReload);
                    }
                    "print" => {
                        send!(IpcCommand::Print);
                    }
                    "save_page" if tabs.get(&active_tab).is_some_and(|t| t.url == pages::address("api")) => {
                        let _ = chrome_webview.evaluate_script("ApiClient.save()");
                    }
                    "save_page" => {
                        send!(IpcCommand::SavePage);
                    }
                    "bookmark" => {
                        send!(IpcCommand::ToggleBookmark);
                    }
                    "home" => {
                        send!(IpcCommand::Home);
                    }
                    "fullscreen" => {
                        send!(IpcCommand::ToggleFullscreen);
                    }
                    "find_next" | "find_prev" => {
                        if last_find.is_empty() {
                            let _ = chrome_webview.focus();
                            let _ = chrome_webview.evaluate_script("window.openFindBar()");
                        } else {
                            send!(IpcCommand::FindInPage {
                                query: last_find.clone(),
                                backwards: action == "find_prev",
                            });
                        }
                    }
                    "history" | "downloads" | "bookmarks" => {
                        send!(IpcCommand::OpenPage { page: action });
                    }
                    "clear_data" => {
                        send!(IpcCommand::OpenPage { page: "settings".to_string() });
                    }
                    other => {
                        if let Some(n) = other.strip_prefix("tab_").and_then(|n| n.parse().ok()) {
                            send!(IpcCommand::SelectTab { index: n });
                        }
                    }
                },
                UserEvent::IpcMessage(cmd)
                    if cmd.needs_website() && tabs.get(&active_tab).is_some_and(|t| t.is_own_page()) =>
                {
                    match page_tab(&tabs, active_tab) {
                        // Shows its result on the website, so go there first.
                        Some(id) if cmd.shows_on_website() => {
                            send!(IpcCommand::SwitchTab { id });
                            send!(cmd);
                        }
                        _ => toast(&chrome_webview, "Go to a website first, then try this again"),
                    }
                }
                UserEvent::IpcMessage(cmd) => match cmd {
                    IpcCommand::Ready => {
                        sync_window_state(&window, &chrome_webview);
                        // A new toolbar does not know what the pages asked the one before.
                        let waiting: Vec<u32> = tabs.values().filter(|t| t.translation.as_ref().is_some_and(|t| t.token.is_some())).map(|t| t.id).collect();
                        for id in waiting {
                            if let Some(translation) = tabs.get_mut(&id).and_then(|tab| tab.translation.take()) {
                                show_translation!(id, translation);
                            }
                        }
                        if !data.import_offered {
                            // Asked once, on the first start. It stays available in the settings.
                            match import::offer("chrome", &data) {
                                Some(offer) => show_import_offer(&chrome_webview, &offer),
                                None => {
                                    data.import_offered = true;
                                    storage::save_data(&data);
                                }
                            }
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::Navigate { url } => {
                        let target = normalize_url(&url, &data.settings.search_engine);
                        if let Some(tab) = tabs.get_mut(&active_tab) {
                            tab.url = target.clone();
                            tab.loading = !is_instant(&target);
                            let _ = tab.webview.load_url(&loadable_url(&target));
                            if let Some(title) = pages::title(&target) {
                                tab.title = title.to_string();
                            }
                        }
                        focus_tab!();
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::NewTab { url, incognito, group } => {
                        let target = url
                            .as_deref()
                            .map(|u| normalize_url(u, &data.settings.search_engine))
                            .unwrap_or_else(|| NEWTAB_URL.to_string());
                        let is_incog = incognito.unwrap_or(false);
                        let id = next_tab_id;
                        next_tab_id += 1;
                        let sz = window.inner_size().to_logical::<f64>(window.scale_factor());
                        let (_, c_rect, _) = compute_rects(
                            sz.width,
                            sz.height,
                            &data.settings,
                            chrome_height,
                            split_tab.is_some(),
                            &viewport_preset,
                        );
                        let jar = data.jar(None, &active_workspace).filter(|_| !is_incog);
                        let (ctx, profile) = if is_incog {
                            (&mut incognito_ctx, None)
                        } else {
                            jar_context(jar.as_deref(), &mut normal_ctx, &mut container_contexts)
                        };
                        if let Ok(mut tab) = create_tab(
                            id,
                            &target,
                            is_incog,
                            &window,
                            c_rect,
                            &proxy,
                            ctx,
                            &adblock_flag,
                            data.settings.force_dark_mode,
                            &next_download_id,
                            &data.settings.user_agent,
                            profile.as_deref(),
                            None,
                            true,
                        ) {
                            tab.workspace = active_workspace.clone();
                            tab.jar = jar;
                            if let Some(group) =
                                extra_ui.tab_groups.iter_mut().find(|g| Some(g.id) == group)
                            {
                                group.collapsed = false;
                                tab.group = Some(group.id);
                            }
                            tabs.insert(id, tab);
                            tab_order.push(id);
                            arrange_tabs!();
                            activate!(id);
                            apply_layout(
                                &window,
                                &chrome_webview,
                                &tabs,
                                &tab_order,
                                active_tab,
                                split_tab,
                                &data.settings,
                                chrome_height,
                                &viewport_preset,
                            );
                            sync_chrome_ui(
                                &chrome_webview,
                                &tabs,
                                &tab_order,
                                active_tab,
                                split_tab,
                                &data,
                                &downloads,
                                &active_workspace,
                                &dev_logs,
                                &extra_ui,
                                &viewport_preset,
                                blocked_count,
                            );
                            if target == NEWTAB_URL {
                                let _ = chrome_webview.focus();
                                let _ = chrome_webview.evaluate_script("window.focusUrlBar()");
                            }
                        }
                    }
                    IpcCommand::SwitchTab { id } => {
                        if tabs.contains_key(&id) {
                            if id != active_tab && page_fullscreen {
                                if let Some(old) = tabs.get(&active_tab) {
                                    let _ = old.webview.evaluate_script(
                                        "document.exitFullscreen().catch(() => {})",
                                    );
                                }
                                page_fullscreen = false;
                                update_fullscreen!();
                            }
                            active_workspace.clone_from(&tabs[&id].workspace);
                            activate!(id);
                            wake_shown!();
                            relayout!();
                            focus_tab!();
                            sync!();
                        }
                    }
                    IpcCommand::NextTab | IpcCommand::PrevTab | IpcCommand::SelectTab { .. } => {
                        let shown = shown_tabs!();
                        let current = shown.iter().position(|&t| t == active_tab).unwrap_or(0);
                        let target = match cmd {
                            _ if shown.is_empty() => None,
                            IpcCommand::NextTab => Some((current + 1) % shown.len()),
                            IpcCommand::PrevTab => Some((current + shown.len() - 1) % shown.len()),
                            // Ctrl+9 goes to the last tab, however many there are.
                            IpcCommand::SelectTab { index: 9 } => Some(shown.len() - 1),
                            IpcCommand::SelectTab { index } => index.checked_sub(1),
                            _ => None,
                        };
                        if let Some(&id) = target.and_then(|i| shown.get(i)) {
                            if id != active_tab {
                                send!(IpcCommand::SwitchTab { id });
                            }
                        }
                    }
                    IpcCommand::CloseTab { id } => {
                        if let Some(idx) = tab_order.iter().position(|&t| t == id) {
                            tab_order.remove(idx);
                            let mut opener = None;
                            if let Some(removed) = tabs.remove(&id) {
                                if !removed.incognito && removed.has_page && removed.url != NEWTAB_URL {
                                    closed_tabs.push(removed.session(&extra_ui.tab_groups));
                                }
                                opener = removed.opener;
                                discard_tab!(removed);
                            }
                            // The other side of split view is on screen already, so it stays.
                            let partner = split_tab.filter(|_| active_tab == id);
                            unsplit!(id);
                            if active_tab == id && page_fullscreen {
                                page_fullscreen = false;
                                update_fullscreen!();
                            }
                            let next = partner.or_else(|| {
                                tab_after_closing(
                                    &tabs,
                                    &tab_order,
                                    idx,
                                    &active_workspace,
                                    opener,
                                    &extra_ui.tab_groups,
                                )
                            });
                            if next.is_none() {
                                if let Some(new_id) = make_tab!(NEWTAB_URL) {
                                    activate!(new_id);
                                }
                            } else if let Some(next) = next.filter(|_| active_tab == id) {
                                activate!(next);
                                // Wakes the tab if it sleeps, and shows it.
                                send!(IpcCommand::SwitchTab { id: next });
                            }
                            relayout!();
                            sync!();
                        }
                    }
                    IpcCommand::ReopenClosedTab => {
                        // Each workspace brings back its own tabs, with its own sign-ins.
                        let last = closed_tabs.iter().rposition(|t| t.workspace == active_workspace);
                        if let Some(closed) = last.map(|at| closed_tabs.remove(at)) {
                            let id = next_tab_id;
                            next_tab_id += 1;
                            let sz = window.inner_size().to_logical::<f64>(window.scale_factor());
                            let (_, c_rect, _) = compute_rects(
                                sz.width,
                                sz.height,
                                &data.settings,
                                chrome_height,
                                split_tab.is_some(),
                                &viewport_preset,
                            );
                            let jar = data.jar(closed.container.as_deref(), &active_workspace);
                            let (ctx, profile) = jar_context(
                                jar.as_deref(),
                                &mut normal_ctx,
                                &mut container_contexts,
                            );
                            if let Ok(mut tab) = create_tab(
                                id,
                                &closed.url,
                                false,
                                &window,
                                c_rect,
                                &proxy,
                                ctx,
                                &adblock_flag,
                                data.settings.force_dark_mode,
                                &next_download_id,
                                &data.settings.user_agent,
                                profile.as_deref(),
                                None,
                                true,
                            ) {
                                tab.workspace = active_workspace.clone();
                                tab.container_color = closed.container.as_ref().and_then(|name| {
                                    let found = data.containers.iter().find(|c| c.name == *name);
                                    found.map(|c| c.color.clone())
                                });
                                tab.container = closed.container;
                                tab.jar = jar;
                                if let Some(group) = closed.group {
                                    tab.group = Some(group.id);
                                    if !extra_ui.tab_groups.iter().any(|g| g.id == group.id) {
                                        extra_ui.tab_groups.push(group);
                                    }
                                }
                                tabs.insert(id, tab);
                                tab_order.push(id);
                                arrange_tabs!();
                                activate!(id);
                                relayout!();
                                sync!();
                            }
                        }
                    }
                    IpcCommand::TogglePinTab { id } => {
                        if let Some(tab) = tabs.get_mut(&id) {
                            tab.pinned = !tab.pinned;
                            tab.group = None;
                        }
                        arrange_tabs!();
                        if split_tab.is_some() {
                            relayout!();
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::Back => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            #[cfg(target_os = "windows")]
                            tab_events::go_back(&tab.webview);
                            #[cfg(not(target_os = "windows"))]
                            let _ = tab.webview.evaluate_script("window.history.back()");
                        }
                    }
                    IpcCommand::Forward => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            #[cfg(target_os = "windows")]
                            tab_events::go_forward(&tab.webview);
                            #[cfg(not(target_os = "windows"))]
                            let _ = tab.webview.evaluate_script("window.history.forward()");
                        }
                    }
                    IpcCommand::Reload => {
                        if let Some(tab) = tabs.get_mut(&active_tab) {
                            tab.loading = !is_instant(&tab.url);
                            let _ = tab.webview.reload();
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::HardReload => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            #[cfg(target_os = "windows")]
                            tab_events::hard_reload(&tab.webview);
                            #[cfg(not(target_os = "windows"))]
                            let _ = tab.webview.reload();
                        }
                    }
                    IpcCommand::Print => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            let _ = tab.webview.print();
                        }
                    }
                    IpcCommand::SavePage => {
                        #[cfg(target_os = "windows")]
                        let saved =
                            tabs.get(&active_tab).is_some_and(|t| tab_events::save_page(&t.webview));
                        #[cfg(not(target_os = "windows"))]
                        let saved = false;
                        if !saved {
                            toast(&chrome_webview, "This system cannot save pages");
                        }
                    }
                    IpcCommand::ToggleFullscreen => {
                        window_fullscreen = !window_fullscreen;
                        update_fullscreen!();
                    }
                    IpcCommand::OpenDownload { id } => {
                        if let Some(item) = finished_download(&downloads, id) {
                            if downloads::open_file(&item.path).is_err() {
                                toast(&chrome_webview, "The file was moved or deleted");
                            }
                        }
                    }
                    IpcCommand::ShowDownload { id } => {
                        if let Some(item) = finished_download(&downloads, id) {
                            let found = std::path::Path::new(&item.path).exists();
                            if !found || downloads::show_in_folder(&item.path).is_err() {
                                toast(&chrome_webview, "The file was moved or deleted");
                            }
                        }
                    }
                    IpcCommand::CancelDownload { id } if engine.has(id) => engine.cancel(id),
                    IpcCommand::CancelDownload { id } => {
                        #[cfg(target_os = "windows")]
                        downloads::cancel(id);
                        #[cfg(not(target_os = "windows"))]
                        {
                            let _ = id;
                            toast(&chrome_webview, "This system cannot cancel downloads");
                        }
                    }
                    IpcCommand::KeepDownload { id } if engine.has(id) => engine.keep(id),
                    IpcCommand::KeepDownload { id } => {
                        #[cfg(target_os = "windows")]
                        downloads::answer(id, true);
                        if let Some(item) = downloads.iter_mut().find(|d| d.id == id) {
                            item.needs_confirm = false;
                        }
                        sync!();
                    }
                    // Both only shorten the list. Finished files stay on disk.
                    IpcCommand::RemoveDownload { id } => {
                        downloads.retain(|d| d.id != id || d.state == downloads::ACTIVE);
                        if !downloads.iter().any(|d| d.id == id) {
                            engine.cancel(id);
                        }
                        extra_ui.download_queue = engine.queue();
                        save_downloads!();
                        sync!();
                    }
                    IpcCommand::ClearDownloads => {
                        clear_downloads!();
                        sync!();
                    }
                    IpcCommand::AnswerDownload { id, name, now } => {
                        engine.start(id, &name, now);
                        if let Some(tab) = tabs.get(&active_tab) {
                            let _ = tab.webview.focus();
                        }
                    }
                    IpcCommand::AddDownloads { links, now } => match download_engine::read_links(&links, MAX_LINKS) {
                        Ok(urls) => {
                            let jar = data.jar(None, &active_workspace);
                            let links = urls.iter().map(|url| (url.clone(), String::new())).collect();
                            let wish = Wish::Add { links, jar: jar.clone(), incognito: false, now };
                            with_logins!(jar, false, urls, wish);
                            let _ = chrome_webview.evaluate_script("window.onDownloadsAdded(\"\");");
                        }
                        Err(problem) => {
                            if let Ok(json) = serde_json::to_string(&problem) {
                                let _ = chrome_webview.evaluate_script(&format!("window.onDownloadsAdded({json});"));
                            }
                        }
                    },
                    IpcCommand::PauseDownload { id } => engine.pause(id),
                    IpcCommand::PauseDownloads => {
                        // The last ones first, so that none of them moves up on the way.
                        for id in engine.queue().into_iter().rev() {
                            engine.pause(id);
                        }
                        for item in downloads.iter().filter(|d| d.own && d.state == downloads::ACTIVE) {
                            engine.pause(item.id);
                        }
                    }
                    IpcCommand::ResumeDownload { id } => {
                        if let Some(item) = downloads.iter().find(|d| d.id == id && d.own) {
                            resume_download!(item);
                        } else if let Some(at) = downloads.iter().position(|d| {
                            d.id == id && matches!(d.state.as_str(), downloads::FAILED | downloads::CANCELED)
                        }) {
                            // Nothing is left of these, so they start anew.
                            let item = downloads[at].clone();
                            if item.video {
                                let is_page = item.url == item.page;
                                let title = item.filename.rsplit_once('.').map_or("", |(stem, _)| stem).to_string();
                                let streams = if is_page { Vec::new() } else { vec![item.url.clone()] };
                                let asked = video::Asked { page: item.page.clone(), title, streams, ..Default::default() };
                                ask_for_video!(asked, item.jar.clone(), item.incognito);
                                return;
                            }
                            downloads.retain(|d| d.id != id);
                            let urls = vec![item.url.clone()];
                            let wish = Wish::Add { links: vec![(item.url, item.page)], jar: item.jar.clone(), incognito: item.incognito, now: true };
                            with_logins!(item.jar, item.incognito, urls, wish);
                        }
                    }
                    IpcCommand::ResumeDownloads => {
                        // The newest is the first in the list, but the oldest goes first.
                        for item in downloads.iter().rev().filter(|d| d.own && d.state == downloads::PAUSED) {
                            resume_download!(item);
                        }
                    }
                    IpcCommand::MoveDownload { id, places } => {
                        engine.move_in_queue(id, places);
                        extra_ui.download_queue = engine.queue();
                        sync!();
                    }
                    IpcCommand::ChangeDownloadLink { id, url } => {
                        let links = download_engine::read_links(&url, 1);
                        if let (Ok(urls), Some(item)) = (links, downloads.iter().find(|d| d.id == id)) {
                            let wish = Wish::ChangeAddress(id, urls[0].clone());
                            with_logins!(item.jar.clone(), item.incognito, urls, wish);
                        } else {
                            toast(&chrome_webview, "That is not a web address");
                        }
                    }
                    IpcCommand::AwaitDownloadLink { id, awaits } => engine.await_link(id, awaits),
                    IpcCommand::CheckDownload { id, like } => {
                        if let Some(item) = finished_download(&downloads, id) {
                            engine.check_sum(id, (&item.path).into(), &like);
                        }
                    }
                    IpcCommand::StartDownload { id } => engine.start_anyway(id),
                    IpcCommand::SetAfterDownloads { action } => {
                        extra_ui.after_downloads = action;
                        sync!();
                    }
                    IpcCommand::AnswerAfterDownloads { now } => {
                        if now {
                            run_after_downloads!();
                        } else if countdown.take().is_some() {
                            let _ = chrome_webview.evaluate_script("window.onAfterDownloads(null);");
                        }
                    }
                    IpcCommand::ListNetworks => {
                        if let Ok(json) = serde_json::to_string(&networks::list()) {
                            let _ = chrome_webview.evaluate_script(&format!("window.onNetworks({json});"));
                        }
                    }
                    IpcCommand::GrabSite { mut order } => {
                        if let Some(earlier) = grab.take() {
                            earlier.stop.stop();
                        }
                        let address = order.address.trim();
                        if !address.contains("://") {
                            let scheme = if is_local_address(address) { "http" } else { "https" };
                            order.address = format!("{scheme}://{address}");
                        }
                        let id = next_download_id.fetch_add(1, Ordering::Relaxed);
                        let jar = data.jar(None, &active_workspace);
                        grab = Some(Grab { id, jar: jar.clone(), links: Vec::new(), stop: Default::default() });
                        with_logins!(jar, false, vec![order.address.clone()], Wish::Grab(id, order));
                    }
                    IpcCommand::StopGrab => {
                        if let Some(grab) = &grab {
                            grab.stop.stop();
                        }
                    }
                    IpcCommand::AddGrabbed { picked, now } => {
                        if let Some(grab) = &grab {
                            let links: Vec<_> = picked.iter().filter_map(|&at| grab.links.get(at)).map(|link| (link.address.clone(), link.page.clone())).collect();
                            let urls: Vec<_> = links.iter().map(|(url, _)| url.clone()).collect();
                            if !urls.is_empty() {
                                with_logins!(grab.jar.clone(), false, urls, Wish::Add { links, jar: grab.jar.clone(), incognito: false, now });
                            }
                        }
                    }
                    IpcCommand::DownloadVideo => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            let asked = video::Asked { page: tab.url.clone(), title: tab.title.clone(), ..Default::default() };
                            ask_for_video!(asked, tab.jar.clone(), tab.incognito);
                        }
                    }
                    IpcCommand::AnswerVideo { id, answer } => {
                        if let Some(ask) = video_ask.as_mut().filter(|ask| ask.id == id) {
                            match answer {
                                VideoAnswer::Cancel => {
                                    close_video_ask!();
                                }
                                VideoAnswer::Again => {
                                    look_for_video!();
                                }
                                VideoAnswer::Install => {
                                    ask.show(&chrome_webview, VideoStep::Installing { percent: 0 });
                                    install_tools(&proxy, id);
                                }
                                VideoAnswer::Playlist => {
                                    ask.wants_list = true;
                                    look_for_video!();
                                }
                                VideoAnswer::Download { name, choice, subtitles, now } => {
                                    let picked = ask.found.take().and_then(|found| Some((found.choices.get(choice)?.clone(), found)));
                                    if let Some((choice, found)) = picked {
                                        quit_warning_shown = false;
                                        let at = ask.asked.addresses().iter().position(|address| *address == found.address);
                                        let login = at.and_then(|at| ask.logins.get(at)).cloned().unwrap_or_default();
                                        let name = if name.trim().is_empty() { found.title } else { name };
                                        let subtitles: Vec<_> = subtitles.iter().filter_map(|&at| found.subtitles.get(at)).collect();
                                        let plan = video::Plan {
                                            choice,
                                            signs_in: found.signs_in,
                                            automatic_subtitles: subtitles.iter().any(|subtitles| subtitles.is_automatic),
                                            subtitles: subtitles.iter().map(|subtitles| subtitles.code.as_str()).collect::<Vec<_>>().join(","),
                                            received: 0,
                                            answer: found.answer,
                                        };
                                        let (item, new) = video_download(id, (&name, found.address), ask, (plan, ""), now);
                                        if now {
                                            tell_added!(item.filename);
                                        }
                                        downloads.insert(0, item);
                                        trim_downloads(&mut downloads);
                                        engine.add(id, new, login, if now { download_engine::Begin::Now } else { download_engine::Begin::Later });
                                        extra_ui.download_queue = engine.queue();
                                        save_downloads!();
                                        sync!();
                                    }
                                    close_video_ask!();
                                    if let Some(tab) = tabs.get(&active_tab) {
                                        let _ = tab.webview.focus();
                                    }
                                }
                                VideoAnswer::DownloadList { name, picked, choice, subtitles, now } => {
                                    let choice = video::usual_choices().into_iter().nth(choice);
                                    if let Some((list, choice)) = ask.list.take().zip(choice) {
                                        quit_warning_shown = false;
                                        let login = ask.logins.first().cloned().unwrap_or_default();
                                        let folder = if name.trim().is_empty() { &list.title } else { name.trim() };
                                        let width = list.videos.len().to_string().len().max(2);
                                        let begin = if now { download_engine::Begin::Now } else { download_engine::Begin::Later };
                                        let mut count = 0;
                                        for (at, video) in list.videos.iter().enumerate().filter(|(at, _)| picked.contains(at)) {
                                            if engine.with_address(&video.address).is_some() {
                                                continue;
                                            }
                                            let id = next_download_id.fetch_add(1, Ordering::Relaxed);
                                            let name = format!("{:0width$} {}", at + 1, video.title);
                                            let plan = video::plan_for_list(choice.clone(), list.signs_in, subtitles);
                                            let (item, new) = video_download(id, (&name, video.address.clone()), ask, (plan, folder), now);
                                            downloads.insert(0, item);
                                            engine.add(id, new, login.clone(), begin);
                                            count += 1;
                                        }
                                        if count == 0 {
                                            toast(&chrome_webview, "These videos are already in the list of downloads");
                                        } else if now {
                                            tell_added!(if count == 1 { "1 video".to_string() } else { format!("{count} videos") });
                                        }
                                        trim_downloads(&mut downloads);
                                        extra_ui.download_queue = engine.queue();
                                        save_downloads!();
                                        sync!();
                                    }
                                    close_video_ask!();
                                }
                            }
                        }
                    }
                    IpcCommand::SetDownloadSettings { settings } => {
                        data.settings.downloads = settings.tidy();
                        download_rules::use_settings(&data.settings.downloads);
                        engine.use_settings(&data.settings.downloads);
                        follow_schedule!();
                        #[cfg(target_os = "windows")]
                        follow_clipboard!();
                        storage::save_data(&data);
                        sync!();
                    }
                    IpcCommand::PickDownloadDir => {
                        #[cfg(target_os = "windows")]
                        if let Some(dir) = downloads::pick_path(window.hwnd(), true) {
                            storage::set_downloads_dir(&dir);
                            data.settings.download_dir = dir;
                            storage::save_data(&data);
                            sync!();
                        }
                    }
                    IpcCommand::ResetDownloadDir => {
                        storage::set_downloads_dir("");
                        data.settings.download_dir.clear();
                        storage::save_data(&data);
                        sync!();
                    }
                    IpcCommand::DeleteHistoryEntry { url, timestamp } => {
                        data.history.retain(|h| h.url != url || h.timestamp != timestamp);
                        storage::save_data(&data);
                        sync!();
                    }
                    IpcCommand::ClearBrowsingData => {
                        // Each workspace has its own sign-ins, so this clears those of the one in
                        // use. The first one shares its profile with the interface.
                        let jar = data.jar(None, &active_workspace);
                        // Only a tab with these sign-ins can clear them, and the workspace may have
                        // nothing but tabs in containers or incognito.
                        if jar.is_some() && !tabs.values().any(|t| t.jar == jar) {
                            let _ = make_tab!(NEWTAB_URL);
                            relayout!();
                        }
                        let inside = match &jar {
                            None => Some(&chrome_webview),
                            Some(_) => tabs.values().find(|t| t.jar == jar).map(|t| &t.webview),
                        };
                        let cleared = inside.is_some_and(|w| w.clear_all_browsing_data().is_ok());
                        #[cfg(target_os = "windows")]
                        push.forget_profile(jar.as_deref());
                        data.history.clear();
                        clear_downloads!();
                        sync!();
                        let message = if cleared {
                            "Browsing data cleared"
                        } else {
                            "History cleared, but cookies and cache could not be"
                        };
                        toast(&chrome_webview, message);
                    }
                    IpcCommand::SetDns { server } => match connection::read_dns(&server) {
                        Ok(dns) if connection::is_known_service(&dns) => {
                            let _ = proxy.send_event(UserEvent::DnsChecked(dns, Ok(())));
                        }
                        Ok(dns) => {
                            let dns_proxy = proxy.clone();
                            std::thread::spawn(move || {
                                let answer = connection::check_dns(&dns);
                                let _ = dns_proxy.send_event(UserEvent::DnsChecked(dns, answer));
                            });
                        }
                        Err(error) => report_connection(&chrome_webview, "dns", Err(error)),
                    },
                    IpcCommand::SetProxyMode { mode } => {
                        let chosen = &mut data.settings.connection;
                        // Without an address there is nothing to connect to yet.
                        if mode != connection::ProxyMode::Server || !chosen.proxy_server.address.is_empty() {
                            chosen.proxy = mode;
                            storage::save_data(&data);
                            sync!();
                        }
                    }
                    IpcCommand::SetProxyServer { kind, address, bypass, username, password } => {
                        let answer = connection::read_proxy_address(&address).and_then(|address| {
                            let bypass = connection::read_bypass(&bypass)?;
                            let chosen = &mut data.settings.connection;
                            let username = username.trim().to_string();
                            // The page never gets the password, so it says when to keep the old one.
                            let password = match password {
                                _ if username.is_empty() => String::new(),
                                Some(password) => connection::protect(&password),
                                None => std::mem::take(&mut chosen.proxy_server.password),
                            };
                            chosen.proxy = connection::ProxyMode::Server;
                            chosen.proxy_server =
                                connection::ProxyServer { kind, address, bypass, username, password };
                            Ok(())
                        });
                        if answer.is_ok() {
                            storage::save_data(&data);
                            sync!();
                        }
                        report_connection(&chrome_webview, "proxy", answer);
                    }
                    IpcCommand::SetHomeUrl { url } => {
                        data.settings.home_url = if url.trim().is_empty() {
                            DEFAULT_HOME_URL.to_string()
                        } else {
                            normalize_url(&url, &data.settings.search_engine)
                        };
                        storage::save_data(&data);
                        sync!();
                    }
                    IpcCommand::SetStartup { mode } => {
                        if matches!(mode.as_str(), "home" | "restore") {
                            data.settings.startup = mode;
                            storage::save_data(&data);
                        }
                        sync!();
                    }
                    IpcCommand::TogglePopupBlocker => {
                        data.settings.block_popups = !data.settings.block_popups;
                        #[cfg(target_os = "windows")]
                        tab_events::BLOCK_POPUPS
                            .store(data.settings.block_popups, Ordering::Relaxed);
                        storage::save_data(&data);
                        sync!();
                    }
                    IpcCommand::Home => {
                        if let Some(tab) = tabs.get_mut(&active_tab) {
                            tab.url = data.settings.home_url.clone();
                            tab.loading = !is_instant(&tab.url);
                            let _ = tab.webview.load_url(&loadable_url(&tab.url));
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::Zoom { delta } => {
                        if let Some(tab) = tabs.get_mut(&active_tab) {
                            tab.zoom = if delta == 0.0 {
                                1.0
                            } else {
                                (tab.zoom + delta).clamp(0.25, 5.0)
                            };
                            let _ = tab.webview.zoom(tab.zoom);
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::FindInPage { query, backwards } => {
                        last_find.clone_from(&query);
                        if let Some(tab) = tabs.get(&active_tab) {
                            if let Ok(q_json) = serde_json::to_string(&query) {
                                let script = format!("window.find({q_json}, false, {backwards}, true);");
                                let _ = tab.webview.evaluate_script(&script);
                            }
                        }
                    }
                    IpcCommand::SplitWith { id } => {
                        let own_page = [id, active_tab]
                            .iter()
                            .any(|id| tabs.get(id).is_some_and(|t| t.is_own_page()));
                        if id != active_tab && tabs.contains_key(&id) && !own_page {
                            // Next to the tab in use, on the side where it already is. A tab of
                            // another group stays where it is, because it would leave its group.
                            let group_of = |id| tabs.get(&id).and_then(|t| t.group);
                            if group_of(id) == group_of(active_tab) {
                                let at =
                                    tab_order.iter().position(|&t| t == active_tab).unwrap_or(0);
                                let before = if comes_before(&tab_order, id, active_tab) {
                                    Some(active_tab)
                                } else {
                                    tab_order.get(at + 1).copied()
                                };
                                move_tab(&mut tab_order, id, before);
                                arrange_tabs!();
                            }
                            extra_ui.split_pair = Some((active_tab, id));
                            activate!(active_tab);
                            wake_tab!(id);
                            relayout!();
                            sync!();
                        }
                    }
                    IpcCommand::ToggleSplit => {
                        // The pages of Zivar are drawn over the whole window, not over one half.
                        let mut sites = shown_tabs!();
                        sites.retain(|id| !tabs[id].is_own_page());
                        if split_tab.is_some() {
                            unsplit!(active_tab);
                        } else if let Some(other) = split_partner(&sites, active_tab) {
                            extra_ui.split_pair = Some((active_tab, other));
                            activate!(active_tab);
                            wake_tab!(other);
                        } else if let Some(new_id) = make_tab!(NEWTAB_URL) {
                            extra_ui.split_pair = Some((active_tab, new_id));
                            activate!(active_tab);
                        }
                        relayout!();
                        sync!();
                    }
                    IpcCommand::ToggleSidebar => {
                        data.settings.sidebar_mode = !data.settings.sidebar_mode;
                        storage::save_data(&data);
                        apply_layout(
                            &window,
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data.settings,
                            chrome_height,
                            &viewport_preset,
                        );
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::ToggleSidebarCollapse => {
                        data.settings.sidebar_collapsed = !data.settings.sidebar_collapsed;
                        storage::save_data(&data);
                        apply_layout(
                            &window,
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data.settings,
                            chrome_height,
                            &viewport_preset,
                        );
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::ToggleBookmark => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            if let Some(pos) = data.bookmarks.iter().position(|b| b.url == tab.url) {
                                data.bookmarks.remove(pos);
                            } else {
                                data.bookmarks.insert(
                                    0,
                                    storage::Bookmark {
                                        title: tab.title.clone(),
                                        url: tab.url.clone(),
                                    },
                                );
                            }
                            storage::save_data(&data);
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::RemoveBookmark { url } => {
                        data.bookmarks.retain(|b| b.url != url);
                        storage::save_data(&data);
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::ClearHistory => {
                        data.history.clear();
                        storage::save_data(&data);
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::SetLanguage { language } => {
                        lang::choose(&language);
                        data.settings.language = language;
                        storage::save_data(&data);
                        // The new page asks for the state itself once it is there.
                        let _ = chrome_webview.load_html(&chrome_html());
                        for tab in tabs.values().filter(|tab| tab.url == NEWTAB_URL && !tab.sleeping) {
                            let _ = tab.webview.reload();
                        }
                    }
                    IpcCommand::SetTheme { theme } => {
                        data.settings.theme = theme;
                        sync_newtab_settings(&data.settings, &tabs);
                        storage::save_data(&data);
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::SetSearchEngine { engine } => {
                        data.settings.search_engine = engine;
                        sync_newtab_settings(&data.settings, &tabs);
                        storage::save_data(&data);
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::ToggleForceDark => {
                        data.settings.force_dark_mode = !data.settings.force_dark_mode;
                        storage::save_data(&data);
                        let js = if data.settings.force_dark_mode {
                            FORCE_DARK_ON_JS
                        } else {
                            FORCE_DARK_OFF_JS
                        };
                        for tab in tabs.values() {
                            let _ = tab.webview.evaluate_script(js);
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::ToggleReaderMode => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            let _ = tab.webview.evaluate_script(&lang::script(READER_MODE_JS));
                        }
                    }
                    IpcCommand::ToggleAdblock => {
                        data.settings.adblock_enabled = !data.settings.adblock_enabled;
                        adblock_flag.store(data.settings.adblock_enabled, Ordering::Relaxed);
                        storage::save_data(&data);
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::ToggleNotifications => {
                        data.settings.notifications_enabled = !data.settings.notifications_enabled;
                        NOTIFICATIONS_ENABLED
                            .store(data.settings.notifications_enabled, Ordering::Relaxed);
                        #[cfg(target_os = "windows")]
                        push.set_enabled(data.settings.notifications_enabled);
                        #[cfg(not(target_os = "windows"))]
                        for tab in tabs.values() {
                            let _ = tab.webview.evaluate_script(&format!(
                                "window.__zivarNotifEnabled = {};",
                                data.settings.notifications_enabled
                            ));
                        }
                        storage::save_data(&data);
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    #[cfg(target_os = "windows")]
                    IpcCommand::ListNotificationSites => {
                        let read = |webview: &WebView, container: Option<String>| {
                            let (proxy, name) = (proxy.clone(), container.clone());
                            push::read_sites(&webview.webview(), container, move |sites| {
                                let _ = proxy.send_event(UserEvent::NotificationSites(name, sites));
                            });
                        };
                        read(&chrome_webview, None);
                        let mut seen = std::collections::HashSet::new();
                        for tab in tabs.values() {
                            if let Some(name) = tab.jar.as_ref().filter(|jar| seen.insert(*jar)) {
                                read(&tab.webview, Some(name.clone()));
                            }
                        }
                    }
                    #[cfg(target_os = "windows")]
                    IpcCommand::SetNotificationSite { origin, container, allowed } => {
                        let webview = match &container {
                            None => Some(&chrome_webview),
                            Some(_) => tabs
                                .values()
                                .find(|t| t.jar == container)
                                .map(|t| &t.webview),
                        };
                        if let Some(webview) = webview {
                            let proxy = proxy.clone();
                            push::set_site(&webview.webview(), &origin, allowed, move || {
                                let _ = proxy
                                    .send_event(UserEvent::IpcMessage(IpcCommand::ListNotificationSites));
                            });
                        }
                    }
                    #[cfg(target_os = "windows")]
                    IpcCommand::AnswerNotificationAsk { id, allowed } => {
                        push::answer_ask(id, allowed);
                        notification_asks.retain(|ask| ask.id != id);
                        show_notification_asks(&chrome_webview, &notification_asks);
                        if let Some(tab) = tabs.get(&active_tab) {
                            let _ = tab.webview.focus();
                        }
                    }
                    #[cfg(not(target_os = "windows"))]
                    IpcCommand::ListNotificationSites
                    | IpcCommand::SetNotificationSite { .. }
                    | IpcCommand::AnswerNotificationAsk { .. } => {}
                    IpcCommand::SetUserAgent { user_agent } => {
                        data.settings.user_agent = user_agent;
                        storage::save_data(&data);
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::ToggleDevtools => {
                        if let Some(tab) = tabs.get_mut(&active_tab) {
                            if tab.devtools_open {
                                tab.webview.close_devtools();
                            } else {
                                tab.webview.open_devtools();
                            }
                            tab.devtools_open = !tab.devtools_open;
                        }
                    }
                    IpcCommand::SetViewport { preset } => {
                        viewport_preset = preset;
                        apply_layout(
                            &window,
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data.settings,
                            chrome_height,
                            &viewport_preset,
                        );
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::RunDevJs { code } => {
                        if let Some(tab) = page_tab(&tabs, active_tab).and_then(|id| tabs.get(&id)) {
                            let _ = tab.webview.evaluate_script(&code);
                        }
                    }
                    IpcCommand::InjectDevCss { css } => {
                        if let Some(tab) = page_tab(&tabs, active_tab).and_then(|id| tabs.get(&id)) {
                            if let Ok(css_json) = serde_json::to_string(&css) {
                                let script = format!(
                                    "(function(){{let s=document.getElementById('__rb_dev_css');if(!s){{s=document.createElement('style');s.id='__rb_dev_css';(document.head||document.documentElement).appendChild(s);}}s.textContent={css_json};}})();"
                                );
                                let _ = tab.webview.evaluate_script(&script);
                            }
                        }
                    }
                    IpcCommand::ToggleCssOutlines => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            let script = "(function(){const id='__rb_dev_outlines';const el=document.getElementById(id);if(el){el.remove();}else{const s=document.createElement('style');s.id=id;s.textContent='* { outline: 1px solid rgba(91,140,255,0.5) !important; }';(document.head||document.documentElement).appendChild(s);}})();";
                            let _ = tab.webview.evaluate_script(script);
                        }
                    }
                    IpcCommand::ClearSiteData => {
                        if let Some(tab) = page_tab(&tabs, active_tab).and_then(|id| tabs.get(&id)) {
                            let script = "(function(){try{localStorage.clear();sessionStorage.clear();}catch(_){}document.cookie.split(';').forEach(c=>{const k=c.split('=')[0].trim();if(k)document.cookie=k+'=;expires=Thu, 01 Jan 1970 00:00:00 GMT;path=/';});location.reload();})();";
                            let _ = tab.webview.evaluate_script(script);
                        }
                    }
                    IpcCommand::FormatJsonPage => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            let script = "(function(){try{const raw=document.body.innerText.trim();const parsed=JSON.parse(raw);const pre=document.createElement('pre');pre.textContent=JSON.stringify(parsed,null,2);pre.style.cssText='margin:0;padding:24px;background:#0f1117;color:#a5f3fc;font:13px/1.6 Consolas,monospace;min-height:100vh;white-space:pre-wrap;';document.body.innerHTML='';document.body.style.margin='0';document.body.appendChild(pre);}catch(_){}})();";
                            let _ = tab.webview.evaluate_script(script);
                        }
                    }
                    IpcCommand::ClearDevLogs => {
                        dev_logs.clear();
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::AddUserscript { domain, kind, code } => {
                        let us_id = next_userscript_id;
                        next_userscript_id += 1;
                        data.userscripts.insert(
                            0,
                            storage::Userscript {
                                id: us_id,
                                domain: domain.trim().to_string(),
                                kind,
                                code,
                                enabled: true,
                            },
                        );
                        storage::save_data(&data);
                        if let Some(tab) = page_tab(&tabs, active_tab).and_then(|id| tabs.get(&id)) {
                            inject_matching_userscripts(tab, &data.userscripts);
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::ToggleUserscript { id } => {
                        if let Some(us) = data.userscripts.iter_mut().find(|u| u.id == id) {
                            us.enabled = !us.enabled;
                            storage::save_data(&data);
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::DeleteUserscript { id } => {
                        data.userscripts.retain(|u| u.id != id);
                        storage::save_data(&data);
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::SwitchWorkspace { name } => {
                        if data.workspaces.contains(&name) && name != active_workspace {
                            active_workspace = name;
                            let here = |id: &u32| {
                                tabs.get(id).is_some_and(|t| t.workspace == active_workspace)
                            };
                            let last = front_tabs.get(&active_workspace).copied().filter(here);
                            let first = || tab_order.iter().copied().find(here);
                            let next = match last.or_else(first) {
                                Some(id) => Some(id),
                                None => make_tab!(NEWTAB_URL),
                            };
                            if let Some(id) = next {
                                activate!(id);
                                wake_shown!();
                            }
                            relayout!();
                            focus_tab!();
                            sync!();
                        }
                    }
                    IpcCommand::AddWorkspace { name } => {
                        let name = name.trim().to_string();
                        if data.add_workspace(&name) {
                            storage::save_data(&data);
                            send!(IpcCommand::SwitchWorkspace { name });
                        } else {
                            toast(&chrome_webview, "A workspace needs a name that is not in use yet");
                        }
                    }
                    IpcCommand::EditWorkspace { name, new_name, color } => {
                        let new_name = new_name.trim().to_string();
                        if data.edit_workspace(&name, &new_name, &color) {
                            for tab in tabs.values_mut().filter(|t| t.workspace == name) {
                                tab.workspace.clone_from(&new_name);
                            }
                            for tab in closed_tabs.iter_mut().filter(|t| t.workspace == name) {
                                tab.workspace.clone_from(&new_name);
                            }
                            if let Some(front) = front_tabs.remove(&name) {
                                front_tabs.insert(new_name.clone(), front);
                            }
                            if active_workspace == name {
                                active_workspace = new_name;
                            }
                            data.session =
                                session_tabs(&tabs, &tab_order, active_tab, &extra_ui.tab_groups);
                            storage::save_data(&data);
                        } else {
                            toast(&chrome_webview, "A workspace needs a name that is not in use yet");
                        }
                        sync!();
                    }
                    IpcCommand::DeleteWorkspace { name } => {
                        // The first workspace has no jar of its own and always stays.
                        let jar = data.workspace_info.get(&name).and_then(|w| w.jar.clone());
                        if let Some(jar) = jar {
                            #[cfg(target_os = "windows")]
                            {
                                // Only a page inside the profile can delete it.
                                let in_use = active_workspace.clone();
                                active_workspace.clone_from(&name);
                                let inside = tabs
                                    .values()
                                    .find(|t| t.jar.as_deref() == Some(&jar))
                                    .map(|t| t.id)
                                    .or_else(|| make_tab!("about:blank"));
                                active_workspace = in_use;
                                push.forget_profile(Some(&jar));
                                if let Some(tab) = inside.and_then(|id| tabs.get(&id)) {
                                    if !tab_events::delete_profile(&tab.webview) {
                                        toast(
                                            &chrome_webview,
                                            "Its sign-ins could not be deleted from this computer",
                                        );
                                    }
                                }
                            }
                            #[cfg(not(target_os = "windows"))]
                            let _ = jar;
                            if active_workspace == name {
                                let main = data.workspace_with_jar(None).cloned();
                                active_workspace = main.unwrap_or_default();
                                let here = |id: &u32| {
                                    tabs.get(id).is_some_and(|t| t.workspace == active_workspace)
                                };
                                let last = front_tabs.get(&active_workspace).copied().filter(here);
                                let first = || tab_order.iter().copied().find(here);
                                let next = match last.or_else(first) {
                                    Some(id) => Some(id),
                                    None => make_tab!(NEWTAB_URL),
                                };
                                if let Some(id) = next {
                                    activate!(id);
                                    wake_shown!();
                                }
                            }
                            let gone: Vec<u32> =
                                tabs.values().filter(|t| t.workspace == name).map(|t| t.id).collect();
                            for id in gone {
                                tab_order.retain(|&t| t != id);
                                if let Some(removed) = tabs.remove(&id) {
                                    discard_tab!(removed);
                                }
                                unsplit!(id);
                            }
                            closed_tabs.retain(|t| t.workspace != name);
                            front_tabs.remove(&name);
                            data.workspaces.retain(|w| *w != name);
                            data.workspace_info.remove(&name);
                            data.session =
                                session_tabs(&tabs, &tab_order, active_tab, &extra_ui.tab_groups);
                            storage::save_data(&data);
                            relayout!();
                            focus_tab!();
                            sync!();
                        }
                    }
                    IpcCommand::OpenPage { page } => {
                        let Some(url) = pages::typed(&pages::address(&page)) else { return };
                        let Some(active) = tabs.get(&active_tab) else { return };
                        let open = tab_order.iter().copied().find(|id| {
                            tabs.get(id).is_some_and(|t| t.workspace == active_workspace && t.url == url)
                        });
                        if active.url == url {
                            focus_tab!();
                        } else if active.is_own_page() || active.url == NEWTAB_URL {
                            send!(IpcCommand::Navigate { url });
                        } else if let Some(id) = open {
                            send!(IpcCommand::SwitchTab { id });
                        } else {
                            // Beside the tab in use, where closing it leads back to.
                            let partner = split_tab;
                            let before = active_tab;
                            if let Some(id) = make_tab!(&url) {
                                let end = [Some(before), partner]
                                    .iter()
                                    .flatten()
                                    .filter_map(|t| tab_order.iter().position(|o| o == t))
                                    .max()
                                    .map_or(tab_order.len(), |at| at + 1);
                                let next = tab_order.get(end).copied().filter(|&t| t != id);
                                move_tab(&mut tab_order, id, next);
                                arrange_tabs!();
                                activate!(id);
                                relayout!();
                                focus_tab!();
                                sync!();
                            }
                        }
                    }
                    IpcCommand::SetPageTab { id } => {
                        if tabs.get(&id).is_some_and(|t| !t.is_own_page()) {
                            if let Some(tab) = tabs.get_mut(&active_tab).filter(|t| t.is_own_page()) {
                                tab.opener = Some(id);
                                extra_ui.site_local_storage.clear();
                                extra_ui.site_cookies.clear();
                            }
                            // It has to be awake for the tools to reach it.
                            wake_tab!(id);
                            relayout!();
                            sync!();
                        }
                    }
                    IpcCommand::ShowPageTab => {
                        if let Some(id) = page_tab(&tabs, active_tab) {
                            send!(IpcCommand::SwitchTab { id });
                        }
                    }
                    IpcCommand::TranslatePage { id, from, to, download } => {
                        let Some(tab) = tabs.get(&id).filter(|tab| !is_instant(&tab.url)) else { return };
                        match translate::way(&from, &to) {
                            translate::Way::Ready(models) => {
                                if data.settings.translate_to != to {
                                    data.settings.translate_to.clone_from(&to);
                                    storage::save_data(&data);
                                }
                                show_translation!(id, translate::Translation { from, to, models, token: None });
                            }
                            translate::Way::Unknown => toast(&chrome_webview, "Zivar cannot translate between these languages"),
                            translate::Way::Missing(_) if language_download => {
                                toast(&chrome_webview, "Another language is downloading now. Try again when it is over.");
                            }
                            translate::Way::Missing(bytes) if !download => {
                                show_translate_step(&chrome_webview, serde_json::json!({
                                    "tab": id, "step": "ask", "from": from, "to": to, "bytes": bytes,
                                }));
                            }
                            translate::Way::Missing(_) => {
                                language_download = true;
                                let (proxy, address) = (proxy.clone(), tab.url.clone());
                                let _ = proxy.send_event(UserEvent::LanguageProgress { tab: id, from: from.clone(), to: to.clone(), percent: 0 });
                                std::thread::spawn(move || {
                                    let last = std::cell::Cell::new(0);
                                    let result = translate::install(&from, &to, &|percent| {
                                        if last.replace(percent) != percent {
                                            let _ = proxy.send_event(UserEvent::LanguageProgress { tab: id, from: from.clone(), to: to.clone(), percent });
                                        }
                                    });
                                    let _ = proxy.send_event(UserEvent::LanguageReady { tab: id, address, from, to, result });
                                });
                            }
                        }
                    }
                    IpcCommand::ShowOriginal { id } => {
                        if let Some(tab) = tabs.get_mut(&id) {
                            tab.translation = None;
                            run_quietly(&tab.webview, translate::STOP_JS);
                        }
                        sync!();
                    }
                    IpcCommand::Translated { id, token, batch, lines } => {
                        let shown = |tab: &&Tab| tab.translation.as_ref().is_some_and(|t| t.token == Some(token));
                        if let Some(tab) = tabs.get(&id).filter(shown) {
                            run_quietly(&tab.webview, &translate::answer_script(token, batch, &lines));
                        }
                    }
                    IpcCommand::ListLanguages => tell_languages(&chrome_webview, None),
                    IpcCommand::RemoveLanguages => {
                        if language_download {
                            tell_languages(&chrome_webview, Some("Another language is downloading now. Try again when it is over.".into()));
                        } else {
                            let proxy = proxy.clone();
                            std::thread::spawn(move || {
                                let _ = proxy.send_event(UserEvent::LanguagesRemoved(translate::remove()));
                            });
                        }
                    }
                    IpcCommand::ListTools => tell_tools(&chrome_webview, None, None),
                    // No question has this number, so only the page about Zivar follows it.
                    IpcCommand::InstallTools => install_tools(&proxy, 0),
                    IpcCommand::RemoveTools => {
                        if downloads.iter().any(|d| d.video && d.state == downloads::ACTIVE) {
                            tell_tools(&chrome_webview, None, Some("A video is downloading now. Try again when it is over.".into()));
                        } else {
                            let proxy = proxy.clone();
                            std::thread::spawn(move || {
                                let _ = proxy.send_event(UserEvent::ToolsRemoved(video_tools::remove()));
                            });
                        }
                    }
                    IpcCommand::UpdateInstall => {
                        let update_proxy = proxy.clone();
                        update::start(move |state| {
                            let _ = update_proxy.send_event(UserEvent::Update(state));
                        });
                    }
                    IpcCommand::Restart => {
                        #[cfg(target_os = "windows")]
                        {
                            restarting = true;
                            quit!();
                            // Running downloads can hold back the first try.
                            restarting = quitting;
                        }
                    }
                    IpcCommand::OpenReleases => {
                        send!(IpcCommand::NewTab {
                            url: Some(update::RELEASES_PAGE.to_string()),
                            incognito: None,
                            group: None,
                        });
                    }
                    IpcCommand::Api { command } => {
                        #[cfg(target_os = "windows")]
                        if let api_client::Command::PickFile { target } = &command
                            && let Some(path) = downloads::pick_path(window.hwnd(), false)
                        {
                            let _ = proxy.send_event(UserEvent::ApiClient(
                                serde_json::json!({ "type": "file", "target": target, "path": path }),
                            ));
                        }
                        let api_proxy = proxy.clone();
                        api_client
                            .get_or_insert_with(|| api_client::ApiClient::new(storage::app_data_dir()))
                            .handle(command, move |message| {
                                let _ = api_proxy.send_event(UserEvent::ApiClient(message));
                            });
                    }
                    IpcCommand::PickColor => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            let _ = tab.webview.focus();
                            let script = r#"
(function(){
  if (window.__zvPickCleanup) { window.__zvPickCleanup(); return; }
  const toHex = (rgb) => {
    const m = rgb && rgb.match(/\d+/g);
    if (!m || m.length < 3) return '#000000';
    return '#' + m.slice(0, 3).map(n => Number(n).toString(16).padStart(2, '0')).join('').toUpperCase();
  };
  const getVisibleBg = (el) => {
    let cur = el;
    while (cur && cur.nodeType === 1) {
      const bg = getComputedStyle(cur).backgroundColor;
      if (bg && bg !== 'rgba(0, 0, 0, 0)' && bg !== 'transparent') return toHex(bg);
      cur = cur.parentElement;
    }
    return '#FFFFFF';
  };
  const style = document.createElement('style');
  style.id = '__zv_pick_cursor';
  style.textContent = '* { cursor: crosshair !important; }';
  (document.head || document.documentElement).appendChild(style);

  const hud = document.createElement('div');
  hud.id = '__zv_pick_hud';
  hud.style.cssText = 'position:fixed;z-index:2147483647;pointer-events:none;background:#161618;color:#f1f1f4;border:1px solid #33b5e5;border-radius:7px;padding:7px 10px;font:11px/1.5 Consolas,monospace;box-shadow:0 8px 20px rgba(0,0,0,0.45);display:flex;flex-direction:column;gap:4px;';
  document.body.appendChild(hud);

  const showToast = (hex, label) => {
    let t = document.getElementById('__zv_toast');
    if (t) t.remove();
    t = document.createElement('div');
    t.id = '__zv_toast';
    t.style.cssText = 'position:fixed;bottom:18px;right:18px;z-index:2147483647;background:#19191c;color:#f1f1f4;border:1px solid #33b5e5;border-radius:8px;padding:9px 14px;font:12px Segoe UI,sans-serif;display:flex;align-items:center;gap:8px;box-shadow:0 8px 20px rgba(0,0,0,0.45);';
    const sw = document.createElement('span');
    sw.style.cssText = 'width:14px;height:14px;border-radius:4px;border:1px solid #555;background:' + hex;
    t.appendChild(sw);
    t.appendChild(document.createTextNode(label + ': ' + hex + tr(" (copied)")));
    document.body.appendChild(t);
    setTimeout(() => t.remove(), 3500);
  };

  let curBg = '#000000', curFg = '#FFFFFF';
  const onMove = (e) => {
    const el = e.target;
    if (!el || el === hud) return;
    curBg = getVisibleBg(el);
    curFg = toHex(getComputedStyle(el).color);
    hud.innerHTML = `<div style="display:flex;align-items:center;gap:6px;"><span style="width:12px;height:12px;border-radius:3px;border:1px solid #555;background:${curBg}"></span><span>BG: <b>${curBg}</b></span><span style="width:12px;height:12px;border-radius:3px;border:1px solid #555;background:${curFg};margin-left:6px;"></span><span>Text: <b>${curFg}</b></span></div><div style="color:#93939d;font-size:10px;">Click: BG · Shift+Click: Text · Esc: Cancel</div>`;
    hud.style.left = Math.min(e.clientX + 16, window.innerWidth - 260) + 'px';
    hud.style.top = Math.min(e.clientY + 16, window.innerHeight - 64) + 'px';
  };
  const cleanup = () => {
    document.removeEventListener('mousemove', onMove, true);
    document.removeEventListener('click', onClick, true);
    document.removeEventListener('keydown', onKey, true);
    style.remove();
    hud.remove();
    window.__zvPickCleanup = null;
  };
  const onClick = (e) => {
    e.preventDefault();
    e.stopPropagation();
    const chosen = e.shiftKey ? curFg : curBg;
    const label = e.shiftKey ? tr("Text") : tr("Color");
    // navigator.clipboard is missing on http pages.
    addEventListener('copy', (c) => {
      c.preventDefault();
      c.stopImmediatePropagation();
      c.clipboardData.setData('text/plain', chosen);
    }, { capture: true, once: true });
    document.execCommand('copy');
    cleanup();
    showToast(chosen, label);
  };
  const onKey = (e) => { if (e.key === 'Escape') cleanup(); };
  document.addEventListener('mousemove', onMove, true);
  document.addEventListener('click', onClick, true);
  document.addEventListener('keydown', onKey, true);
  window.__zvPickCleanup = cleanup;
})();
"#;
                            let _ = tab.webview.evaluate_script(&lang::script(script));
                        }
                    }
                    IpcCommand::ToggleFontInspector => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            let _ = tab.webview.focus();
                            let script = r#"
(function(){
  if (window.__zvFontCleanup) { window.__zvFontCleanup(); return; }
  const toHex = (rgb) => {
    const m = rgb && rgb.match(/\d+/g);
    if (!m || m.length < 3) return rgb || '';
    return '#' + m.slice(0, 3).map(n => Number(n).toString(16).padStart(2, '0')).join('').toUpperCase();
  };
  const style = document.createElement('style');
  style.id = '__zv_font_cursor';
  style.textContent = '* { cursor: crosshair !important; }';
  (document.head || document.documentElement).appendChild(style);

  const hud = document.createElement('div');
  hud.id = '__zv_font_hud';
  hud.style.cssText = 'position:fixed;z-index:2147483647;pointer-events:none;background:#161618;color:#f1f1f4;border:1px solid #33b5e5;border-radius:7px;padding:8px 10px;font:11px/1.5 Consolas,monospace;box-shadow:0 8px 20px rgba(0,0,0,0.45);max-width:340px;';
  document.body.appendChild(hud);
  let lastEl = null;
  let lastCss = '';
  const onMove = (e) => {
    const el = e.target;
    if (!el || el === hud) return;
    if (lastEl) lastEl.style.outline = lastEl.__zvOrigOutline || '';
    el.__zvOrigOutline = el.style.outline;
    el.style.outline = '1px solid #33b5e5';
    lastEl = el;
    const cs = getComputedStyle(el);
    const hex = toHex(cs.color);
    lastCss = `font-family: ${cs.fontFamily};\nfont-size: ${cs.fontSize};\nfont-weight: ${cs.fontWeight};\nline-height: ${cs.lineHeight};\ncolor: ${hex};`;
    hud.innerHTML = `<div style="color:#33b5e5;font-weight:700;">&lt;${el.tagName.toLowerCase()}&gt;</div><div>font: ${cs.fontFamily}</div><div>size: ${cs.fontSize} · weight: ${cs.fontWeight} · line: ${cs.lineHeight}</div><div style="display:flex;align-items:center;gap:6px;">color: <span style="width:10px;height:10px;border-radius:2px;border:1px solid #555;background:${hex}"></span> ${hex}</div><div style="color:#93939d;font-size:10px;margin-top:3px;">Click: Copy CSS · Esc: Exit</div>`;
    hud.style.left = Math.min(e.clientX + 14, window.innerWidth - 350) + 'px';
    hud.style.top = Math.min(e.clientY + 14, window.innerHeight - 130) + 'px';
  };
  const cleanup = () => {
    document.removeEventListener('mousemove', onMove, true);
    document.removeEventListener('click', onClick, true);
    document.removeEventListener('keydown', onKey, true);
    if (lastEl) lastEl.style.outline = lastEl.__zvOrigOutline || '';
    style.remove();
    hud.remove();
    window.__zvFontCleanup = null;
  };
  const onClick = (e) => {
    e.preventDefault();
    e.stopPropagation();
    // navigator.clipboard is missing on http pages.
    addEventListener('copy', (c) => {
      c.preventDefault();
      c.stopImmediatePropagation();
      c.clipboardData.setData('text/plain', lastCss);
    }, { capture: true, once: true });
    document.execCommand('copy');
    cleanup();
    const t = document.createElement('div');
    t.style.cssText = 'position:fixed;bottom:18px;right:18px;z-index:2147483647;background:#19191c;color:#f1f1f4;border:1px solid #33b5e5;border-radius:8px;padding:9px 14px;font:12px Segoe UI,sans-serif;';
    t.textContent = tr("Font CSS copied to clipboard");
    document.body.appendChild(t);
    setTimeout(() => t.remove(), 2500);
  };
  const onKey = (e) => { if (e.key === 'Escape') cleanup(); };
  document.addEventListener('mousemove', onMove, true);
  document.addEventListener('click', onClick, true);
  document.addEventListener('keydown', onKey, true);
  window.__zvFontCleanup = cleanup;
})();
"#;
                            let _ = tab.webview.evaluate_script(&lang::script(script));
                        }
                    }
                    IpcCommand::GenerateQr => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            if let Ok(code) = QrCode::new(tab.url.as_bytes()) {
                                let svg_str = code
                                    .render::<svg::Color>()
                                    .min_dimensions(180, 180)
                                    .dark_color(svg::Color("#f1f1f4"))
                                    .light_color(svg::Color("#161618"))
                                    .build();
                                if let (Ok(svg_json), Ok(url_json)) = (
                                    serde_json::to_string(&svg_str),
                                    serde_json::to_string(&tab.url),
                                ) {
                                    let script = format!(
                                        "if(window.onQrGenerated) window.onQrGenerated({svg_json}, {url_json});"
                                    );
                                    let _ = chrome_webview.evaluate_script(&script);
                                }
                            }
                        }
                    }
                    IpcCommand::HashText { algo, text } => {
                        let hex = hash_hex(&algo, &text);
                        let _ = chrome_webview.evaluate_script(&format!(
                            "window.onTextHashed({}, \"{hex}\");",
                            serde_json::json!(algo)
                        ));
                    }
                    IpcCommand::CaptureScreenshot => {
                        let pos = window.outer_position().unwrap_or_default();
                        let sz = window.outer_size();
                        let out_path = storage::downloads_dir()
                            .join(format!("Zivar-Screenshot-{}.png", storage::now_secs()));
                        let out_str = out_path.to_string_lossy().to_string();
                        let shot_proxy = proxy.clone();
                        std::thread::spawn(move || {
                            #[cfg(target_os = "windows")]
                            let ok = {
                                use std::os::windows::process::CommandExt;
                                let ps = format!(
                                    "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $bmp = New-Object System.Drawing.Bitmap({}, {}); $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen({}, {}, 0, 0, $bmp.Size); $bmp.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); $g.Dispose(); $bmp.Dispose()",
                                    sz.width.max(1),
                                    sz.height.max(1),
                                    pos.x,
                                    pos.y,
                                    out_str.replace('\'', "''")
                                );
                                std::process::Command::new("powershell")
                                    .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
                                    .creation_flags(0x0800_0000)
                                    .status()
                                    .is_ok_and(|s| s.success())
                            };
                            #[cfg(target_os = "macos")]
                            let ok = {
                                let rect = format!("{},{},{},{}", pos.x, pos.y, sz.width.max(1), sz.height.max(1));
                                std::process::Command::new("screencapture")
                                    .args(["-x", "-R", &rect, &out_str])
                                    .status()
                                    .is_ok_and(|s| s.success())
                            };
                            #[cfg(target_os = "linux")]
                            let ok = {
                                let _ = (pos, sz);
                                std::process::Command::new("scrot")
                                    .args(["-u", &out_str])
                                    .status()
                                    .is_ok_and(|s| s.success())
                                    || std::process::Command::new("grim")
                                        .arg(&out_str)
                                        .status()
                                        .is_ok_and(|s| s.success())
                                    || std::process::Command::new("gnome-screenshot")
                                        .args(["-w", "-f", &out_str])
                                        .status()
                                        .is_ok_and(|s| s.success())
                            };
                            let msg = if ok {
                                format!("Saved screenshot: {out_str}")
                            } else {
                                "Screenshot capture failed".to_string()
                            };
                            let _ = shot_proxy.send_event(UserEvent::ScreenshotDone(msg));
                        });
                    }
                    IpcCommand::InspectSiteStorage => {
                        if let Some(tab) = page_tab(&tabs, active_tab).and_then(|id| tabs.get(&id)) {
                            let script = r#"
(function(){
  try {
    const ls = [];
    for (let i = 0; i < localStorage.length; i++) {
      const k = localStorage.key(i);
      ls.push([k, localStorage.getItem(k) || '']);
    }
    const cookies = document.cookie ? document.cookie.split(';').map(c => {
      const idx = c.indexOf('=');
      if (idx < 0) return [c.trim(), ''];
      return [c.slice(0, idx).trim(), c.slice(idx + 1).trim()];
    }).filter(p => p[0]) : [];
    if (window.ipc && window.ipc.postMessage) {
      window.ipc.postMessage(JSON.stringify({ type: 'site_storage', local_storage: ls, cookies: cookies }));
    }
  } catch (_) {}
})();
"#;
                            let _ = tab.webview.evaluate_script(script);
                        }
                    }
                    IpcCommand::SetSiteStorage { kind, key, value } => {
                        if let Some(tab) = page_tab(&tabs, active_tab).and_then(|id| tabs.get(&id)) {
                            if let (Ok(k_json), Ok(v_json)) =
                                (serde_json::to_string(&key), serde_json::to_string(&value))
                            {
                                let script = if kind == "cookie" {
                                    format!("document.cookie = {k_json} + '=' + {v_json} + ';path=/';")
                                } else {
                                    format!("localStorage.setItem({k_json}, {v_json});")
                                };
                                let _ = tab.webview.evaluate_script(&script);
                                let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::InspectSiteStorage));
                            }
                        }
                    }
                    IpcCommand::DeleteSiteStorage { kind, key } => {
                        if let Some(tab) = page_tab(&tabs, active_tab).and_then(|id| tabs.get(&id)) {
                            if let Ok(k_json) = serde_json::to_string(&key) {
                                let script = if kind == "cookie" {
                                    format!("document.cookie = {k_json} + '=;expires=Thu, 01 Jan 1970 00:00:00 GMT;path=/';")
                                } else {
                                    format!("localStorage.removeItem({k_json});")
                                };
                                let _ = tab.webview.evaluate_script(&script);
                                let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::InspectSiteStorage));
                            }
                        }
                    }
                    IpcCommand::UnlockVault { master, stay } => {
                        match extra_ui.open_vault(master, stay) {
                            Ok(()) => {
                                sync!();
                                after_unlock!();
                                // The person was about to pick a login.
                                show_fill!(false);
                            }
                            Err(problem) => {
                                if let Ok(problem) = serde_json::to_string(&problem) {
                                    let _ = chrome_webview.evaluate_script(&format!("window.onVaultProblem({problem});"));
                                }
                            }
                        }
                    }
                    IpcCommand::SetVaultStay { stay } => {
                        if stay {
                            let kept = extra_ui.vault_master.as_deref().map(vault::stay_open);
                            if let Some(Err(problem)) = kept {
                                toast(&chrome_webview, &problem);
                            }
                        } else {
                            vault::ask_again();
                        }
                        extra_ui.vault_stays_open = vault::stays_open();
                        sync!();
                    }
                    IpcCommand::AnswerLogin { id, answer } => {
                        let Some(at) = logins.asks.iter().position(|ask| ask.id == id) else { return };
                        let host = logins.asks[at].host.clone();
                        match answer {
                            LoginAnswer::Save { username, master, stay } => {
                                let was_locked = !extra_ui.vault_unlocked;
                                let opened = match master {
                                    Some(master) if was_locked => extra_ui.open_vault(master, stay),
                                    None if was_locked => Err("Enter your master password".to_string()),
                                    _ => Ok(()),
                                };
                                let saved = opened.and_then(|()| {
                                    let mut entries = extra_ui.vault_entries.clone();
                                    let password = &logins.asks[at].password;
                                    let change = fill::save(&mut entries, &host, username.trim(), password);
                                    vault::save_vault(extra_ui.vault_master.as_deref().unwrap_or_default(), &entries)?;
                                    extra_ui.vault_entries = entries;
                                    Ok(change)
                                });
                                match saved {
                                    Ok(change) => {
                                        logins.asks.remove(at);
                                        let done = if matches!(change, fill::Change::Update(_)) { "Password updated" } else { "Password saved" };
                                        toast(&chrome_webview, &format!("{done} for {host}"));
                                    }
                                    Err(problem) => {
                                        if let Ok(problem) = serde_json::to_string(&problem) {
                                            let _ = chrome_webview.evaluate_script(&format!("window.onVaultProblem({problem});"));
                                        }
                                        return;
                                    }
                                }
                                if was_locked {
                                    after_unlock!();
                                }
                            }
                            LoginAnswer::Later => {
                                logins.asks.remove(at);
                            }
                            LoginAnswer::Never => {
                                logins.asks.remove(at);
                                fill::skip(&mut data.never_save, &host);
                                storage::save_data(&data);
                            }
                        }
                        show_login_asks!();
                        sync!();
                        focus_tab!();
                    }
                    IpcCommand::FillLogin { id } => {
                        if let Some(field) = fill_field.take() {
                            let entry = extra_ui.logins().and_then(|entries| {
                                fill::logins(entries, &field.site).into_iter().find(|e| e.id == id)
                            });
                            if let (Some(entry), Some(tab)) = (entry, tabs.get(&field.tab).filter(|t| may_fill!(t))) {
                                let _ = tab.webview.focus();
                                let _ = tab.webview.evaluate_script(&fill::login_script(entry, &field.site, false));
                            }
                        }
                    }
                    IpcCommand::FillProfile { id } => {
                        if let Some(field) = fill_field.take() {
                            let profile = data.profiles.iter().find(|p| p.id == id);
                            if let (Some(profile), Some(tab)) = (profile, tabs.get(&field.tab).filter(|t| may_fill!(t))) {
                                let _ = tab.webview.focus();
                                let _ = tab.webview.evaluate_script(&fill::profile_script(profile, &field.kinds, &field.site));
                            }
                        }
                    }
                    IpcCommand::CloseFill => {
                        if let Some(tab) = fill_field.take().and_then(|field| tabs.get(&field.tab)) {
                            let _ = tab.webview.focus();
                        }
                    }
                    IpcCommand::ForgetFill => fill_field = None,
                    IpcCommand::SaveProfile { profile } => {
                        fill::save_profile(&mut data.profiles, profile);
                        storage::save_data(&data);
                        let has_any = !data.profiles.is_empty();
                        if fill::HAS_PROFILES.swap(has_any, Ordering::Relaxed) != has_any {
                            for tab in tabs.values() {
                                set_general_autofill(&tab.webview, !has_any);
                            }
                        }
                        sync!();
                    }
                    IpcCommand::AllowSaving { host } => {
                        data.never_save.retain(|skipped| *skipped != host);
                        storage::save_data(&data);
                        sync!();
                    }
                    IpcCommand::SetPasswordSettings { offer, fill } => {
                        data.settings.offer_passwords = offer;
                        data.settings.fill_passwords = fill;
                        storage::save_data(&data);
                        sync!();
                    }
                    IpcCommand::LockVault => {
                        extra_ui.vault_unlocked = false;
                        extra_ui.vault_master = None;
                        vault::forget_key();
                        extra_ui.vault_entries.clear();
                        vault::ask_again();
                        extra_ui.vault_stays_open = false;
                        close_fill!();
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::AddVaultEntry {
                        domain,
                        username,
                        password,
                    } => {
                        if let Some(master) = &extra_ui.vault_master {
                            let next_id = extra_ui
                                .vault_entries
                                .iter()
                                .map(|e| e.id)
                                .max()
                                .unwrap_or(0)
                                + 1;
                            extra_ui.vault_entries.insert(
                                0,
                                vault::VaultEntry {
                                    id: next_id,
                                    domain: domain.trim().to_string(),
                                    username,
                                    password,
                                },
                            );
                            let _ = vault::save_vault(master, &extra_ui.vault_entries);
                            sync_chrome_ui(
                                &chrome_webview,
                                &tabs,
                                &tab_order,
                                active_tab,
                                split_tab,
                                &data,
                                &downloads,
                                &active_workspace,
                                &dev_logs,
                                &extra_ui,
                                &viewport_preset,
                                blocked_count,
                            );
                        }
                    }
                    IpcCommand::DeleteVaultEntry { id } => {
                        if let Some(master) = &extra_ui.vault_master {
                            extra_ui.vault_entries.retain(|e| e.id != id);
                            let _ = vault::save_vault(master, &extra_ui.vault_entries);
                            sync_chrome_ui(
                                &chrome_webview,
                                &tabs,
                                &tab_order,
                                active_tab,
                                split_tab,
                                &data,
                                &downloads,
                                &active_workspace,
                                &dev_logs,
                                &extra_ui,
                                &viewport_preset,
                                blocked_count,
                            );
                        }
                    }
                    IpcCommand::AutofillVault { id } => {
                        let entry = extra_ui.logins().and_then(|e| e.iter().find(|e| e.id == id));
                        if let (Some(entry), Some(tab)) = (entry, tabs.get(&active_tab)) {
                            match tab.webview.url().ok().and_then(|url| fill::Site::of(&url)) {
                                Some(site) if fill::belongs(entry, &site) => {
                                    let _ = tab.webview.evaluate_script(&fill::login_script(entry, &site, false));
                                }
                                _ => toast(&chrome_webview, &format!("This login is for {}. Open that website first.", entry.domain)),
                            }
                        }
                    }
                    IpcCommand::NewContainerTab { container, url } => {
                        let color = data
                            .containers
                            .iter()
                            .find(|c| c.name == container)
                            .map(|c| c.color.clone())
                            .unwrap_or_else(|| "#33b5e5".to_string());
                        let target = url
                            .as_deref()
                            .map(|u| normalize_url(u, &data.settings.search_engine))
                            .unwrap_or_else(|| NEWTAB_URL.to_string());
                        let (ctx, profile) =
                            jar_context(Some(&container), &mut normal_ctx, &mut container_contexts);
                        let id = next_tab_id;
                        next_tab_id += 1;
                        let sz = window.inner_size().to_logical::<f64>(window.scale_factor());
                        let (_, c_rect, _) = compute_rects(
                            sz.width,
                            sz.height,
                            &data.settings,
                            chrome_height,
                            split_tab.is_some(),
                            &viewport_preset,
                        );
                        if let Ok(mut tab) = create_tab(
                            id,
                            &target,
                            false,
                            &window,
                            c_rect,
                            &proxy,
                            ctx,
                            &adblock_flag,
                            data.settings.force_dark_mode,
                            &next_download_id,
                            &data.settings.user_agent,
                            profile.as_deref(),
                            None,
                            true,
                        ) {
                            tab.workspace = active_workspace.clone();
                            tab.container = Some(container);
                            tab.jar = tab.container.clone();
                            tab.container_color = Some(color);
                            tabs.insert(id, tab);
                            tab_order.push(id);
                            activate!(id);
                            apply_layout(
                                &window,
                                &chrome_webview,
                                &tabs,
                                &tab_order,
                                active_tab,
                                split_tab,
                                &data.settings,
                                chrome_height,
                                &viewport_preset,
                            );
                            sync_chrome_ui(
                                &chrome_webview,
                                &tabs,
                                &tab_order,
                                active_tab,
                                split_tab,
                                &data,
                                &downloads,
                                &active_workspace,
                                &dev_logs,
                                &extra_ui,
                                &viewport_preset,
                                blocked_count,
                            );
                        }
                    }
                    IpcCommand::AddContainer { name, color } => {
                        let clean = name.trim().to_string();
                        if data.is_container_name_free(&clean) {
                            data.containers.push(storage::Container { name: clean, color });
                            storage::save_data(&data);
                            sync_chrome_ui(
                                &chrome_webview,
                                &tabs,
                                &tab_order,
                                active_tab,
                                split_tab,
                                &data,
                                &downloads,
                                &active_workspace,
                                &dev_logs,
                                &extra_ui,
                                &viewport_preset,
                                blocked_count,
                            );
                        }
                    }
                    IpcCommand::DeleteContainer { name } => {
                        data.containers.retain(|c| c.name != name);
                        #[cfg(target_os = "windows")]
                        push.forget_profile(Some(&name));
                        storage::save_data(&data);
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::ToggleBookmarksBar => {
                        data.settings.show_bookmarks_bar = !data.settings.show_bookmarks_bar;
                        storage::save_data(&data);
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::SetToolbarTools { tools } => {
                        data.settings.toolbar_tools = tools;
                        storage::save_data(&data);
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::DuplicateTab { id } => {
                        if let Some(src) = tabs.get(&id) {
                            let url = src.url.clone();
                            let incog = src.incognito;
                            let ws = src.workspace.clone();
                            let ctr = src.container.clone();
                            let ctr_color = src.container_color.clone();
                            let group = src.group;
                            let new_id = next_tab_id;
                            next_tab_id += 1;
                            let sz = window.inner_size().to_logical::<f64>(window.scale_factor());
                            let (_, c_rect, _) = compute_rects(
                                sz.width,
                                sz.height,
                                &data.settings,
                                chrome_height,
                                split_tab.is_some(),
                                &viewport_preset,
                            );
                            let jar = src.jar.clone();
                            let (ctx, profile) = if incog {
                                (&mut incognito_ctx, None)
                            } else {
                                jar_context(jar.as_deref(), &mut normal_ctx, &mut container_contexts)
                            };
                            if let Ok(mut tab) = create_tab(
                                new_id,
                                &url,
                                incog,
                                &window,
                                c_rect,
                                &proxy,
                                ctx,
                                &adblock_flag,
                                data.settings.force_dark_mode,
                                &next_download_id,
                                &data.settings.user_agent,
                                profile.as_deref(),
                                None,
                                true,
                            ) {
                                tab.workspace = ws;
                                tab.container = ctr;
                                tab.jar = jar;
                                tab.container_color = ctr_color;
                                tab.group = group;
                                tabs.insert(new_id, tab);
                                tab_order.push(new_id);
                                arrange_tabs!();
                                activate!(new_id);
                                apply_layout(
                                    &window,
                                    &chrome_webview,
                                    &tabs,
                                    &tab_order,
                                    active_tab,
                                    split_tab,
                                    &data.settings,
                                    chrome_height,
                                    &viewport_preset,
                                );
                                sync_chrome_ui(
                                    &chrome_webview,
                                    &tabs,
                                    &tab_order,
                                    active_tab,
                                    split_tab,
                                    &data,
                                    &downloads,
                                    &active_workspace,
                                    &dev_logs,
                                    &extra_ui,
                                    &viewport_preset,
                                    blocked_count,
                                );
                            }
                        }
                    }
                    IpcCommand::CloseOtherTabs { id } => {
                        let target_ws = tabs
                            .get(&id)
                            .map(|t| t.workspace.clone())
                            .unwrap_or_else(|| active_workspace.clone());
                        let to_close: Vec<u32> = tab_order
                            .iter()
                            .copied()
                            .filter(|&tid| {
                                tid != id
                                    && tabs
                                        .get(&tid)
                                        .is_some_and(|t| !t.pinned && t.workspace == target_ws)
                            })
                            .collect();
                        for tid in to_close {
                            tab_order.retain(|&x| x != tid);
                            if let Some(removed) = tabs.remove(&tid) {
                                if !removed.incognito && removed.has_page && removed.url != NEWTAB_URL {
                                    closed_tabs.push(removed.session(&extra_ui.tab_groups));
                                }
                                discard_tab!(removed);
                            }
                            unsplit!(tid);
                        }
                        if id != active_tab && tabs.contains_key(&id) {
                            activate!(id);
                            send!(IpcCommand::SwitchTab { id });
                        }
                        apply_layout(
                            &window,
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data.settings,
                            chrome_height,
                            &viewport_preset,
                        );
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::MoveTabToWorkspace { id, workspace } => {
                        let source = tabs.get(&id).filter(|t| t.workspace != workspace);
                        if let Some(source) = source.filter(|_| data.workspaces.contains(&workspace)) {
                            let jar = data.jar(source.container.as_deref(), &workspace);
                            let stays = source.incognito || source.jar == jar;
                            unsplit!(id);
                            active_workspace = workspace;
                            let mut id = id;
                            if stays {
                                if let Some(tab) = tabs.get_mut(&id) {
                                    tab.workspace = active_workspace.clone();
                                    tab.group = None;
                                }
                            } else {
                                // A page cannot change its sign-ins, so it opens anew over there.
                                let (url, title) = (source.url.clone(), source.title.clone());
                                let (pinned, muted) = (source.pinned, source.muted);
                                if let Some(new_id) = make_tab!(&url) {
                                    if let Some(tab) = tabs.get_mut(&new_id) {
                                        (tab.title, tab.pinned, tab.muted) = (title, pinned, muted);
                                    }
                                    tab_order.retain(|&t| t != id);
                                    if let Some(removed) = tabs.remove(&id) {
                                        discard_tab!(removed);
                                    }
                                    id = new_id;
                                }
                                arrange_tabs!();
                            }
                            activate!(id);
                            wake_shown!();
                            apply_layout(
                                &window,
                                &chrome_webview,
                                &tabs,
                                &tab_order,
                                active_tab,
                                split_tab,
                                &data.settings,
                                chrome_height,
                                &viewport_preset,
                            );
                            sync_chrome_ui(
                                &chrome_webview,
                                &tabs,
                                &tab_order,
                                active_tab,
                                split_tab,
                                &data,
                                &downloads,
                                &active_workspace,
                                &dev_logs,
                                &extra_ui,
                                &viewport_preset,
                                blocked_count,
                            );
                        }
                    }
                    IpcCommand::ToggleAlwaysOnTop => {
                        extra_ui.always_on_top = !extra_ui.always_on_top;
                        window.set_always_on_top(extra_ui.always_on_top);
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::TogglePip => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            let script = r#"
(async function(){
  const notify = (txt) => {
    let t = document.getElementById('__zv_toast');
    if (t) t.remove();
    t = document.createElement('div');
    t.id = '__zv_toast';
    t.style.cssText = 'position:fixed;bottom:18px;right:18px;z-index:2147483647;background:#19191c;color:#f1f1f4;border:1px solid #33b5e5;border-radius:8px;padding:9px 14px;font:12px Segoe UI,sans-serif;box-shadow:0 8px 20px rgba(0,0,0,0.45);';
    t.textContent = txt;
    document.body.appendChild(t);
    setTimeout(() => t.remove(), 2800);
  };
  try {
    if (document.pictureInPictureElement) {
      await document.exitPictureInPicture();
      notify(tr("Exited Picture-in-Picture"));
      return;
    }
    const vids = Array.from(document.querySelectorAll('video'));
    if (vids.length === 0) { notify(tr("No <video> element found on this page")); return; }
    const playing = vids.find(v => !v.paused && !v.ended && v.readyState > 2);
    const target = playing || vids.sort((a, b) => (b.clientWidth * b.clientHeight) - (a.clientWidth * a.clientHeight))[0];
    target.removeAttribute('disablePictureInPicture');
    target.disablePictureInPicture = false;
    await target.requestPictureInPicture();
    notify(tr("Picture-in-Picture active"));
  } catch (err) {
    notify(tr("PiP blocked by page gesture policy — click video once first"));
  }
})();
"#;
                            let _ = tab.webview.evaluate_script(&lang::script(script));
                        }
                    }
                    IpcCommand::ToggleMuteTab { id } => {
                        if let Some(tab) = tabs.get_mut(&id) {
                            tab.muted = !tab.muted;
                            apply_tab_mute(&tab.webview, tab.muted);
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::SleepTab { id } => {
                        if id != active_tab && Some(id) != split_tab {
                            if let Some(tab) = tabs.get_mut(&id) {
                                if !tab.sleeping && !is_instant(&tab.url) {
                                    tab.sleeping = true;
                                    tab.loading = false;
                                    let _ = tab.webview.load_url("about:blank");
                                    suspend_webview(&tab.webview);
                                }
                            }
                            sync_chrome_ui(
                                &chrome_webview,
                                &tabs,
                                &tab_order,
                                active_tab,
                                split_tab,
                                &data,
                                &downloads,
                                &active_workspace,
                                &dev_logs,
                                &extra_ui,
                                &viewport_preset,
                                blocked_count,
                            );
                        }
                    }
                    IpcCommand::SleepInactiveTabs => {
                        let mut count = 0u32;
                        for (&tid, tab) in tabs.iter_mut() {
                            if tid != active_tab && Some(tid) != split_tab {
                                if !tab.sleeping && !is_instant(&tab.url) {
                                    tab.sleeping = true;
                                    tab.loading = false;
                                    let _ = tab.webview.load_url("about:blank");
                                    count += 1;
                                }
                                suspend_webview(&tab.webview);
                            } else {
                                set_webview_low_memory(&tab.webview);
                            }
                        }
                        set_webview_low_memory(&chrome_webview);
                        trim_host_working_set();
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                        let msg = format!("Hibernated {count} tab(s) & trimmed WebView2 RAM");
                        if let Ok(msg_json) = serde_json::to_string(&msg) {
                            let _ = chrome_webview.evaluate_script(&format!(
                                "if(window.onToast) window.onToast({msg_json});"
                            ));
                        }
                    }
                    IpcCommand::ExportMarkdown => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            let script = r#"
(function(){
  const root = document.querySelector('article, main, [role="main"]') || document.body;
  const walk = (node) => {
    if (!node) return '';
    if (node.nodeType === 3) return node.nodeValue.replace(/\s+/g, ' ');
    if (node.nodeType !== 1) return '';
    const tag = node.tagName.toLowerCase();
    if (['script','style','noscript','svg','nav','footer','iframe'].includes(tag)) return '';
    if (tag === 'pre') return '\n```\n' + (node.innerText || '').trim() + '\n```\n\n';
    if (tag === 'code') return '`' + (node.innerText || '').trim() + '`';
    const inner = Array.from(node.childNodes).map(walk).join('');
    if (/^h[1-6]$/.test(tag)) return '\n' + '#'.repeat(Number(tag[1])) + ' ' + inner.trim() + '\n\n';
    if (tag === 'p' || tag === 'section') return inner.trim() ? inner.trim() + '\n\n' : '';
    if (tag === 'br') return '\n';
    if (tag === 'li') return '- ' + inner.trim() + '\n';
    if (tag === 'ul' || tag === 'ol') return '\n' + inner + '\n';
    if (tag === 'blockquote') return '\n> ' + inner.trim().replace(/\n/g, '\n> ') + '\n\n';
    if (tag === 'strong' || tag === 'b') return '**' + inner.trim() + '**';
    if (tag === 'em' || tag === 'i') return '*' + inner.trim() + '*';
    if (tag === 'a') {
      const href = node.href || '';
      const txt = inner.trim();
      return (txt && href && !href.startsWith('javascript:')) ? `[${txt}](${href})` : txt;
    }
    return inner;
  };
  const title = document.title || 'Untitled';
  const md = `# ${title}\n\n> Source: ${location.href}\n\n` + walk(root).replace(/\n{3,}/g, '\n\n').trim() + '\n';
  try { navigator.clipboard.writeText(md); } catch (_) {}
  if (window.ipc && window.ipc.postMessage) {
    window.ipc.postMessage(JSON.stringify({ type: 'markdown_export', title: title, markdown: md }));
  }
})();
"#;
                            let _ = tab.webview.evaluate_script(script);
                        }
                    }
                    IpcCommand::ApplyAudioFx {
                        volume,
                        bass,
                        mid,
                        treble,
                        compressor,
                    } => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            let vol = volume.clamp(0.0, 3.0);
                            let b = bass.clamp(-12.0, 12.0);
                            let m = mid.clamp(-12.0, 12.0);
                            let t = treble.clamp(-12.0, 12.0);
                            let comp = if compressor { "true" } else { "false" };
                            let script = format!(
                                r#"(function(){{
  const cfg = {{ vol: {vol}, bass: {b}, mid: {m}, treble: {t}, comp: {comp} }};
  window.__zvAudioCfg = cfg;
  const AC = window.AudioContext || window.webkitAudioContext;
  if (!AC) return;
  if (!window.__zvAudioCtx) {{
    const ctx = new AC();
    const bassNode = ctx.createBiquadFilter();
    bassNode.type = 'lowshelf';
    bassNode.frequency.value = 90;
    const midNode = ctx.createBiquadFilter();
    midNode.type = 'peaking';
    midNode.frequency.value = 1100;
    midNode.Q.value = 1.0;
    const trebleNode = ctx.createBiquadFilter();
    trebleNode.type = 'highshelf';
    trebleNode.frequency.value = 7500;
    const compNode = ctx.createDynamicsCompressor();
    const gainNode = ctx.createGain();
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 64;
    analyser.smoothingTimeConstant = 0.78;
    bassNode.connect(midNode);
    midNode.connect(trebleNode);
    trebleNode.connect(compNode);
    compNode.connect(gainNode);
    gainNode.connect(analyser);
    analyser.connect(ctx.destination);
    window.__zvAudioCtx = ctx;
    window.__zvAudioNodes = {{ bass: bassNode, mid: midNode, treble: trebleNode, comp: compNode, gain: gainNode, analyser: analyser }};
    if (!window.__zvVizTimer) {{
      const buf = new Uint8Array(analyser.frequencyBinCount);
      window.__zvVizTimer = setInterval(() => {{
        if (!window.ipc || !window.ipc.postMessage) return;
        analyser.getByteFrequencyData(buf);
        let sum = 0;
        const bins = [];
        for (let i = 0; i < 16; i++) {{
          const v = buf[i] || 0;
          sum += v;
          bins.push(v);
        }}
        if (sum > 8) {{
          window.ipc.postMessage(JSON.stringify({{ type: 'audio_spectrum', bins }}));
        }}
      }}, 95);
    }}
  }}
  const ctx = window.__zvAudioCtx;
  const n = window.__zvAudioNodes;
  if (ctx.state === 'suspended') {{ ctx.resume().catch(()=>{{}}); }}
  n.bass.gain.setTargetAtTime(cfg.bass, ctx.currentTime, 0.03);
  n.mid.gain.setTargetAtTime(cfg.mid, ctx.currentTime, 0.03);
  n.treble.gain.setTargetAtTime(cfg.treble, ctx.currentTime, 0.03);
  n.gain.gain.setTargetAtTime(cfg.vol, ctx.currentTime, 0.03);
  n.comp.threshold.setTargetAtTime(cfg.comp ? -24 : -4, ctx.currentTime, 0.04);
  n.comp.ratio.setTargetAtTime(cfg.comp ? 8 : 3, ctx.currentTime, 0.04);
  n.comp.knee.setTargetAtTime(cfg.comp ? 24 : 10, ctx.currentTime, 0.04);

  const hookMedia = () => {{
    document.querySelectorAll('video, audio').forEach((el) => {{
      if (el.__zvAudioHooked) return;
      try {{
        const src = ctx.createMediaElementSource(el);
        src.connect(n.bass);
        el.__zvAudioHooked = true;
      }} catch (_) {{}}
    }});
  }};
  hookMedia();
  if (!window.__zvAudioObs) {{
    window.__zvAudioObs = new MutationObserver(hookMedia);
    if (document.documentElement) window.__zvAudioObs.observe(document.documentElement, {{ childList: true, subtree: true }});
  }}
}})();"#
                            );
                            let _ = tab.webview.evaluate_script(&script);
                        }
                    }
                    IpcCommand::SetVideoSpeed { rate } => {
                        let r = rate.clamp(0.25, 4.0);
                        if let Some(tab) = tabs.get(&active_tab) {
                            let script = format!(
                                r#"(function(){{
  const vids = document.querySelectorAll('video, audio');
  vids.forEach(v => {{ v.playbackRate = {r}; }});
  let t = document.getElementById('__zv_toast');
  if (t) t.remove();
  t = document.createElement('div');
  t.id = '__zv_toast';
  t.style.cssText = 'position:fixed;bottom:18px;right:18px;z-index:2147483647;background:#10161f;color:#edf4fa;border:1px solid #33b5e5;border-radius:8px;padding:8px 14px;font:12px Segoe UI,sans-serif;box-shadow:0 8px 20px rgba(0,0,0,0.45);';
  t.textContent = vids.length ? tr("Playback Speed: ") + '{r}x' : tr("No media element found on page");
  document.body.appendChild(t);
  setTimeout(() => t.remove(), 2200);
}})();"#
                            );
                            let _ = tab.webview.evaluate_script(&lang::script(&script));
                        }
                    }
                    IpcCommand::SetVideoLoop { action } => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            let act_json = serde_json::to_string(&action).unwrap_or_else(|_| "\"clear\"".into());
                            let script = format!(
                                r#"(function(){{
  const act = {act_json};
  const v = document.querySelector('video, audio');
  const notify = (txt) => {{
    let t = document.getElementById('__zv_toast');
    if (t) t.remove();
    t = document.createElement('div');
    t.id = '__zv_toast';
    t.style.cssText = 'position:fixed;bottom:18px;right:18px;z-index:2147483647;background:#10161f;color:#edf4fa;border:1px solid #33b5e5;border-radius:8px;padding:8px 14px;font:12px Segoe UI,sans-serif;box-shadow:0 8px 20px rgba(0,0,0,0.45);';
    t.textContent = txt;
    document.body.appendChild(t);
    setTimeout(() => t.remove(), 2400);
  }};
  const fmt = (s) => {{
    const m = Math.floor(s / 60);
    const sec = Math.floor(s % 60).toString().padStart(2, '0');
    return m + ':' + sec;
  }};
  if (!v) {{ notify(tr("No video/audio found for A-B Loop")); return; }}
  if (act === 'clear') {{
    window.__zvLoopA = null; window.__zvLoopB = null;
    notify(tr("A-B Loop cleared"));
    return;
  }}
  if (act === 'set_a') {{
    window.__zvLoopA = v.currentTime;
    notify(tr("Loop Point A set at ") + fmt(v.currentTime));
  }} else if (act === 'set_b') {{
    window.__zvLoopB = v.currentTime;
    if (window.__zvLoopA == null) window.__zvLoopA = 0;
    if (window.__zvLoopB <= window.__zvLoopA) window.__zvLoopA = Math.max(0, window.__zvLoopB - 5);
    notify(tr("Looping A-B: ") + fmt(window.__zvLoopA) + ' → ' + fmt(window.__zvLoopB));
  }}
  if (!v.__zvLoopBound) {{
    v.__zvLoopBound = true;
    v.addEventListener('timeupdate', () => {{
      if (window.__zvLoopA != null && window.__zvLoopB != null && v.currentTime >= window.__zvLoopB) {{
        v.currentTime = window.__zvLoopA;
        if (v.paused) v.play().catch(()=>{{}});
      }}
    }});
  }}
}})();"#
                            );
                            let _ = tab.webview.evaluate_script(&lang::script(&script));
                        }
                    }
                    IpcCommand::ControlMedia { action } => {
                        let target_id = extra_ui
                            .last_media_tab_id
                            .filter(|id| tabs.contains_key(id))
                            .unwrap_or(active_tab);
                        let act_json = serde_json::to_string(&action).unwrap_or_else(|_| "\"toggle\"".into());
                        let script = format!(
                            r#"(function(){{
  const act = {act_json};
  const list = Array.from(document.querySelectorAll('video, audio'));
  const m = list.find(x => !x.paused && !x.ended) || list[0];
  if (!m) return;
  if (act === 'toggle') {{
    if (m.paused) m.play().catch(()=>{{}}); else m.pause();
  }} else if (act === 'back10') {{
    m.currentTime = Math.max(0, m.currentTime - 10);
  }} else if (act === 'fwd10') {{
    m.currentTime = Math.min(m.duration || m.currentTime + 10, m.currentTime + 10);
  }}
}})();"#
                        );
                        if let Some(tab) = tabs.get(&target_id) {
                            let _ = tab.webview.evaluate_script(&script);
                        }
                        if target_id != active_tab {
                            if let Some(tab) = tabs.get(&active_tab) {
                                let _ = tab.webview.evaluate_script(&script);
                            }
                        }
                    }
                    IpcCommand::ToggleDomInspector => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            let script = r#"
(function(){
  if (window.__zvDomInspectStop) { window.__zvDomInspectStop(); return; }
  const ov = document.createElement('div');
  ov.id = '__zv_dom_ov';
  ov.style.cssText = 'position:fixed;pointer-events:none;z-index:2147483646;border:1.5px solid #33b5e5;background:rgba(51,181,229,0.16);box-sizing:border-box;transition:all 0.04s linear;';
  const hud = document.createElement('div');
  hud.id = '__zv_dom_hud';
  hud.style.cssText = 'position:fixed;bottom:14px;left:14px;z-index:2147483647;background:#0c1017;color:#edf4fa;border:1px solid #33b5e5;border-radius:8px;padding:9px 12px;font:11.5px/1.45 Consolas,monospace;max-width:440px;box-shadow:0 10px 26px rgba(0,0,0,0.55);pointer-events:none;';
  document.documentElement.appendChild(ov);
  document.documentElement.appendChild(hud);

  const getSelector = (el) => {
    if (el.id) return '#' + el.id;
    const parts = [];
    let cur = el;
    while (cur && cur.nodeType === 1 && parts.length < 4) {
      let s = cur.tagName.toLowerCase();
      if (cur.className && typeof cur.className === 'string') {
        const cls = cur.className.trim().split(/\s+/).filter(Boolean).slice(0, 2);
        if (cls.length) s += '.' + cls.join('.');
      }
      parts.unshift(s);
      cur = cur.parentElement;
    }
    return parts.join(' > ');
  };
  const getXPath = (el) => {
    if (el.id) return `//*[@id="${el.id}"]`;
    const segs = [];
    let cur = el;
    while (cur && cur.nodeType === 1) {
      let idx = 1;
      let sib = cur.previousElementSibling;
      while (sib) { if (sib.tagName === cur.tagName) idx++; sib = sib.previousElementSibling; }
      segs.unshift(cur.tagName.toLowerCase() + '[' + idx + ']');
      cur = cur.parentElement;
    }
    return '/' + segs.join('/');
  };

  let lastEl = null;
  const onMove = (e) => {
    const el = document.elementFromPoint(e.clientX, e.clientY);
    if (!el || el === ov || el === hud) return;
    lastEl = el;
    const r = el.getBoundingClientRect();
    const cs = getComputedStyle(el);
    ov.style.left = r.left + 'px';
    ov.style.top = r.top + 'px';
    ov.style.width = r.width + 'px';
    ov.style.height = r.height + 'px';
    const sel = getSelector(el);
    const xp = getXPath(el);
    hud.textContent = `${sel}\nSize: ${Math.round(r.width)}×${Math.round(r.height)}px | Pad: ${cs.padding} | Mar: ${cs.margin}\nXPath: ${xp}\n${tr("[Click: Copy Selector · Shift+Click: XPath · Alt+Click: CSS · Esc: Exit]")}`;
    hud.style.whiteSpace = 'pre-wrap';
  };
  const stop = () => {
    document.removeEventListener('mousemove', onMove, true);
    document.removeEventListener('click', onClick, true);
    document.removeEventListener('keydown', onKey, true);
    ov.remove(); hud.remove();
    window.__zvDomInspectStop = null;
  };
  const onClick = (e) => {
    e.preventDefault(); e.stopPropagation();
    if (!lastEl) return;
    const text = e.shiftKey ? getXPath(lastEl) : (e.altKey ? getComputedStyle(lastEl).cssText.slice(0, 600) : getSelector(lastEl));
    // navigator.clipboard is missing on http pages.
    addEventListener('copy', (c) => {
      c.preventDefault();
      c.stopImmediatePropagation();
      c.clipboardData.setData('text/plain', text);
    }, { capture: true, once: true });
    document.execCommand('copy');
    hud.textContent = tr("Copied: ") + text;
    setTimeout(stop, 850);
  };
  const onKey = (e) => { if (e.key === 'Escape') stop(); };
  document.addEventListener('mousemove', onMove, true);
  document.addEventListener('click', onClick, true);
  document.addEventListener('keydown', onKey, true);
  window.__zvDomInspectStop = stop;
})();
"#;
                            let _ = tab.webview.evaluate_script(&lang::script(script));
                        }
                    }
                    IpcCommand::SetNetThrottle { mode } => {
                        extra_ui.net_throttle = mode;
                        for tab in tabs.values() {
                            if !tab.sleeping {
                                sync_net_config(&tab.webview, &data.mock_rules, &extra_ui.net_throttle);
                            }
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::AddMockRule {
                        url_pattern,
                        header_key,
                        header_val,
                        mock_status,
                        mock_body,
                    } => {
                        let id = next_mock_id;
                        next_mock_id += 1;
                        data.mock_rules.push(storage::MockRule {
                            id,
                            url_pattern,
                            header_key,
                            header_val,
                            mock_status,
                            mock_body,
                            enabled: true,
                        });
                        storage::save_data(&data);
                        for tab in tabs.values() {
                            if !tab.sleeping {
                                sync_net_config(&tab.webview, &data.mock_rules, &extra_ui.net_throttle);
                            }
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::ToggleMockRule { id } => {
                        if let Some(r) = data.mock_rules.iter_mut().find(|r| r.id == id) {
                            r.enabled = !r.enabled;
                        }
                        storage::save_data(&data);
                        for tab in tabs.values() {
                            if !tab.sleeping {
                                sync_net_config(&tab.webview, &data.mock_rules, &extra_ui.net_throttle);
                            }
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::DeleteMockRule { id } => {
                        data.mock_rules.retain(|r| r.id != id);
                        storage::save_data(&data);
                        for tab in tabs.values() {
                            if !tab.sleeping {
                                sync_net_config(&tab.webview, &data.mock_rules, &extra_ui.net_throttle);
                            }
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::OfferImport { browser } => {
                        match import::offer(&browser, &data) {
                            Some(offer) => show_import_offer(&chrome_webview, &offer),
                            None => toast(&chrome_webview, "That browser has no data on this computer"),
                        }
                    }
                    IpcCommand::DismissImport => {
                        if !data.import_offered {
                            data.import_offered = true;
                            storage::save_data(&data);
                        }
                    }
                    IpcCommand::ImportBrowserData { browser, profile, bookmarks, history } => {
                        let done = proxy.clone();
                        std::thread::spawn(move || {
                            let found = if browser == "firefox" {
                                import::read_firefox()
                            } else {
                                import::read_chromium(&browser, &profile, bookmarks, history)
                            };
                            let _ = done.send_event(UserEvent::ImportRead(found));
                        });
                    }
                    IpcCommand::ImportPasswords { csv } => {
                        if let Some(master) = &extra_ui.vault_master {
                            let mut entries = extra_ui.vault_entries.clone();
                            let result = vault::add_from_csv(&mut entries, &csv).and_then(|added| {
                                vault::save_vault(master, &entries)?;
                                Ok(added)
                            });
                            match result {
                                Ok(added) => {
                                    extra_ui.vault_entries = entries;
                                    sync!();
                                    toast(
                                        &chrome_webview,
                                        &format!("Added {added} password(s). Now delete the exported file, because it is not encrypted."),
                                    );
                                }
                                Err(e) => toast(&chrome_webview, &format!("Passwords were not imported: {e}")),
                            }
                        }
                    }
                    IpcCommand::ToggleVirtualPasskey => {
                        data.settings.virtual_passkey_enabled =
                            !data.settings.virtual_passkey_enabled;
                        storage::save_data(&data);
                        for tab in tabs.values() {
                            if !tab.sleeping {
                                sync_passkey_config(
                                    &tab.webview,
                                    data.settings.virtual_passkey_enabled,
                                    &data.passkeys,
                                );
                            }
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::ToggleEcoRamMode => {
                        data.settings.eco_ram_mode = !data.settings.eco_ram_mode;
                        storage::save_data(&data);
                        apply_layout(
                            &window,
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data.settings,
                            chrome_height,
                            &viewport_preset,
                        );
                        if data.settings.eco_ram_mode {
                            trim_host_working_set();
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::DeletePasskey { id } => {
                        data.passkeys.retain(|p| p.id != id);
                        storage::save_data(&data);
                        for tab in tabs.values() {
                            if !tab.sleeping {
                                sync_passkey_config(
                                    &tab.webview,
                                    data.settings.virtual_passkey_enabled,
                                    &data.passkeys,
                                );
                            }
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::SetChromeLayout {
                        height,
                        full,
                        side,
                        overlays,
                    } => {
                        let next = ChromeLayout {
                            full,
                            side,
                            ..ChromeLayout::docked(height)
                        }
                        .with_overlays(&overlays);
                        let page_moves = next.docked_height(f64::MAX)
                            != chrome_height.docked_height(f64::MAX)
                            || next.side != chrome_height.side;
                        chrome_height = next;
                        if page_moves {
                            apply_layout(
                                &window,
                                &chrome_webview,
                                &tabs,
                                &tab_order,
                                active_tab,
                                split_tab,
                                &data.settings,
                                chrome_height,
                                &viewport_preset,
                            );
                        } else {
                            // Popups open and close often; leave the tabs alone.
                            let sz = window.inner_size().to_logical::<f64>(window.scale_factor());
                            let (chrome_r, _, _) = compute_rects(
                                sz.width,
                                sz.height,
                                &data.settings,
                                chrome_height,
                                split_tab.is_some(),
                                &viewport_preset,
                            );
                            place_chrome(&window, &chrome_webview, chrome_r, chrome_height);
                        }
                    }
                    IpcCommand::SetNetworkPanel { open, left, width } => {
                        network_open = open;
                        let settings = &mut data.settings;
                        if (settings.network_panel_left, settings.network_panel_width) != (left, width) {
                            settings.network_panel_left = left;
                            settings.network_panel_width = width;
                            storage::save_data(&data);
                        }
                    }
                    #[cfg(target_os = "windows")]
                    IpcCommand::GetNetworkBody { tab, session, id } => {
                        network::request_body(network_monitor.as_ref(), tab, session, id, &proxy);
                    }
                    #[cfg(not(target_os = "windows"))]
                    IpcCommand::GetNetworkBody { .. } => {}
                    IpcCommand::MoveTab { id, before, group } => {
                        let known = extra_ui.tab_groups.iter().any(|g| Some(g.id) == group);
                        if let Some(tab) = tabs.get_mut(&id) {
                            tab.group = group.filter(|_| known && !tab.pinned);
                        }
                        move_tab(&mut tab_order, id, before);
                        arrange_tabs!();
                        relayout!();
                        sync!();
                    }
                    IpcCommand::GroupTab { id, group } => {
                        let known = extra_ui.tab_groups.iter().any(|g| Some(g.id) == group);
                        let target = group.filter(|_| known).unwrap_or(next_group_id);
                        if let Some(tab) = tabs.get_mut(&id) {
                            tab.pinned = false;
                            tab.group = Some(target);
                            if known {
                                // It becomes the last one of the group.
                                move_tab(&mut tab_order, id, None);
                            } else {
                                next_group_id += 1;
                                let used: Vec<&str> = extra_ui
                                    .tab_groups
                                    .iter()
                                    .filter(|g| tabs.values().any(|t| t.group == Some(g.id)))
                                    .map(|g| g.color.as_str())
                                    .collect();
                                let new = TabGroup::new(target, &used);
                                extra_ui.tab_groups.push(new);
                            }
                            arrange_tabs!();
                            relayout!();
                            sync!();
                            if !known {
                                let _ = chrome_webview
                                    .evaluate_script(&format!("window.editTabGroup({target})"));
                            }
                        }
                    }
                    IpcCommand::UngroupTab { id } => {
                        if let Some(tab) = tabs.get_mut(&id) {
                            tab.group = None;
                        }
                        arrange_tabs!();
                        relayout!();
                        sync!();
                    }
                    IpcCommand::EditTabGroup { id, name, color } => {
                        if let Some(group) = extra_ui.tab_groups.iter_mut().find(|g| g.id == id) {
                            group.edit(&name, &color);
                            sync!();
                        }
                    }
                    IpcCommand::ToggleTabGroup { id } => {
                        if let Some(group) = extra_ui.tab_groups.iter_mut().find(|g| g.id == id) {
                            group.collapsed = !group.collapsed;
                            sync!();
                        }
                    }
                    IpcCommand::MoveTabGroup { id, before } => {
                        let members: Vec<u32> =
                            tabs.values().filter(|t| t.group == Some(id)).map(|t| t.id).collect();
                        groups::move_block(&mut tab_order, &members, before);
                        arrange_tabs!();
                        relayout!();
                        sync!();
                    }
                    IpcCommand::DissolveTabGroup { id } => {
                        for tab in tabs.values_mut().filter(|t| t.group == Some(id)) {
                            tab.group = None;
                        }
                        sync!();
                    }
                    IpcCommand::CloseTabGroup { id } => {
                        for &tab in &tab_order {
                            if tabs.get(&tab).is_some_and(|t| t.group == Some(id)) {
                                send!(IpcCommand::CloseTab { id: tab });
                            }
                        }
                    }
                    IpcCommand::ToggleAgentAccess => {
                        let on = !data.settings.agent_access && extra_ui.agents.supported;
                        data.settings.agent_access = on;
                        // Listed with the others, so the person can sign in to websites there.
                        if on && !data.containers.iter().any(|c| c.name == agent::CONTAINER) {
                            data.containers.push(storage::Container {
                                name: agent::CONTAINER.to_string(),
                                color: agent::CONTAINER_COLOR.to_string(),
                            });
                        }
                        storage::save_data(&data);
                        extra_ui.agents.enable(on, &proxy);
                        after_agent_left!();
                    }
                    IpcCommand::AnswerAgent { session, allow } => {
                        extra_ui.agents.decide(session, allow);
                        sync!();
                    }
                    IpcCommand::StopAgent { session } => {
                        extra_ui.agents.stop(session);
                        after_agent_left!();
                    }
                    IpcCommand::ShareTabWithAgent { id, share } => {
                        if let Some(tab) = tabs.get_mut(&id) {
                            tab.agent_site = agent::site_of(&tab.url).filter(|_| share);
                            if let Some(site) = &tab.agent_site {
                                toast(
                                    &chrome_webview,
                                    &format!("AI agents can use this tab while it stays on {site}"),
                                );
                            } else {
                                tab.rest_from_agent();
                                relayout!();
                            }
                            sync!();
                        }
                    }
                    IpcCommand::Stop => {
                        if let Some(tab) = tabs.get_mut(&active_tab) {
                            stop_loading(&tab.webview);
                            tab.loading = false;
                        }
                        sync_chrome_ui(
                            &chrome_webview,
                            &tabs,
                            &tab_order,
                            active_tab,
                            split_tab,
                            &data,
                            &downloads,
                            &active_workspace,
                            &dev_logs,
                            &extra_ui,
                            &viewport_preset,
                            blocked_count,
                        );
                    }
                    IpcCommand::ResizeTop => {
                        let _ = window.drag_resize_window(ResizeDirection::North);
                    }
                    IpcCommand::DragWindow => {
                        let _ = window.drag_window();
                    }
                    IpcCommand::MinimizeWindow => {
                        window.set_minimized(true);
                    }
                    IpcCommand::ToggleMaximize => {
                        window.set_maximized(!window.is_maximized());
                    }
                    IpcCommand::CloseWindow => {
                        quit!();
                    }
                },
            },
            _ => {}
        }

        // The network panel shows the tab in front, however it got there.
        #[cfg(target_os = "windows")]
        {
            let watched = tabs.get(&active_tab).filter(|t| network_open && !t.sleeping);
            network::follow(&mut network_monitor, watched.map(|t| (t.id, &t.webview)), &proxy);
        }
        #[cfg(not(target_os = "windows"))]
        let _ = network_open;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_toolbar_page_has_all_of_its_parts_in_it() {
        let html = chrome_html();
        assert!(!html.contains("<link rel") && !html.contains("<script src"));
        assert!(html.contains("PANELS.settings = {") && html.contains(".drawer-rail {"));
        // A script would end early at these words.
        for (_, js) in CHROME_SCRIPTS {
            assert!(!js.contains("</script"));
        }
    }

    #[test]
    fn hashes_match_known_values() {
        assert!(hash_hex("SHA-256", "abc").starts_with("ba7816bf8f01cfea"));
        assert!(hash_hex("SHA-512", "abc").starts_with("ddaf35a193617aba"));
    }

    #[test]
    fn move_tab_reorders() {
        let mut order = vec![1, 2, 3, 4];
        move_tab(&mut order, 4, Some(2));
        assert_eq!(order, [1, 4, 2, 3]);
        move_tab(&mut order, 1, None);
        assert_eq!(order, [4, 2, 3, 1]);
        move_tab(&mut order, 9, Some(2));
        move_tab(&mut order, 2, Some(2));
        assert_eq!(order, [4, 2, 3, 1]);
    }

    #[test]
    fn split_view_follows_the_tab_order() {
        assert!(comes_before(&[1, 2, 3], 1, 3));
        assert!(!comes_before(&[3, 2, 1], 1, 3));
        assert_eq!(split_partner(&[1, 2, 3], 1), Some(2));
        assert_eq!(split_partner(&[1, 2, 3], 2), Some(3));
        assert_eq!(split_partner(&[1, 2, 3], 3), Some(2));
        assert_eq!(split_partner(&[1], 1), None);
    }

    #[test]
    fn split_view_stays_a_pair_behind_other_tabs() {
        let pair = Some((2, 3));
        assert_eq!(other_side(pair, 2), Some(3));
        assert_eq!(other_side(pair, 3), Some(2));
        assert_eq!(other_side(pair, 4), None);
        assert_eq!(other_side(None, 2), None);
    }

    #[test]
    fn chrome_grows_to_hold_popups_but_stays_in_the_window() {
        let docked = (1000.0, 84.0);
        let win = (1000.0, 600.0);
        let base = ChromeLayout::docked(84.0);
        assert_eq!(base.chrome_size(docked, win), docked);
        let menu = base.with_overlays(&[[700.0, 80.0, 292.0, 400.0], [10.0, 80.0, 50.0, 20.0]]);
        assert_eq!(menu.chrome_size(docked, win), (1000.0, 480.0));
        let tall = base.with_overlays(&[[700.0, 80.0, 292.0, 900.0]]);
        assert_eq!(tall.chrome_size(docked, win), win);
        let panel = ChromeLayout { full: true, ..base };
        assert_eq!(panel.chrome_size(docked, win), win);
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn popups_do_not_move_the_page() {
        let menu = ChromeLayout::docked(84.0).with_overlays(&[[700.0, 80.0, 292.0, 400.0]]);
        assert_eq!(menu.docked_height(600.0), 84.0);
    }

    #[test]
    fn side_panel_takes_room_from_the_page() {
        let mut settings = storage::AppSettings::default();
        let layout = |left| ChromeLayout {
            side: Some(SidePanel { left, width: 300.0 }),
            ..ChromeLayout::docked(84.0)
        };
        let win = (1000.0, 600.0);
        let page = |settings: &storage::AppSettings, left| {
            compute_rects(win.0, win.1, settings, layout(left), false, "desktop").1
        };
        assert_eq!(page(&settings, false), rect(0.0, 84.0, 700.0, 516.0));
        assert_eq!(page(&settings, true), rect(300.0, 84.0, 700.0, 516.0));
        let toolbar = (1000.0, 84.0);
        assert_eq!(layout(false).side_box(toolbar, win), Some([700.0, 84.0, 300.0, 516.0]));
        assert_eq!(layout(true).side_box(toolbar, win), Some([0.0, 84.0, 300.0, 516.0]));

        settings.sidebar_mode = true;
        assert_eq!(page(&settings, false), rect(260.0, 0.0, 440.0, 600.0));
        assert_eq!(page(&settings, true), rect(560.0, 0.0, 440.0, 600.0));
        let column = (260.0, 600.0);
        assert_eq!(layout(false).side_box(column, win), Some([700.0, 0.0, 300.0, 600.0]));
        assert_eq!(layout(true).side_box(column, win), Some([260.0, 0.0, 300.0, 600.0]));
    }

    #[test]
    fn newtab_page_has_the_attributes_that_get_replaced() {
        assert!(NEWTAB_HTML.contains(NEWTAB_DEFAULT_ATTRS));
    }

    #[test]
    fn local_servers_open_without_https() {
        for (input, expected) in [
            ("localhost:3000", "http://localhost:3000"),
            ("localhost", "http://localhost"),
            ("127.0.0.1:8099/a?b=1", "http://127.0.0.1:8099/a?b=1"),
            ("192.168.1.1", "http://192.168.1.1"),
            ("antrian.test/login", "http://antrian.test/login"),
            ("laptop:8080", "http://laptop:8080"),
        ] {
            assert_eq!(normalize_url(input, "google"), expected);
        }
    }

    #[test]
    fn addresses_and_searches_are_told_apart() {
        assert_eq!(normalize_url("zivar.my.id", "google"), "https://zivar.my.id/");
        assert_eq!(normalize_url("https://a.id/x", "google"), "https://a.id/x");
        assert_eq!(normalize_url("", "google"), NEWTAB_URL);
        for search in ["cuaca besok", "2026", "todo: beli susu", "localhost adalah"] {
            let url = normalize_url(search, "google");
            assert!(url.starts_with("https://www.google.com/search?q="), "{search}: {url}");
        }
    }

    #[test]
    fn new_tab_page_keeps_its_own_address() {
        assert_eq!(public_url("http://rustbrowser.newtab/".into()), NEWTAB_URL);
        assert_eq!(public_url("https://a.id/".into()), "https://a.id/");
        assert_eq!(public_url(loadable_url(NEWTAB_URL)), NEWTAB_URL);
        assert_eq!(loadable_url("https://example.com/"), "https://example.com/");
    }
}
