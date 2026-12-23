#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adblock;
mod import;
mod storage;
mod vault;

use qrcode::render::svg;
use qrcode::QrCode;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Icon, ResizeDirection, Window, WindowBuilder},
};
#[cfg(target_os = "windows")]
use tao::platform::windows::WindowBuilderExtWindows;
use url::Url;
use wry::{
    dpi::{LogicalPosition, LogicalSize as WryLogicalSize, Position, Size},
    http::{Response, StatusCode},
    PageLoadEvent, PermissionKind, PermissionResponse, Rect, WebContext, WebView, WebViewBuilder,
};
#[cfg(target_os = "windows")]
use wry::{WebViewBuilderExtWindows, WebViewExtWindows};

static NOTIFICATIONS_ENABLED: AtomicBool = AtomicBool::new(true);

const TOPBAR_HEIGHT: f64 = 84.0;
const SIDEBAR_WIDTH: f64 = 260.0;
const SIDEBAR_COLLAPSED_WIDTH: f64 = 56.0;
const NEWTAB_URL: &str = "rustbrowser://newtab";
const DEFAULT_HOME_URL: &str = "https://www.google.com/";
#[cfg(target_os = "windows")]
const WEBVIEW2_ECO_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --enable-low-end-device-mode --js-flags=--max-old-space-size=192 --renderer-process-limit=3 --disk-cache-size=20971520 --media-cache-size=20971520 --disable-gpu-shader-disk-cache";
const NEWTAB_HTML: &str = include_str!("ui/newtab.html");
const NEWTAB_DEFAULT_ATTRS: &str = r#"data-theme="dark" data-search="google""#;
/// `<html>` attributes that give the new tab page the browser's theme and search engine.
static NEWTAB_ATTRS: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());
const CHROME_HTML: &str = include_str!("ui/chrome.html");
const APP_ICON_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");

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
    else if (mod && !e.altKey && (code === 'KeyK' || k === 'k')) action = 'command_palette';
    else if (mod && !e.shiftKey && !e.altKey && (code === 'KeyT' || k === 't')) action = 'new_tab';
    else if (mod && !e.shiftKey && !e.altKey && (code === 'KeyW' || k === 'w')) action = 'close_tab';
    else if (mod && !e.shiftKey && !e.altKey && (code === 'KeyL' || k === 'l')) action = 'focus_url';
    else if (mod && !e.altKey && (code === 'KeyR' || k === 'r')) action = 'reload';
    else if (mod && !e.altKey && (code === 'KeyF' || k === 'f')) action = 'find';
    else if (e.ctrlKey && e.key === 'Tab') action = 'next_tab';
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
  const title = document.title || 'Reader Mode';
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
  bar.appendChild(mkBtn('Dark', () => applyTheme('dark')));
  bar.appendChild(mkBtn('Sepia', () => applyTheme('sepia')));
  bar.appendChild(mkBtn('Light', () => applyTheme('light')));
  const close = () => { document.removeEventListener('keydown', onEsc); overlay.remove(); };
  bar.appendChild(mkBtn('Exit (Esc)', close));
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
    Navigate { url: String },
    NewTab { url: Option<String>, incognito: Option<bool> },
    SwitchTab { id: u32 },
    CloseTab { id: u32 },
    ReopenClosedTab,
    TogglePinTab { id: u32 },
    NextTab,
    Back,
    Forward,
    Reload,
    Home,
    Zoom { delta: f64 },
    FindInPage { query: String, backwards: bool },
    ToggleSplit,
    ToggleSidebar,
    ToggleSidebarCollapse,
    ToggleBookmark,
    RemoveBookmark { url: String },
    ClearHistory,
    SetTheme { theme: String },
    SetSearchEngine { engine: String },
    ToggleForceDark,
    ToggleReaderMode,
    ToggleAdblock,
    ToggleNotifications,
    SetUserAgent { user_agent: String },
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
    SendApiRequest { method: String, url: String, headers: String, body: String },
    PickColor,
    ToggleFontInspector,
    GenerateQr,
    CaptureScreenshot,
    InspectSiteStorage,
    SetSiteStorage { kind: String, key: String, value: String },
    DeleteSiteStorage { kind: String, key: String },
    UnlockVault { master: String },
    LockVault,
    AddVaultEntry { domain: String, username: String, password: String },
    DeleteVaultEntry { id: u32 },
    AutofillVault { id: u32 },
    NewContainerTab { container: String, url: Option<String> },
    AddContainer { name: String, color: String },
    DeleteContainer { name: String },
    ToggleBookmarksBar,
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
    ImportBrowserData { browser: String },
    ToggleVirtualPasskey,
    ToggleEcoRamMode,
    DeletePasskey { id: u32 },
    SetChromeLayout { height: f64, full: bool, overlays: Vec<[f64; 4]> },
    MoveTab { id: u32, before: Option<u32> },
    Stop,
    DragWindow,
    ResizeTop,
    MinimizeWindow,
    ToggleMaximize,
    CloseWindow,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ContentIpc {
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
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DevLogEntry {
    tab_id: u32,
    kind: String,
    message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiResponseData {
    status: u16,
    elapsed_ms: u128,
    headers: String,
    body: String,
    error: Option<String>,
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
    ApiResponse(ApiResponseData),
    TitleChanged(u32, String),
    UrlChanged(u32, String),
    PageLoading(u32, bool),
    OpenNewTab(String, bool),
    AdBlocked,
    DownloadStarted(u32, String, String, String),
    DownloadCompleted(u32, bool),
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
}

#[derive(Default)]
struct ExtraUiState {
    always_on_top: bool,
    vault_unlocked: bool,
    vault_master: Option<String>,
    vault_entries: Vec<vault::VaultEntry>,
    site_local_storage: Vec<(String, String)>,
    site_cookies: Vec<(String, String)>,
    net_throttle: String,
    last_media_tab_id: Option<u32>,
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
struct BrowserState<'a> {
    active_tab_id: u32,
    split_tab_id: Option<u32>,
    always_on_top: bool,
    tabs: Vec<TabInfo>,
    bookmarks: &'a [storage::Bookmark],
    history: &'a [storage::HistoryEntry],
    downloads: &'a [storage::DownloadItem],
    settings: &'a storage::AppSettings,
    userscripts: &'a [storage::Userscript],
    mock_rules: &'a [storage::MockRule],
    passkeys: Vec<PasskeySummary>,
    net_throttle: &'a str,
    workspaces: &'a [String],
    active_workspace: &'a str,
    containers: &'a [storage::Container],
    dev_logs: &'a [DevLogEntry],
    vault_exists: bool,
    vault_unlocked: bool,
    vault_entries: &'a [vault::VaultEntry],
    site_local_storage: &'a [(String, String)],
    site_cookies: &'a [(String, String)],
    viewport_preset: &'a str,
    blocked_count: u64,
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
    devtools_open: bool,
    last_active_at: u64,
    webview: WebView,
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        position: Position::Logical(LogicalPosition::new(x, y)),
        size: Size::Logical(WryLogicalSize::new(w.max(1.0), h.max(1.0))),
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
    if let Ok(parsed) = Url::parse(trimmed) {
        if matches!(parsed.scheme(), "http" | "https" | "about" | "data") {
            return parsed.to_string();
        }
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

const MAX_OVERLAYS: usize = 4;
const OVERLAY_RADIUS: f64 = 10.0;

/// How much of the window the browser UI covers, as reported by chrome.html (logical pixels).
#[derive(Debug, Clone, Copy, PartialEq)]
struct ChromeLayout {
    /// Height of the docked toolbar. The page starts below it.
    height: f64,
    /// A full-page panel (settings, history, ...) covers the page.
    full: bool,
    /// Open popups as `[x, y, width, height]`, drawn over the page without moving it.
    overlays: [Option<[f64; 4]>; MAX_OVERLAYS],
}

impl ChromeLayout {
    fn docked(height: f64) -> Self {
        Self {
            height,
            full: false,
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
        if self.full {
            return win;
        }
        self.overlays
            .iter()
            .flatten()
            .fold(docked, |(w, h), [x, y, bw, bh]| {
                (w.max(x + bw).min(win.0), h.max(y + bh).min(win.1))
            })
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
        let content_w = (win_w - sb_w).max(1.0);
        if has_split {
            let half = (content_w / 2.0).max(1.0);
            (
                chrome_r,
                rect(sb_w, 0.0, half, win_h),
                Some(rect(sb_w + half, 0.0, content_w - half, win_h)),
            )
        } else {
            (chrome_r, clamp_viewport(sb_w, 0.0, content_w, win_h, viewport_preset), None)
        }
    } else {
        let chrome_h = chrome.docked_height(win_h);
        let chrome_r = rect(0.0, 0.0, win_w, chrome_h);
        let content_h = (win_h - chrome_h).max(1.0);
        if has_split {
            let half = (win_w / 2.0).max(1.0);
            (
                chrome_r,
                rect(0.0, chrome_h, half, content_h),
                Some(rect(half, chrome_h, win_w - half, content_h)),
            )
        } else {
            (chrome_r, clamp_viewport(0.0, chrome_h, win_w, content_h, viewport_preset), None)
        }
    }
}

/// Sizes the UI webview, keeps it above the page and shows only its docked part and popups.
fn place_chrome(window: &Window, webview: &WebView, docked: Rect, chrome: ChromeLayout) {
    let scale = window.scale_factor();
    let win = window.inner_size().to_logical::<f64>(scale);
    let docked = docked.size.to_logical::<f64>(scale);
    let docked = (docked.width, docked.height);
    let (w, h) = chrome.chrome_size(docked, (win.width, win.height));
    let clip = !chrome.full && (w, h) != docked;
    // Clip before growing and unclip after shrinking, so the page is never covered for a frame.
    if clip {
        clip_chrome(webview, scale, Some((docked, &chrome.overlays)));
    }
    let _ = webview.set_bounds(rect(0.0, 0.0, w, h));
    if !clip {
        clip_chrome(webview, scale, None);
    }
}

type ChromeClip<'a> = ((f64, f64), &'a [Option<[f64; 4]>]);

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
        let region = clip.map(|((w, h), overlays)| {
            let region = CreateRectRgn(0, 0, px(w), px(h));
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
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    let _ = chrome_webview.evaluate_script(&format!(
        "if(window.onWindowState) window.onWindowState({{width:{},height:{},maximized:{}}});",
        size.width,
        size.height,
        window.is_maximized()
    ));
}

/// Applies theme and search engine to the new tab page, including the ones already open.
fn sync_newtab_settings(settings: &storage::AppSettings, tabs: &HashMap<u32, Tab>) {
    let clean = |s: &str| -> String { s.chars().filter(char::is_ascii_alphanumeric).collect() };
    let (theme, search) = (clean(&settings.theme), clean(&settings.search_engine));
    if let Ok(mut attrs) = NEWTAB_ATTRS.write() {
        *attrs = format!("data-theme=\"{theme}\" data-search=\"{search}\"");
    }
    let script = format!(
        "Object.assign(document.documentElement.dataset, {{theme:'{theme}',search:'{search}'}});"
    );
    for tab in tabs.values().filter(|t| t.url == NEWTAB_URL) {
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
    active_tab: u32,
    split_tab: Option<u32>,
    settings: &storage::AppSettings,
    chrome: ChromeLayout,
    viewport_preset: &str,
) {
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    let (chrome_r, left_r, right_r) = compute_rects(
        size.width,
        size.height,
        settings,
        chrome,
        split_tab.is_some(),
        viewport_preset,
    );
    place_chrome(window, chrome_webview, chrome_r, chrome);

    for (&id, tab) in tabs {
        if id == active_tab {
            resume_webview(&tab.webview, settings.eco_ram_mode);
            let _ = tab.webview.set_bounds(left_r);
            let _ = tab.webview.set_visible(true);
        } else if Some(id) == split_tab {
            if let Some(rr) = right_r {
                resume_webview(&tab.webview, settings.eco_ram_mode);
                let _ = tab.webview.set_bounds(rr);
                let _ = tab.webview.set_visible(true);
            }
        } else {
            let _ = tab.webview.set_visible(false);
            if settings.eco_ram_mode {
                suspend_webview(&tab.webview);
            } else {
                set_webview_low_memory(&tab.webview);
            }
        }
    }
    set_webview_low_memory(chrome_webview);
}

/// Whether containers can share the normal tabs' WebView2 processes, each in its own profile.
/// On a runtime without profile support wry ignores the profile name, which would mix the
/// container's cookies with those of normal tabs, so containers keep their own data folder there.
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

/// Picks the web context and WebView2 profile that keep a container's cookies and logins apart.
fn container_context<'a>(
    name: &str,
    normal_ctx: &'a mut WebContext,
    container_contexts: &'a mut HashMap<String, WebContext>,
) -> (&'a mut WebContext, Option<String>) {
    if container_profiles_supported() {
        return (normal_ctx, Some(storage::container_profile_name(name)));
    }
    let ctx = container_contexts
        .entry(name.to_string())
        .or_insert_with(|| WebContext::new(Some(storage::container_data_dir(name))));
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
) -> wry::Result<Tab> {
    let title_proxy = proxy.clone();
    let nav_proxy = proxy.clone();
    let load_proxy = proxy.clone();
    let new_win_proxy = proxy.clone();
    let shortcut_proxy = proxy.clone();
    let dl_start_proxy = proxy.clone();
    let dl_done_proxy = proxy.clone();
    let ab_flag = Arc::clone(adblock_flag);
    let dl_id_counter = Arc::clone(next_download_id);

    let mut init_script = String::from(CONTENT_SHORTCUT_JS);
    init_script.push_str(DEV_INSPECTOR_JS);
    init_script.push_str(PASSKEY_BRIDGE_JS);
    if NOTIFICATIONS_ENABLED.load(Ordering::Relaxed) {
        init_script.push_str(NOTIFICATION_BRIDGE_JS);
    }
    if adblock_flag.load(Ordering::Relaxed) {
        init_script.push_str(adblock::COSMETIC_FILTER_JS);
    }
    if force_dark {
        init_script.push_str(FORCE_DARK_ON_JS);
    }

    let mut builder = WebViewBuilder::new_with_web_context(web_context)
        .with_custom_protocol("rustbrowser".into(), |_webview_id, _req| {
            let attrs = NEWTAB_ATTRS.read().map(|a| a.clone()).unwrap_or_default();
            let html = NEWTAB_HTML.replacen(NEWTAB_DEFAULT_ATTRS, &attrs, 1);
            Response::builder()
                .status(StatusCode::OK)
                .header("Content-Type", "text/html; charset=utf-8")
                .body(html.into_bytes().into())
                .unwrap()
        })
        .with_url(initial_url)
        .with_bounds(bounds)
        .with_devtools(true)
        .with_initialization_script(&init_script)
        .with_ipc_handler(move |req| {
            if let Ok(msg) = serde_json::from_str::<ContentIpc>(req.body()) {
                match msg {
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
            let _ = nav_proxy.send_event(UserEvent::UrlChanged(id, url));
            true
        })
        .with_new_window_req_handler(move |url, _features| {
            let _ = new_win_proxy.send_event(UserEvent::OpenNewTab(url, incognito));
            wry::NewWindowResponse::Deny
        })
        .with_download_started_handler(move |url, default_path| {
            let filename = default_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "download.bin".to_string());
            let target_path: PathBuf = storage::downloads_dir().join(&filename);
            *default_path = target_path.clone();
            let dl_id = dl_id_counter.fetch_add(1, Ordering::Relaxed);
            let _ = dl_start_proxy.send_event(UserEvent::DownloadStarted(
                dl_id,
                filename,
                url,
                target_path.to_string_lossy().to_string(),
            ));
            true
        })
        .with_download_completed_handler(move |_url, _path, success| {
            let _ = dl_done_proxy.send_event(UserEvent::DownloadCompleted(id, success));
        })
        .with_permission_handler(|kind| match kind {
            PermissionKind::Notifications => {
                if NOTIFICATIONS_ENABLED.load(Ordering::Relaxed) {
                    PermissionResponse::Allow
                } else {
                    PermissionResponse::Deny
                }
            }
            PermissionKind::ClipboardRead | PermissionKind::Autoplay => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        });

    if !user_agent.is_empty() {
        builder = builder.with_user_agent(user_agent);
    }
    #[cfg(target_os = "windows")]
    {
        builder = builder
            .with_browser_accelerator_keys(false)
            .with_additional_browser_args(WEBVIEW2_ECO_ARGS);
        if let Some(profile) = container_profile {
            builder = builder.with_profile_name(profile);
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = container_profile;

    let webview = builder.build_as_child(window)?;
    attach_windows_hotkeys(&webview, proxy);
    attach_request_blocker(&webview, adblock_flag);

    Ok(Tab {
        id,
        title: if initial_url == NEWTAB_URL {
            "New Tab".to_string()
        } else {
            "Loading...".to_string()
        },
        url: initial_url.to_string(),
        loading: initial_url != NEWTAB_URL,
        incognito,
        pinned: false,
        muted: false,
        sleeping: false,
        zoom: 1.0,
        workspace: "Default".to_string(),
        container: None,
        container_color: None,
        devtools_open: false,
        last_active_at: storage::now_secs(),
        webview,
    })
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
                    (true, false, false, 0x54) => Some("new_tab"),      // Ctrl+T
                    (true, false, false, 0x57) => Some("close_tab"),    // Ctrl+W
                    (true, false, false, 0x4C) => Some("focus_url"),    // Ctrl+L
                    (true, false, false, 0x4B) => Some("command_palette"), // Ctrl+K
                    (true, false, false, 0x46) => Some("find"),         // Ctrl+F
                    (true, _, false, 0x52) => Some("reload"),           // Ctrl+R / Ctrl+Shift+R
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
        active_tab_id: active_tab,
        split_tab_id: split_tab,
        always_on_top: extra.always_on_top,
        tabs: tab_order
            .iter()
            .filter_map(|id| tabs.get(id))
            .map(|t| TabInfo {
                id: t.id,
                title: t.title.clone(),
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
            })
            .collect(),
        bookmarks: &data.bookmarks,
        history: &data.history,
        downloads,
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
        workspaces: &data.workspaces,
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
        site_local_storage: &extra.site_local_storage,
        site_cookies: &extra.site_cookies,
        viewport_preset,
        blocked_count,
    };

    if let Ok(json) = serde_json::to_string(&state) {
        let script = format!("window.updateBrowserState({json});");
        let _ = chrome_webview.evaluate_script(&script);
    }
}

fn main() -> wry::Result<()> {
    let mut data = storage::load_data();
    let adblock_flag = Arc::new(AtomicBool::new(data.settings.adblock_enabled));
    NOTIFICATIONS_ENABLED.store(data.settings.notifications_enabled, Ordering::Relaxed);
    let next_download_id = Arc::new(std::sync::atomic::AtomicU32::new(1));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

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
    let mut incognito_ctx = WebContext::new(Some(storage::incognito_data_dir()));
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
        .with_html(CHROME_HTML)
        .with_bounds(chrome_r)
        .with_ipc_handler(move |req| {
            if let Ok(cmd) = serde_json::from_str::<IpcCommand>(req.body()) {
                let _ = ipc_proxy.send_event(UserEvent::IpcMessage(cmd));
            }
        });
    #[cfg(target_os = "windows")]
    {
        chrome_builder = chrome_builder
            .with_browser_accelerator_keys(false)
            .with_additional_browser_args(WEBVIEW2_ECO_ARGS);
    }
    let chrome_webview = chrome_builder.build_as_child(&window)?;
    attach_windows_hotkeys(&chrome_webview, &proxy);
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
    let mut closed_tabs: Vec<String> = Vec::new();
    let mut downloads: Vec<storage::DownloadItem> = Vec::new();
    let mut dev_logs: Vec<DevLogEntry> = Vec::new();
    let mut extra_ui = ExtraUiState {
        net_throttle: "online".to_string(),
        ..ExtraUiState::default()
    };
    let mut next_mock_id: u32 = data.mock_rules.iter().map(|r| r.id).max().unwrap_or(0) + 1;
    let mut next_passkey_id: u32 = data.passkeys.iter().map(|p| p.id).max().unwrap_or(0) + 1;
    let mut active_workspace = data
        .workspaces
        .first()
        .cloned()
        .unwrap_or_else(|| "Default".to_string());
    let mut next_userscript_id: u32 = data.userscripts.iter().map(|u| u.id).max().unwrap_or(0) + 1;
    let mut blocked_count: u64 = 0;

    let initial_urls: Vec<String> = vec![DEFAULT_HOME_URL.to_string()];

    let mut active_tab: u32 = 1;
    for (idx, url) in initial_urls.iter().enumerate() {
        let id = next_tab_id;
        next_tab_id += 1;
        if let Ok(tab) = create_tab(
            id,
            url,
            false,
            &window,
            content_r,
            &proxy,
            &mut normal_ctx,
            &adblock_flag,
            data.settings.force_dark_mode,
            &next_download_id,
            &data.settings.user_agent,
            None,
        ) {
            if idx == 0 {
                active_tab = id;
            }
            tabs.insert(id, tab);
            tab_order.push(id);
        }
    }

    apply_layout(
        &window,
        &chrome_webview,
        &tabs,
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

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                data.session_tabs = tab_order
                    .iter()
                    .filter_map(|id| tabs.get(id))
                    .filter(|t| !t.incognito)
                    .map(|t| t.url.clone())
                    .collect();
                storage::save_data(&data);
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::Resized(_),
                ..
            } => {
                apply_layout(
                    &window,
                    &chrome_webview,
                    &tabs,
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
                        if !tab.sleeping {
                            tab.title = if title.is_empty() {
                                tab.url.clone()
                            } else {
                                title
                            };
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
                UserEvent::UrlChanged(id, url) => {
                    if let Some(tab) = tabs.get_mut(&id) {
                        if !tab.sleeping {
                            tab.url = url.clone();
                            if !tab.incognito {
                                storage::record_history(&mut data, tab.title.clone(), url);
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
                UserEvent::PageLoading(id, loading) => {
                    blocked_count += adblock::take_blocked_requests();
                    if let Some(tab) = tabs.get_mut(&id) {
                        tab.loading = if tab.sleeping { false } else { loading };
                        if !loading && !tab.sleeping {
                            inject_matching_userscripts(tab, &data.userscripts);
                            sync_net_config(&tab.webview, &data.mock_rules, &extra_ui.net_throttle);
                            sync_passkey_config(
                                &tab.webview,
                                data.settings.virtual_passkey_enabled,
                                &data.passkeys,
                            );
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
                UserEvent::ApiResponse(res) => {
                    if let Ok(json) = serde_json::to_string(&res) {
                        let script = format!("if(window.onApiResponse) window.onApiResponse({json});");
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
                UserEvent::DownloadStarted(dl_id, filename, url, path) => {
                    downloads.insert(
                        0,
                        storage::DownloadItem {
                            id: dl_id,
                            filename,
                            url,
                            path,
                            status: "Downloading...".to_string(),
                        },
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
                UserEvent::DownloadCompleted(_tab_id, success) => {
                    if let Some(item) = downloads.first_mut() {
                        item.status = if success {
                            "Completed".to_string()
                        } else {
                            "Failed".to_string()
                        };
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
                UserEvent::MemoryTick => {
                    let newly_blocked = adblock::take_blocked_requests();
                    blocked_count += newly_blocked;
                    let mut changed = newly_blocked > 0;
                    if data.settings.eco_ram_mode {
                        let now = storage::now_secs();
                        for (&tid, tab) in tabs.iter_mut() {
                            let is_visible = tid == active_tab || Some(tid) == split_tab;
                            if is_visible {
                                tab.last_active_at = now;
                                set_webview_low_memory(&tab.webview);
                            } else if !tab.sleeping
                                && !tab.pinned
                                && Some(tid) != extra_ui.last_media_tab_id
                                && !tab.url.starts_with("rustbrowser://")
                                && now.saturating_sub(tab.last_active_at) >= 180
                            {
                                tab.sleeping = true;
                                tab.loading = false;
                                let _ = tab.webview.load_url("about:blank");
                                suspend_webview(&tab.webview);
                                changed = true;
                            } else if !is_visible {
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
                UserEvent::OpenNewTab(url, incognito) => {
                    let target = normalize_url(&url, &data.settings.search_engine);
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
                    let ctx = if incognito {
                        &mut incognito_ctx
                    } else {
                        &mut normal_ctx
                    };
                    if let Ok(mut tab) = create_tab(
                        id,
                        &target,
                        incognito,
                        &window,
                        c_rect,
                        &proxy,
                        ctx,
                        &adblock_flag,
                        data.settings.force_dark_mode,
                        &next_download_id,
                        &data.settings.user_agent,
                        None,
                    ) {
                        tab.workspace = active_workspace.clone();
                        tabs.insert(id, tab);
                        tab_order.push(id);
                        active_tab = id;
                        apply_layout(
                            &window,
                            &chrome_webview,
                            &tabs,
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
                UserEvent::ContentShortcut(action) => match action.as_str() {
                    "new_tab" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::NewTab {
                            url: None,
                            incognito: Some(false),
                        }));
                    }
                    "new_incognito" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::NewTab {
                            url: None,
                            incognito: Some(true),
                        }));
                    }
                    "reopen_closed" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::ReopenClosedTab));
                    }
                    "bookmarks_bar" => {
                        let _ = proxy.send_event(UserEvent::IpcMessage(IpcCommand::ToggleBookmarksBar));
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
                    _ => {}
                },
                UserEvent::IpcMessage(cmd) => match cmd {
                    IpcCommand::Ready => {
                        sync_window_state(&window, &chrome_webview);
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
                            tab.loading = target != NEWTAB_URL;
                            let _ = tab.webview.load_url(&target);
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
                    IpcCommand::NewTab { url, incognito } => {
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
                        let ctx = if is_incog {
                            &mut incognito_ctx
                        } else {
                            &mut normal_ctx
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
                            None,
                        ) {
                            tab.workspace = active_workspace.clone();
                            tabs.insert(id, tab);
                            tab_order.push(id);
                            active_tab = id;
                            apply_layout(
                                &window,
                                &chrome_webview,
                                &tabs,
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
                    IpcCommand::SwitchTab { id } => {
                        if tabs.contains_key(&id) {
                            if split_tab == Some(id) {
                                split_tab = Some(active_tab);
                            }
                            active_tab = id;
                            if let Some(tab) = tabs.get_mut(&active_tab) {
                                tab.last_active_at = storage::now_secs();
                                resume_webview(&tab.webview, data.settings.eco_ram_mode);
                                if tab.sleeping {
                                    tab.sleeping = false;
                                    let _ = tab.webview.load_url(&tab.url);
                                }
                            }
                            apply_layout(
                                &window,
                                &chrome_webview,
                                &tabs,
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
                    IpcCommand::NextTab => {
                        if tab_order.len() > 1 {
                            if let Some(idx) = tab_order.iter().position(|&t| t == active_tab) {
                                let next_id = tab_order[(idx + 1) % tab_order.len()];
                                active_tab = next_id;
                                if let Some(tab) = tabs.get_mut(&active_tab) {
                                    tab.last_active_at = storage::now_secs();
                                    resume_webview(&tab.webview, data.settings.eco_ram_mode);
                                    if tab.sleeping {
                                        tab.sleeping = false;
                                        let _ = tab.webview.load_url(&tab.url);
                                    }
                                }
                                apply_layout(
                                    &window,
                                    &chrome_webview,
                                    &tabs,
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
                    IpcCommand::CloseTab { id } => {
                        if tabs.get(&id).is_some_and(|t| t.pinned) {
                            return;
                        }
                        if let Some(idx) = tab_order.iter().position(|&t| t == id) {
                            tab_order.remove(idx);
                            if let Some(removed) = tabs.remove(&id) {
                                if !removed.incognito {
                                    closed_tabs.push(removed.url.clone());
                                }
                                let _ = removed.webview.set_visible(false);
                                drop(removed);
                            }
                            if split_tab == Some(id) {
                                split_tab = None;
                            }
                            if tab_order.is_empty() {
                                let new_id = next_tab_id;
                                next_tab_id += 1;
                                let sz = window.inner_size().to_logical::<f64>(window.scale_factor());
                                let (_, c_rect, _) = compute_rects(
                                    sz.width,
                                    sz.height,
                                    &data.settings,
                                    chrome_height,
                                    false,
                                    &viewport_preset,
                                );
                                if let Ok(mut tab) = create_tab(
                                    new_id,
                                    NEWTAB_URL,
                                    false,
                                    &window,
                                    c_rect,
                                    &proxy,
                                    &mut normal_ctx,
                                    &adblock_flag,
                                    data.settings.force_dark_mode,
                                    &next_download_id,
                                    &data.settings.user_agent,
                                    None,
                                ) {
                                    tab.workspace = active_workspace.clone();
                                    tabs.insert(new_id, tab);
                                    tab_order.push(new_id);
                                    active_tab = new_id;
                                }
                            } else if active_tab == id {
                                let next_idx = idx.min(tab_order.len() - 1);
                                active_tab = tab_order[next_idx];
                            }
                            apply_layout(
                                &window,
                                &chrome_webview,
                                &tabs,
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
                    IpcCommand::ReopenClosedTab => {
                        if let Some(url) = closed_tabs.pop() {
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
                                &url,
                                false,
                                &window,
                                c_rect,
                                &proxy,
                                &mut normal_ctx,
                                &adblock_flag,
                                data.settings.force_dark_mode,
                                &next_download_id,
                                &data.settings.user_agent,
                                None,
                            ) {
                                tab.workspace = active_workspace.clone();
                                tabs.insert(id, tab);
                                tab_order.push(id);
                                active_tab = id;
                                apply_layout(
                                    &window,
                                    &chrome_webview,
                                    &tabs,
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
                    IpcCommand::TogglePinTab { id } => {
                        if let Some(tab) = tabs.get_mut(&id) {
                            tab.pinned = !tab.pinned;
                        }
                        tab_order.sort_by_key(|tid| !tabs.get(tid).is_some_and(|t| t.pinned));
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
                            let _ = tab.webview.evaluate_script("window.history.back()");
                        }
                    }
                    IpcCommand::Forward => {
                        if let Some(tab) = tabs.get(&active_tab) {
                            let _ = tab.webview.evaluate_script("window.history.forward()");
                        }
                    }
                    IpcCommand::Reload => {
                        if let Some(tab) = tabs.get_mut(&active_tab) {
                            tab.loading = tab.url != NEWTAB_URL;
                            let _ = tab.webview.evaluate_script("window.location.reload()");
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
                    IpcCommand::Home => {
                        if let Some(tab) = tabs.get_mut(&active_tab) {
                            tab.url = DEFAULT_HOME_URL.to_string();
                            tab.loading = true;
                            let _ = tab.webview.load_url(DEFAULT_HOME_URL);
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
                                (tab.zoom + delta).clamp(0.5, 2.5)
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
                        if let Some(tab) = tabs.get(&active_tab) {
                            if let Ok(q_json) = serde_json::to_string(&query) {
                                let script = format!("window.find({q_json}, false, {backwards}, true);");
                                let _ = tab.webview.evaluate_script(&script);
                            }
                        }
                    }
                    IpcCommand::ToggleSplit => {
                        if split_tab.is_some() {
                            split_tab = None;
                        } else if let Some(&other) = tab_order.iter().find(|&&t| t != active_tab) {
                            split_tab = Some(other);
                        } else {
                            let new_id = next_tab_id;
                            next_tab_id += 1;
                            let sz = window.inner_size().to_logical::<f64>(window.scale_factor());
                            let (_, c_rect, _) = compute_rects(
                                sz.width,
                                sz.height,
                                &data.settings,
                                chrome_height,
                                true,
                                &viewport_preset,
                            );
                            if let Ok(mut tab) = create_tab(
                                new_id,
                                NEWTAB_URL,
                                false,
                                &window,
                                c_rect,
                                &proxy,
                                &mut normal_ctx,
                                &adblock_flag,
                                data.settings.force_dark_mode,
                                &next_download_id,
                                &data.settings.user_agent,
                                None,
                            ) {
                                tab.workspace = active_workspace.clone();
                                tabs.insert(new_id, tab);
                                tab_order.push(new_id);
                                split_tab = Some(new_id);
                            }
                        }
                        apply_layout(
                            &window,
                            &chrome_webview,
                            &tabs,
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
                    IpcCommand::ToggleSidebar => {
                        data.settings.sidebar_mode = !data.settings.sidebar_mode;
                        storage::save_data(&data);
                        apply_layout(
                            &window,
                            &chrome_webview,
                            &tabs,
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
                            let _ = tab.webview.evaluate_script(READER_MODE_JS);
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
                        let flag_js = format!(
                            "window.__zivarNotifEnabled = {};",
                            data.settings.notifications_enabled
                        );
                        for tab in tabs.values() {
                            let _ = tab.webview.evaluate_script(&flag_js);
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
                        if let Some(tab) = tabs.get(&active_tab) {
                            let _ = tab.webview.evaluate_script(&code);
                        }
                    }
                    IpcCommand::InjectDevCss { css } => {
                        if let Some(tab) = tabs.get(&active_tab) {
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
                        if let Some(tab) = tabs.get(&active_tab) {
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
                        if let Some(tab) = tabs.get(&active_tab) {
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
                        if data.workspaces.contains(&name) {
                            active_workspace = name;
                            split_tab = None;
                            if let Some(&first_id) = tab_order
                                .iter()
                                .find(|tid| tabs.get(tid).is_some_and(|t| t.workspace == active_workspace))
                            {
                                active_tab = first_id;
                            } else {
                                let new_id = next_tab_id;
                                next_tab_id += 1;
                                let sz = window.inner_size().to_logical::<f64>(window.scale_factor());
                                let (_, c_rect, _) = compute_rects(
                                    sz.width,
                                    sz.height,
                                    &data.settings,
                                    chrome_height,
                                    false,
                                    &viewport_preset,
                                );
                                if let Ok(mut tab) = create_tab(
                                    new_id,
                                    NEWTAB_URL,
                                    false,
                                    &window,
                                    c_rect,
                                    &proxy,
                                    &mut normal_ctx,
                                    &adblock_flag,
                                    data.settings.force_dark_mode,
                                    &next_download_id,
                                    &data.settings.user_agent,
                                    None,
                                ) {
                                    tab.workspace = active_workspace.clone();
                                    tabs.insert(new_id, tab);
                                    tab_order.push(new_id);
                                    active_tab = new_id;
                                }
                            }
                            apply_layout(
                                &window,
                                &chrome_webview,
                                &tabs,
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
                    IpcCommand::AddWorkspace { name } => {
                        let clean = name.trim().to_string();
                        if !clean.is_empty() && !data.workspaces.contains(&clean) {
                            data.workspaces.push(clean.clone());
                            storage::save_data(&data);
                            active_workspace = clean;
                            let new_id = next_tab_id;
                            next_tab_id += 1;
                            let sz = window.inner_size().to_logical::<f64>(window.scale_factor());
                            let (_, c_rect, _) = compute_rects(
                                sz.width,
                                sz.height,
                                &data.settings,
                                chrome_height,
                                false,
                                &viewport_preset,
                            );
                            if let Ok(mut tab) = create_tab(
                                new_id,
                                NEWTAB_URL,
                                false,
                                &window,
                                c_rect,
                                &proxy,
                                &mut normal_ctx,
                                &adblock_flag,
                                data.settings.force_dark_mode,
                                &next_download_id,
                                &data.settings.user_agent,
                                None,
                            ) {
                                tab.workspace = active_workspace.clone();
                                tabs.insert(new_id, tab);
                                tab_order.push(new_id);
                                active_tab = new_id;
                            }
                            apply_layout(
                                &window,
                                &chrome_webview,
                                &tabs,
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
                    IpcCommand::SendApiRequest { method, url, headers, body } => {
                        let api_proxy = proxy.clone();
                        std::thread::spawn(move || {
                            let start = std::time::Instant::now();
                            let cfg = ureq::config::Config::builder()
                                .http_status_as_error(false)
                                .build();
                            let agent = cfg.new_agent();

                            let parse_headers = |raw: &str| -> Vec<(String, String)> {
                                raw.lines()
                                    .filter_map(|line| {
                                        let (k, v) = line.split_once(':')?;
                                        Some((k.trim().to_string(), v.trim().to_string()))
                                    })
                                    .collect()
                            };
                            let hdrs = parse_headers(&headers);

                            let res = match method.to_uppercase().as_str() {
                                "POST" => {
                                    let mut r = agent.post(&url);
                                    for (k, v) in &hdrs {
                                        r = r.header(k, v);
                                    }
                                    r.send(body.as_bytes())
                                }
                                "PUT" => {
                                    let mut r = agent.put(&url);
                                    for (k, v) in &hdrs {
                                        r = r.header(k, v);
                                    }
                                    r.send(body.as_bytes())
                                }
                                "PATCH" => {
                                    let mut r = agent.patch(&url);
                                    for (k, v) in &hdrs {
                                        r = r.header(k, v);
                                    }
                                    r.send(body.as_bytes())
                                }
                                "DELETE" => {
                                    let mut r = agent.delete(&url);
                                    for (k, v) in &hdrs {
                                        r = r.header(k, v);
                                    }
                                    r.call()
                                }
                                _ => {
                                    let mut r = agent.get(&url);
                                    for (k, v) in &hdrs {
                                        r = r.header(k, v);
                                    }
                                    r.call()
                                }
                            };

                            let elapsed_ms = start.elapsed().as_millis();
                            let payload = match res {
                                Ok(resp) => {
                                    let status = resp.status().as_u16();
                                    let hdr_str = resp
                                        .headers()
                                        .iter()
                                        .map(|(k, v)| format!("{k}: {}", v.to_str().unwrap_or("")))
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    let body_text = resp.into_body().read_to_string().unwrap_or_default();
                                    ApiResponseData {
                                        status,
                                        elapsed_ms,
                                        headers: hdr_str,
                                        body: body_text,
                                        error: None,
                                    }
                                }
                                Err(err) => ApiResponseData {
                                    status: 0,
                                    elapsed_ms,
                                    headers: String::new(),
                                    body: String::new(),
                                    error: Some(err.to_string()),
                                },
                            };
                            let _ = api_proxy.send_event(UserEvent::ApiResponse(payload));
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
    t.appendChild(document.createTextNode(label + ': ' + hex + ' (copied)'));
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
    const label = e.shiftKey ? 'Text' : 'Color';
    try { navigator.clipboard.writeText(chosen); } catch (_) {}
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
                            let _ = tab.webview.evaluate_script(script);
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
    try { navigator.clipboard.writeText(lastCss); } catch (_) {}
    cleanup();
    const t = document.createElement('div');
    t.style.cssText = 'position:fixed;bottom:18px;right:18px;z-index:2147483647;background:#19191c;color:#f1f1f4;border:1px solid #33b5e5;border-radius:8px;padding:9px 14px;font:12px Segoe UI,sans-serif;';
    t.textContent = 'Font CSS copied to clipboard';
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
                            let _ = tab.webview.evaluate_script(script);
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
                        if let Some(tab) = tabs.get(&active_tab) {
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
                        if let Some(tab) = tabs.get(&active_tab) {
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
                        if let Some(tab) = tabs.get(&active_tab) {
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
                    IpcCommand::UnlockVault { master } => {
                        match vault::unlock_or_create(&master) {
                            Ok(entries) => {
                                extra_ui.vault_unlocked = true;
                                extra_ui.vault_master = Some(master);
                                extra_ui.vault_entries = entries;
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
                            Err(err) => {
                                if let Ok(msg_json) = serde_json::to_string(&err) {
                                    let _ = chrome_webview.evaluate_script(&format!(
                                        "if(window.onToast) window.onToast({msg_json});"
                                    ));
                                }
                            }
                        }
                    }
                    IpcCommand::LockVault => {
                        extra_ui.vault_unlocked = false;
                        extra_ui.vault_master = None;
                        extra_ui.vault_entries.clear();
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
                        if extra_ui.vault_unlocked {
                            if let (Some(entry), Some(tab)) = (
                                extra_ui.vault_entries.iter().find(|e| e.id == id),
                                tabs.get(&active_tab),
                            ) {
                                if let (Ok(u_json), Ok(p_json)) = (
                                    serde_json::to_string(&entry.username),
                                    serde_json::to_string(&entry.password),
                                ) {
                                    let script = format!(
                                        r#"(function(){{
  const setVal = (el, val) => {{
    if (!el) return;
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    setter.call(el, val);
    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
    el.dispatchEvent(new Event('change', {{ bubbles: true }}));
  }};
  const pw = document.querySelector('input[type="password"]');
  const user = document.querySelector('input[type="email"], input[name*="user" i], input[name*="email" i], input[type="text"]');
  setVal(user, {u_json});
  setVal(pw, {p_json});
}})();"#
                                    );
                                    let _ = tab.webview.evaluate_script(&script);
                                }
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
                            container_context(&container, &mut normal_ctx, &mut container_contexts);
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
                        ) {
                            tab.workspace = active_workspace.clone();
                            tab.container = Some(container);
                            tab.container_color = Some(color);
                            tabs.insert(id, tab);
                            tab_order.push(id);
                            active_tab = id;
                            apply_layout(
                                &window,
                                &chrome_webview,
                                &tabs,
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
                        if !clean.is_empty() && !data.containers.iter().any(|c| c.name == clean) {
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
                    IpcCommand::DuplicateTab { id } => {
                        if let Some(src) = tabs.get(&id) {
                            let url = src.url.clone();
                            let incog = src.incognito;
                            let ws = src.workspace.clone();
                            let ctr = src.container.clone();
                            let ctr_color = src.container_color.clone();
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
                            let (ctx, profile) = if let Some(ref cname) = ctr {
                                container_context(cname, &mut normal_ctx, &mut container_contexts)
                            } else if incog {
                                (&mut incognito_ctx, None)
                            } else {
                                (&mut normal_ctx, None)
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
                            ) {
                                tab.workspace = ws;
                                tab.container = ctr;
                                tab.container_color = ctr_color;
                                tabs.insert(new_id, tab);
                                tab_order.push(new_id);
                                active_tab = new_id;
                                apply_layout(
                                    &window,
                                    &chrome_webview,
                                    &tabs,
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
                                if !removed.incognito {
                                    closed_tabs.push(removed.url.clone());
                                }
                                let _ = removed.webview.set_visible(false);
                                drop(removed);
                            }
                            if split_tab == Some(tid) {
                                split_tab = None;
                            }
                        }
                        if tabs.contains_key(&id) {
                            active_tab = id;
                        }
                        apply_layout(
                            &window,
                            &chrome_webview,
                            &tabs,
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
                        if data.workspaces.contains(&workspace) {
                            if let Some(tab) = tabs.get_mut(&id) {
                                tab.workspace = workspace.clone();
                            }
                            active_workspace = workspace;
                            active_tab = id;
                            split_tab = None;
                            apply_layout(
                                &window,
                                &chrome_webview,
                                &tabs,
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
      notify('Exited Picture-in-Picture');
      return;
    }
    const vids = Array.from(document.querySelectorAll('video'));
    if (vids.length === 0) { notify('No <video> element found on this page'); return; }
    const playing = vids.find(v => !v.paused && !v.ended && v.readyState > 2);
    const target = playing || vids.sort((a, b) => (b.clientWidth * b.clientHeight) - (a.clientWidth * a.clientHeight))[0];
    target.removeAttribute('disablePictureInPicture');
    target.disablePictureInPicture = false;
    await target.requestPictureInPicture();
    notify('Picture-in-Picture active');
  } catch (err) {
    notify('PiP blocked by page gesture policy — click video once first');
  }
})();
"#;
                            let _ = tab.webview.evaluate_script(script);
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
                                if !tab.sleeping && !tab.url.starts_with("rustbrowser://") {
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
                                if !tab.sleeping && !tab.url.starts_with("rustbrowser://") {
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
  t.textContent = vids.length ? 'Playback Speed: {r}x' : 'No media element found on page';
  document.body.appendChild(t);
  setTimeout(() => t.remove(), 2200);
}})();"#
                            );
                            let _ = tab.webview.evaluate_script(&script);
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
  if (!v) {{ notify('No video/audio found for A-B Loop'); return; }}
  if (act === 'clear') {{
    window.__zvLoopA = null; window.__zvLoopB = null;
    notify('A-B Loop cleared');
    return;
  }}
  if (act === 'set_a') {{
    window.__zvLoopA = v.currentTime;
    notify('Loop Point A set at ' + fmt(v.currentTime));
  }} else if (act === 'set_b') {{
    window.__zvLoopB = v.currentTime;
    if (window.__zvLoopA == null) window.__zvLoopA = 0;
    if (window.__zvLoopB <= window.__zvLoopA) window.__zvLoopA = Math.max(0, window.__zvLoopB - 5);
    notify('Looping A-B: ' + fmt(window.__zvLoopA) + ' → ' + fmt(window.__zvLoopB));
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
                            let _ = tab.webview.evaluate_script(&script);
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
    hud.textContent = `${sel}\nSize: ${Math.round(r.width)}×${Math.round(r.height)}px | Pad: ${cs.padding} | Mar: ${cs.margin}\nXPath: ${xp}\n[Click: Copy Selector · Shift+Click: XPath · Alt+Click: CSS · Esc: Exit]`;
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
    try { navigator.clipboard.writeText(text); } catch (_) {}
    hud.textContent = 'Copied: ' + text;
    setTimeout(stop, 850);
  };
  const onKey = (e) => { if (e.key === 'Escape') stop(); };
  document.addEventListener('mousemove', onMove, true);
  document.addEventListener('click', onClick, true);
  document.addEventListener('keydown', onKey, true);
  window.__zvDomInspectStop = stop;
})();
"#;
                            let _ = tab.webview.evaluate_script(script);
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
                    IpcCommand::ImportBrowserData { browser } => {
                        let msg = match import::import_from_browser(&browser, &mut data) {
                            Ok(rep) => format!(
                                "Imported {} bookmark(s) & {} history entry(s) from {}",
                                rep.bookmarks_added, rep.history_added, rep.browser
                            ),
                            Err(e) => format!("Import failed: {e}"),
                        };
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
                        if let Ok(msg_json) = serde_json::to_string(&msg) {
                            let _ = chrome_webview.evaluate_script(&format!(
                                "if(window.onToast) window.onToast({msg_json});"
                            ));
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
                        overlays,
                    } => {
                        let next = ChromeLayout {
                            full,
                            ..ChromeLayout::docked(height)
                        }
                        .with_overlays(&overlays);
                        let page_moves = next.docked_height(f64::MAX)
                            != chrome_height.docked_height(f64::MAX);
                        chrome_height = next;
                        if page_moves {
                            apply_layout(
                                &window,
                                &chrome_webview,
                                &tabs,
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
                    IpcCommand::MoveTab { id, before } => {
                        move_tab(&mut tab_order, id, before);
                        tab_order.sort_by_key(|tid| !tabs.get(tid).is_some_and(|t| t.pinned));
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
                        data.session_tabs = tab_order
                            .iter()
                            .filter_map(|id| tabs.get(id))
                            .filter(|t| !t.incognito)
                            .map(|t| t.url.clone())
                            .collect();
                        storage::save_data(&data);
                        *control_flow = ControlFlow::Exit;
                    }
                },
            },
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn newtab_page_has_the_attributes_that_get_replaced() {
        assert!(NEWTAB_HTML.contains(NEWTAB_DEFAULT_ATTRS));
    }
}
