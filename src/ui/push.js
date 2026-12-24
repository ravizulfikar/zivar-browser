// Runs in every page before its own scripts. WebView2 has no push service, so this hands push
// subscriptions to the browser, which keeps the connection to the push server itself.
(function () {
  if (window !== window.top || !window.isSecureContext || !window.chrome || !window.chrome.webview) return;
  const send = (message) => window.ipc.postMessage(JSON.stringify(message));

  // A service worker can focus a page when its notification is clicked. The page only gets the
  // event, so the browser is told and brings the tab to the front if it is not there already.
  window.addEventListener("focus", (event) => {
    if (event.target === window && event.isTrusted) send({ type: "page_focused" });
  });

  // A click on a notification brings its page to the front, unless the page prevents that.
  const NativeNotification = window.Notification;
  const shown = new Set();
  if (NativeNotification) {
    window.Notification = new Proxy(NativeNotification, {
      construct(target, args, newTarget) {
        const notification = Reflect.construct(target, args, newTarget);
        shown.add(notification);
        notification.addEventListener("close", () => shown.delete(notification));
        send({ type: "notification_shown", stays: notification.requireInteraction });
        notification.addEventListener("click", (event) => {
          setTimeout(() => {
            if (!event.defaultPrevented) send({ type: "focus_tab" });
          });
        });
        return notification;
      },
    });
  }

  // Nobody can answer a notification whose page is gone, and it would keep the browser running.
  const closeShown = () => shown.forEach((notification) => notification.close());
  window.addEventListener("pagehide", closeShown);
  window.chrome.webview.addEventListener("message", (event) => {
    if (!event.data || !event.data.zivarCloseNotifications) return;
    closeShown();
    send({ type: "notifications_closed" });
  });

  if (!window.PushManager || !window.ServiceWorkerRegistration) return;
  const waiting = new Map();
  let nextRequest = 1;
  window.chrome.webview.addEventListener("message", (event) => {
    const answer = event.data && event.data.zivarPush;
    const done = answer && waiting.get(answer.request);
    if (!done) return;
    waiting.delete(answer.request);
    done(answer);
  });

  function ask(op, scope, key) {
    return new Promise((resolve, reject) => {
      const request = nextRequest++;
      waiting.set(request, (answer) => {
        if (answer.error) reject(new DOMException(answer.message, answer.error));
        else resolve(answer.value);
      });
      send({ type: "push", op, request, scope, key: key || "" });
    });
  }

  const toBytes = (text) => {
    const raw = atob(text.replace(/-/g, "+").replace(/_/g, "/"));
    return Uint8Array.from(raw, (c) => c.charCodeAt(0));
  };
  const toText = (bytes) =>
    btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");

  // The browser's own objects refuse to be made by script, so these only share their prototype.
  function lookLike(type, values) {
    const object = Object.create(type ? type.prototype : Object.prototype);
    for (const [name, value] of Object.entries(values)) {
      Object.defineProperty(object, name, { value, enumerable: true });
    }
    return object;
  }

  function makeSubscription(found, scope) {
    if (!found) return null;
    const options = lookLike(window.PushSubscriptionOptions, {
      userVisibleOnly: true,
      applicationServerKey: toBytes(found.serverKey).buffer,
    });
    return lookLike(window.PushSubscription, {
      endpoint: found.endpoint,
      expirationTime: null,
      options,
      getKey: (name) => (name === "p256dh" || name === "auth" ? toBytes(found[name]).buffer : null),
      toJSON: () => ({
        endpoint: found.endpoint,
        expirationTime: null,
        keys: { p256dh: found.p256dh, auth: found.auth },
      }),
      unsubscribe: () => ask("unsubscribe", scope),
    });
  }

  function readServerKey(options) {
    if (!options || options.userVisibleOnly !== true) {
      throw new DOMException("Push subscriptions must have userVisibleOnly set to true.", "NotAllowedError");
    }
    const key = options.applicationServerKey;
    if (!key) {
      throw new DOMException("Registration failed - missing applicationServerKey", "AbortError");
    }
    let bytes;
    try {
      if (typeof key === "string") bytes = toBytes(key);
      else if (ArrayBuffer.isView(key)) bytes = new Uint8Array(key.buffer, key.byteOffset, key.byteLength);
      else bytes = new Uint8Array(key);
    } catch (_) {
      throw new DOMException("The provided applicationServerKey is not encoded as base64url without padding.", "InvalidCharacterError");
    }
    if (bytes.length !== 65 || bytes[0] !== 4) {
      throw new DOMException("The provided applicationServerKey is not valid.", "InvalidAccessError");
    }
    return toText(bytes);
  }

  const show = ServiceWorkerRegistration.prototype.showNotification;
  ServiceWorkerRegistration.prototype.showNotification = async function (...args) {
    if (!(await ask("enabled", this.scope))) throw new TypeError("Notifications are turned off in the browser.");
    return show.apply(this, args);
  };

  // Remembers which service worker a PushManager belongs to, which it does not tell by itself.
  const scopes = new WeakMap();
  const manager = Object.getOwnPropertyDescriptor(ServiceWorkerRegistration.prototype, "pushManager");
  if (!manager || !manager.get) return;
  Object.defineProperty(ServiceWorkerRegistration.prototype, "pushManager", {
    ...manager,
    get() {
      const own = manager.get.call(this);
      scopes.set(own, this);
      return own;
    },
  });

  Object.assign(PushManager.prototype, {
    async subscribe(options) {
      const registration = scopes.get(this);
      const key = readServerKey(options);
      if (!registration.active && !registration.waiting && !registration.installing) {
        throw new DOMException("Subscription failed - no active Service Worker", "AbortError");
      }
      if ((await NativeNotification.requestPermission()) !== "granted") {
        throw new DOMException("Registration failed - permission denied", "NotAllowedError");
      }
      return makeSubscription(await ask("subscribe", registration.scope, key), registration.scope);
    },
    async getSubscription() {
      const { scope } = scopes.get(this);
      return makeSubscription(await ask("get", scope), scope);
    },
  });
})();
