// Replaces the browser engine's own error pages with Zivar's. It runs before every page, so it
// must leave at once when the page is not an error. Certificate errors forbid markup from
// strings, so everything is built with createElement.
(function (theme, search) {
  "use strict";
  // src/lang.rs has put the text into the language of the person.
  const tr = (text, ...values) => text.replace(/\{(\d)\}/g, (all, at) => values[at] ?? all);
  const crashed = location.protocol === "http:" && location.hostname === "rustbrowser.crash";
  if (location.protocol !== "chrome-error:" && !crashed) return;

  const CSS = `
    :root {
      color-scheme: dark;
      --bg: #1a2431; --globe: #243142; --hover: rgba(170, 205, 240, .1);
      --text: #e9f0f7; --muted: #9aacbf;
      --accent: #33b5e5; --on-accent: #04202c; --broken: #ff7a7d;
    }
    html[data-theme="light"] {
      color-scheme: light;
      --bg: #f8fafc; --globe: #dde7ef; --hover: rgba(20, 60, 95, .08);
      --text: #13202d; --muted: #51667a;
      --accent: #00779f; --on-accent: #fff; --broken: #c93434;
    }
    html[data-theme="midnight"] {
      --bg: #171a21; --globe: #232833; --hover: rgba(190, 205, 230, .09);
      --text: #eaedf2; --muted: #98a1b0;
      --accent: #60a5fa; --on-accent: #061a33;
    }
    html[data-theme="rose"] {
      --bg: #292024; --globe: #382c31; --hover: rgba(245, 205, 220, .09);
      --text: #f4ecee; --muted: #b5a3a9;
      --accent: #e88aa4; --on-accent: #330d19; --broken: #ffb066;
    }
    /* Force dark mode must not turn these colors around. */
    html[data-theme], html[data-theme] svg { filter: none !important; }
    html[data-theme] { background: var(--bg) !important; }
    html:not([data-zivar]) body { visibility: hidden !important; }
    html:not([data-frame]) { scrollbar-gutter: stable both-edges; }
    * { box-sizing: border-box; margin: 0; padding: 0; }
    body {
      min-height: 100vh;
      padding: clamp(32px, 17vh, 168px) 32px 48px;
      background: var(--bg);
      color: var(--text);
      font: 15px/1.55 "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif;
      overflow-wrap: anywhere;
    }
    main { max-width: 540px; margin: 0 auto; }
    svg { display: block; width: 104px; height: 104px; margin: 0 0 32px -6px; }
    .globe { fill: var(--globe); }
    .meridian { stroke: var(--muted); stroke-opacity: .35; stroke-width: 1.1; }
    .z { stroke: var(--accent); stroke-width: 3.2; stroke-linecap: round; stroke-linejoin: round; }
    .z.broken { stroke: var(--broken); stroke-width: 2.6; stroke-dasharray: .01 4.6; }
    h1 {
      font: 600 28px/1.25 "Segoe UI Variable Display", "Segoe UI", system-ui, sans-serif;
      letter-spacing: -.01em;
      text-wrap: balance;
    }
    p { margin-top: 12px; color: var(--muted); }
    ul { margin-top: 20px; padding-left: 18px; }
    li { padding-left: 4px; }
    li + li { margin-top: 6px; }
    li::marker { color: var(--muted); }
    .actions { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 32px; }
    button, a.button {
      min-height: 38px;
      padding: 7px 20px;
      border: none;
      border-radius: 19px;
      background: transparent;
      color: var(--text);
      font: inherit;
      font-size: 14px;
      line-height: 24px;
      text-decoration: none;
      cursor: default;
    }
    button:hover, a.button:hover { background: var(--hover); }
    button.primary { background: var(--accent); color: var(--on-accent); font-weight: 600; }
    button.primary:hover { filter: brightness(1.08); }
    :focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
    .code { margin-top: 32px; font-size: 12px; user-select: text; }
    dl { display: grid; grid-template-columns: max-content 1fr; gap: 4px 16px; margin-top: 16px; }
    dt { color: var(--muted); }
    #details { margin-top: 24px; }
    #details p { margin-top: 0; }
    #details .actions { margin-top: 16px; }
    #details button { color: var(--broken); margin-left: -20px; }
    [hidden] { display: none !important; }

    /* Inside another page there is rarely room for more than the name of the problem. */
    html[data-frame] body {
      display: grid; place-items: center; min-height: 100vh; padding: 12px; overflow: hidden;
    }
    html[data-frame] main { max-width: 360px; text-align: center; }
    html[data-frame] svg { width: 48px; height: 48px; margin: 0 auto 12px; }
    html[data-frame] h1 { font-size: 15px; }
    html[data-frame] .actions { justify-content: center; margin-top: 12px; }
    html[data-frame] :is(p, ul) { display: none; }
    @media (max-width: 240px), (max-height: 190px) {
      html[data-frame] :is(h1, .actions) { display: none; }
      html[data-frame] svg { margin: 0 auto; }
    }
    @media (max-width: 119px), (max-height: 71px) {
      html[data-frame] main { display: none; }
    }
  `;

  const ENGINES = {
    google: "https://www.google.com/search?q=",
    brave: "https://search.brave.com/search?q=",
    bing: "https://www.bing.com/search?q=",
    duckduckgo: "https://duckduckgo.com/?q=",
  };

  // Which stroke of the Z is broken shows where it went wrong: the top one stands for this
  // computer, the diagonal for the way to the website and the bottom one for the website.
  const COMPUTER = 0, WAY = 1, WEBSITE = 2;
  const STROKES = [
    "M5.2 10.6Q16 7.4 26.3 10.6",
    "M26.3 10.6 5.7 21.4",
    "M5.7 21.4Q16 24.6 26.8 21.4",
  ];

  const isThisComputer = (host) => /^(localhost|.+\.localhost|127\.[\d.]+|\[::1\])$/i.test(host);

  function httpError(status, host) {
    if (status === 404 || status === 410) return {
      broken: WEBSITE,
      title: tr("This page doesn't exist"),
      text: tr("{0} has no page at this address. It may have been moved or deleted.", host),
      tips: [tr("Check the address for typing mistakes"), tr("Start from the home page of {0}", host)],
    };
    if (status === 401 || status === 403) return {
      broken: WEBSITE,
      title: tr("You don't have access to this page"),
      text: tr("{0} did not allow this page to be opened.", host),
      tips: [tr("Sign in to the website first, if it has accounts")],
    };
    if (status === 429) return {
      broken: WEBSITE,
      title: tr("{0} wants you to slow down", host),
      text: tr("It received too many requests from your connection."),
      tips: [tr("Wait a few minutes, then try again")],
    };
    if (status >= 500) return {
      broken: WEBSITE,
      title: tr("{0} isn't working right now", host),
      text: tr("The website ran into a problem of its own. Your computer and connection are fine."),
      tips: [tr("Try again in a few minutes")],
    };
    return {
      broken: WEBSITE,
      title: tr("{0} sent an empty page", host),
      text: tr("The website answered with an error and nothing to show."),
      tips: [tr("Try again in a few minutes")],
    };
  }

  function describe(code, host) {
    const http = /^HTTP ERROR (\d+)$/.exec(code);
    if (http) return httpError(Number(http[1]), host);

    switch (code) {
      case "ERR_INTERNET_DISCONNECTED":
      case "DNS_PROBE_FINISHED_NO_INTERNET":
        return {
          broken: COMPUTER,
          title: tr("You're offline"),
          text: tr("This computer isn't connected to the internet. The page opens by itself once the connection is back."),
          tips: [tr("Check the Wi-Fi or the network cable"), tr("Turn off airplane mode"), tr("Restart the modem or router")],
          whenOnline: true,
        };
      case "ERR_NAME_NOT_RESOLVED":
      case "ERR_NAME_RESOLUTION_FAILED":
      case "DNS_PROBE_POSSIBLE":
      case "DNS_PROBE_STARTED":
      case "DNS_PROBE_NOT_RUN":
      case "DNS_PROBE_FINISHED_INCONCLUSIVE":
      case "DNS_PROBE_FINISHED_NXDOMAIN":
        return {
          broken: WAY,
          title: tr("Can't find {0}", host),
          text: tr("No website was found at this address."),
          tips: [tr("Check the address for typing mistakes"), tr("Check your internet connection")],
          searchFor: host,
          whenOnline: true,
        };
      case "DNS_PROBE_FINISHED_BAD_CONFIG":
      case "DNS_PROBE_FINISHED_BAD_SECURE_CONFIG":
      case "ERR_DNS_TIMED_OUT":
        return {
          broken: COMPUTER,
          title: tr("Can't look up website addresses"),
          text: tr("The DNS server that turns names into addresses isn't answering."),
          tips: [tr("Check the DNS server in Zivar, under Settings > Network"), tr("Restart the modem or router"), tr("Check the DNS settings in Windows")],
          whenOnline: true,
        };
      case "ERR_CONNECTION_REFUSED":
        return isThisComputer(host) ? {
          broken: WEBSITE,
          title: tr("Nothing is running at this address"),
          text: tr("{0} is this computer, and no server on it accepts connections here.", host),
          tips: [tr("Check that your local server is running"), tr("Check the port number in the address")],
        } : {
          broken: WEBSITE,
          title: tr("{0} refused to connect", host),
          text: tr("The website may be down, or something on the way is blocking it."),
          tips: [tr("Try again in a few minutes"), tr("Check your firewall, proxy or VPN"), tr("Ask your internet provider whether they block this website")],
        };
      case "ERR_CONNECTION_TIMED_OUT":
      case "ERR_TIMED_OUT":
        return {
          broken: WAY,
          title: tr("{0} took too long to answer", host),
          text: tr("The website may be busy or down, or your connection may be slow."),
          tips: [tr("Try again in a few minutes"), tr("Check your internet connection"), tr("Check your firewall, proxy or VPN")],
        };
      case "ERR_CONNECTION_RESET":
      case "ERR_CONNECTION_CLOSED":
      case "ERR_CONNECTION_ABORTED":
      case "ERR_CONNECTION_FAILED":
      case "ERR_EMPTY_RESPONSE":
      case "ERR_SOCKET_NOT_CONNECTED":
      case "ERR_HTTP2_PROTOCOL_ERROR":
      case "ERR_QUIC_PROTOCOL_ERROR":
      case "ERR_INCOMPLETE_CHUNKED_ENCODING":
      case "ERR_CONTENT_LENGTH_MISMATCH":
        return {
          broken: WAY,
          title: tr("The connection to {0} was cut off", host),
          text: tr("It ended before the page arrived."),
          tips: [tr("Check your internet connection"), tr("Check your firewall, proxy or VPN")],
        };
      case "ERR_NETWORK_CHANGED":
      case "ERR_NETWORK_IO_SUSPENDED":
        return {
          broken: COMPUTER,
          title: tr("Your network changed"),
          text: tr("The connection switched while the page was loading."),
          tips: [],
          whenOnline: true,
        };
      case "ERR_ADDRESS_UNREACHABLE":
      case "ERR_NETWORK_ACCESS_DENIED":
        return {
          broken: WAY,
          title: tr("Can't reach {0}", host),
          text: tr("There is no way to this address from your network."),
          tips: [tr("Check your internet connection"), tr("Check your firewall, proxy or VPN")],
          whenOnline: true,
        };
      case "ERR_PROXY_CONNECTION_FAILED":
      case "ERR_TUNNEL_CONNECTION_FAILED":
      case "ERR_PROXY_AUTH_UNSUPPORTED":
      case "ERR_MANDATORY_PROXY_CONFIGURATION_FAILED":
        return {
          broken: COMPUTER,
          title: tr("The proxy server isn't working"),
          text: tr("Zivar is set to use a proxy, and it didn't pass the page on."),
          tips: [tr("Check the proxy in Zivar, under Settings > Network"), tr("If Zivar uses the proxy of the system, check it in Windows Settings, under Network and internet"), tr("Turn off your VPN and try again")],
        };
      case "ERR_TOO_MANY_REDIRECTS":
        return {
          broken: WEBSITE,
          title: tr("{0} keeps sending you around in circles", host),
          text: tr("The website redirected too many times. Old cookies are often the cause."),
          tips: [tr("Click the icon left of the address and choose Clear this site's data")],
        };
      case "ERR_FILE_NOT_FOUND":
        return {
          broken: COMPUTER,
          title: tr("This file doesn't exist"),
          text: host,
          tips: [tr("Check the name and folder for typing mistakes"), tr("Check whether the file was moved, renamed or deleted")],
        };
      case "ERR_ACCESS_DENIED":
        return {
          broken: COMPUTER,
          title: tr("This file can't be opened"),
          text: tr("Windows doesn't allow it, or another program is using the file."),
          tips: [tr("Close other programs that use the file"), tr("Check the permissions of the file")],
        };
      case "ERR_CACHE_MISS":
        return {
          broken: WAY,
          title: tr("This page needs its form sent again"),
          text: tr("It was made from a form that you filled in. Trying again repeats what you did then, such as a payment or an order."),
          tips: [],
        };
      case "ERR_UNSAFE_PORT":
        return {
          broken: COMPUTER,
          title: tr("This address uses a blocked port"),
          text: tr("The port number is reserved for something other than websites, so it is blocked for your safety."),
          tips: [tr("Check the number after the colon in the address")],
          noRetry: true,
        };
      case "ERR_BLOCKED_BY_RESPONSE":
      case "ERR_BLOCKED_BY_CSP":
        return {
          broken: WEBSITE,
          title: framed ? tr("{0} can't be shown inside another page", host) : tr("The website blocked this page"),
          text: tr("{0} doesn't allow the page to be opened this way.", host),
          tips: [tr("Open the address in a new tab")],
        };
      case "ERR_BLOCKED_BY_CLIENT":
      case "ERR_BLOCKED_BY_ADMINISTRATOR":
        return {
          broken: COMPUTER,
          title: tr("This page was blocked"),
          text: tr("A setting on this computer stops it from opening."),
          tips: [],
        };
    }
    if (/^ERR_(SSL|CERT|BAD_SSL)/.test(code)) return {
      broken: WAY,
      title: tr("Can't connect securely to {0}", host),
      text: tr("The website's secure connection is set up wrong or is too old."),
      tips: [tr("Try again in a few minutes"), tr("Check the date and time on this computer")],
    };
    return {
      broken: WAY,
      title: tr("This page can't be opened"),
      text: tr("Something went wrong while loading {0}.", host),
      tips: [tr("Check your internet connection")],
    };
  }

  function describeCertificate(code, host, data) {
    const reason = {
      ERR_CERT_DATE_INVALID: tr("The website's certificate has expired or isn't valid yet. "),
      ERR_CERT_COMMON_NAME_INVALID: tr("The website's certificate belongs to a different website. "),
      ERR_CERT_AUTHORITY_INVALID: tr("The website's certificate wasn't issued by a trusted organization. "),
      ERR_CERT_REVOKED: tr("The website's certificate has been withdrawn. "),
    }[code] || "";
    const page = {
      broken: WAY,
      title: tr("The connection to {0} isn't private", host),
      text: reason + tr("Someone could read or change what you send, such as passwords, messages and card numbers."),
      tips: [],
      certificate: data,
    };
    if (data.bad_clock) {
      page.broken = COMPUTER;
      page.title = tr("The clock on this computer is wrong");
      page.text = tr("Secure websites such as {0} can't be checked until the date and time are right.", host);
      page.tips = [tr("Set the date and time in Windows Settings, then try again")];
    }
    return page;
  }

  const framed = window.top !== window;
  const crashedUrl = (crashed && new URLSearchParams(location.search).get("url")) || "";
  const make = (tag, props, ...children) => {
    const el = Object.assign(document.createElement(tag), props);
    el.append(...children);
    return el;
  };

  function mark(broken) {
    const draw = (tag, attrs) => {
      const el = document.createElementNS("http://www.w3.org/2000/svg", tag);
      for (const name in attrs) el.setAttribute(name, attrs[name]);
      return el;
    };
    const svg = draw("svg", { viewBox: "0 0 32 32", fill: "none", "aria-hidden": "true" });
    svg.append(
      draw("circle", { class: "globe", cx: 16, cy: 16, r: 15 }),
      draw("ellipse", { class: "meridian", cx: 16, cy: 16, rx: 6.6, ry: 14.2 }),
    );
    // The whole strokes go last, on top of the ends of the broken one.
    const strokes = STROKES.map((d, i) =>
      draw("path", { class: broken === i || broken === "all" ? "z broken" : "z", d }));
    strokes.sort((a, b) => b.classList.contains("broken") - a.classList.contains("broken"));
    svg.append(...strokes);
    return svg;
  }

  function certificateActions(data, host) {
    // A new tab can count one page too many until this one has finished loading.
    const canGoBack = () => history.length > 1;
    const back = make("button", { className: "primary" });
    const label = () => { back.textContent = canGoBack() ? tr("Go back") : tr("Go to the new tab page"); };
    label();
    window.addEventListener("load", label);
    back.addEventListener("click", () => {
      if (canGoBack()) history.back();
      else location.href = "http://rustbrowser.newtab/";
    });
    const more = make("button", { textContent: tr("Details") });
    more.setAttribute("aria-expanded", "false");
    more.setAttribute("aria-controls", "details");

    const list = make("dl");
    for (const [name, value] of [[tr("Issued to"), data.subject], [tr("Issued by"), data.issuer], [tr("Expires on"), data.expirationDate]]) {
      if (value) list.append(make("dt", { textContent: name }), make("dd", { textContent: value }));
    }
    const details = make("section", { id: "details", hidden: true });
    if (data.overridable) {
      const proceed = make("button", { textContent: tr("Continue to {0} anyway", host) });
      proceed.addEventListener("click", () => window.certificateErrorPageController.proceed());
      details.append(
        make("p", { textContent: tr("Continue only if you know why this happens, for example on your own server or a device in your network.") }),
        list,
        make("div", { className: "actions" }, proceed),
      );
    } else {
      details.append(
        make("p", { textContent: tr("{0} only allows secure connections, so it can't be opened until the website fixes this.", host) }),
        list,
      );
    }
    more.addEventListener("click", () => {
      details.hidden = !details.hidden;
      more.setAttribute("aria-expanded", String(!details.hidden));
    });
    return [make("div", { className: "actions" }, back, retryButton(""), more), details];
  }

  function retryButton(className) {
    const button = make("button", { className, textContent: tr("Try again") });
    button.addEventListener("click", retry);
    return button;
  }

  function retry() {
    if (!crashed) return location.reload();
    // The page that crashed comes right before this one, unless it never got to load.
    if (history.length > 1) history.back();
    else if (/^https?:/i.test(crashedUrl)) location.replace(crashedUrl);
  }

  function show(page, code, host) {
    document.title = host;
    // An ad that Zivar blocked leaves an empty answer, which should not leave a message either.
    if (framed && code === "HTTP ERROR 403") {
      document.body.replaceChildren();
      style.remove();
      return;
    }

    const main = make("main", {}, mark(page.broken), make("h1", { textContent: page.title }), make("p", { textContent: page.text }));
    if (page.tips.length) main.append(make("ul", {}, ...page.tips.map((tip) => make("li", { textContent: tip }))));
    if (page.certificate) {
      main.append(...certificateActions(page.certificate, host));
    } else {
      const actions = make("div", { className: "actions" });
      if (!page.noRetry) actions.append(retryButton("primary"));
      if (page.searchFor && !framed) {
        actions.append(make("a", {
          className: "button",
          href: (ENGINES[document.documentElement.dataset.search] || ENGINES.google) + encodeURIComponent(page.searchFor),
          textContent: tr("Search the web for it"),
        }));
      }
      if (actions.children.length) main.append(actions);
    }
    if (code) main.append(make("p", { className: "code", textContent: code }));
    document.body.replaceChildren(main);
    whenOnline = !!page.whenOnline;
  }

  let whenOnline = false;
  window.addEventListener("online", () => { if (whenOnline) location.reload(); });

  // The original page's scripts miss the elements that are gone. Nobody needs to see that.
  if (!crashed) {
    window.addEventListener("error", (e) => {
      e.preventDefault();
      e.stopImmediatePropagation();
    }, true);
  }

  const style = document.createElement("style");
  style.textContent = CSS;

  function prepare() {
    const root = document.documentElement;
    root.dataset.theme = theme;
    root.dataset.search = search;
    if (framed) root.dataset.frame = "";
    root.append(style);
  }

  // The original page is hidden as soon as it exists, so that it never flashes up.
  if (document.documentElement) prepare();
  else {
    new MutationObserver((_, observer) => {
      if (!document.documentElement) return;
      observer.disconnect();
      prepare();
    }).observe(document, { childList: true });
  }

  document.addEventListener("DOMContentLoaded", () => {
    // Reloading a crash page, or going back to it, means the page that crashed.
    const arrival = performance.getEntriesByType("navigation")[0];
    if (crashed && arrival && arrival.type !== "navigate") return retry();
    try {
      let page, code, host;
      if (crashed) {
        try { host = new URL(crashedUrl).hostname; } catch (_) {}
        host = host || tr("This page");
        code = "";
        page = {
          broken: "all",
          title: tr("This page stopped working"),
          text: tr("{0} crashed or ran out of memory.", host),
          tips: [tr("If it keeps happening, close tabs that you don't need")],
        };
      } else {
        const data = typeof loadTimeDataRaw === "undefined" ? null : loadTimeDataRaw;
        // Other warnings, such as a Wi-Fi sign-in page, keep the original page and its buttons.
        if (!data || !data.errorCode || (data.type && data.type !== "SSL")) throw new Error(tr("unknown page"));
        code = String(data.errorCode).replace(/^net::/, "");
        if (data.type === "SSL") {
          const name = /<strong>([^<]+)<\/strong>/.exec(data.primaryParagraph || "");
          host = name ? name[1] : tr("this website");
          page = describeCertificate(code, host, data);
        } else {
          host = data.title || tr("this website");
          page = describe(code, host);
          // The engine looks into DNS errors and reports what it finds a moment later.
          window.updateForDnsProbe = (found) => {
            const newCode = found && found.errorCode;
            if (newCode) show(describe(newCode, host), newCode, host);
          };
        }
      }
      const root = document.documentElement;
      root.lang = "en";
      root.dir = "ltr";
      root.removeAttribute("class");
      root.removeAttribute("style");
      for (const { name } of [...document.body.attributes]) document.body.removeAttribute(name);
      document.head.replaceChildren(style);
      show(page, code, host);
      root.dataset.zivar = "";
    } catch (_) {
      style.remove();
    }
  });
})
