use std::sync::atomic::{AtomicU64, Ordering};
use url::Url;

/// Ad domains blocked everywhere: page navigations, iframes and page resources.
const BLOCKED_DOMAINS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adnxs.com",
    "taboola.com",
    "outbrain.com",
    "ads.yahoo.com",
    "scorecardresearch.com",
    "popads.net",
    "adservice.google.com",
    "amazon-adsystem.com",
];

/// Ad and tracker domains blocked only as third-party page resources, so their own
/// websites can still be opened. Tag managers and consent tools are left out on
/// purpose because sites often break without them.
const BLOCKED_RESOURCE_DOMAINS: &[&str] = &[
    "2mdn.net",
    "3lift.com",
    "adcolony.com",
    "adform.net",
    "adroll.com",
    "adsafeprotected.com",
    "adsrvr.org",
    "adsterra.com",
    "bidswitch.net",
    "bluekai.com",
    "casalemedia.com",
    "chartbeat.net",
    "clarity.ms",
    "criteo.com",
    "criteo.net",
    "demdex.net",
    "doubleverify.com",
    "exoclick.com",
    "google-analytics.com",
    "gumgum.com",
    "hotjar.com",
    "indexww.com",
    "innovid.com",
    "krxd.net",
    "mgid.com",
    "moatads.com",
    "openx.net",
    "propellerads.com",
    "pubmatic.com",
    "quantserve.com",
    "revcontent.com",
    "rlcdn.com",
    "rubiconproject.com",
    "sharethrough.com",
    "smartadserver.com",
    "teads.tv",
    "yieldmo.com",
];

/// Requests blocked since the last `take_blocked_requests` call. A page can trigger
/// hundreds of them, so they are counted here instead of refreshing the UI each time.
static BLOCKED_REQUESTS: AtomicU64 = AtomicU64::new(0);

fn host_of(raw_url: &str) -> Option<String> {
    Some(Url::parse(raw_url).ok()?.host_str()?.to_ascii_lowercase())
}

fn matching_domain(host: &str, domains: &[&'static str]) -> Option<&'static str> {
    domains.iter().copied().find(|domain| {
        host.strip_suffix(domain)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    })
}

pub fn should_block_url(raw_url: &str) -> bool {
    host_of(raw_url).is_some_and(|host| matching_domain(&host, BLOCKED_DOMAINS).is_some())
}

/// Decides whether a request made by the page at `page_url` is stopped before download.
/// `is_document` is true for page and iframe loads.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn should_block_request(raw_url: &str, page_url: &str, is_document: bool) -> bool {
    let Some(host) = host_of(raw_url) else {
        return false;
    };
    if matching_domain(&host, BLOCKED_DOMAINS).is_some() {
        return true;
    }
    if is_document {
        return false;
    }
    let Some(domain) = matching_domain(&host, BLOCKED_RESOURCE_DOMAINS) else {
        return false;
    };
    host_of(page_url).is_none_or(|page| matching_domain(&page, &[domain]).is_none())
}

/// URL patterns for the WebView2 request filter. Only matching requests are sent to
/// the app, so ordinary page resources load without extra overhead.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn request_filters() -> impl Iterator<Item = String> {
    BLOCKED_DOMAINS
        .iter()
        .chain(BLOCKED_RESOURCE_DOMAINS)
        .flat_map(|domain| [format!("*://{domain}/*"), format!("*://*.{domain}/*")])
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn count_blocked_request() {
    BLOCKED_REQUESTS.fetch_add(1, Ordering::Relaxed);
}

pub fn take_blocked_requests() -> u64 {
    BLOCKED_REQUESTS.swap(0, Ordering::Relaxed)
}

pub const COSMETIC_FILTER_JS: &str = r#"
(function() {
  if (window.__rustBrowserAdblockInjected) return;
  window.__rustBrowserAdblockInjected = true;
  const css = `
    ins.adsbygoogle,
    [id^="google_ads_"],
    [id*="taboola-"],
    [class*="taboola"],
    [class*="outbrain"],
    .ad-banner,
    .ad-container,
    .sponsored-content,
    iframe[src*="doubleclick.net"],
    iframe[src*="googlesyndication.com"] {
      display: none !important;
      visibility: hidden !important;
    }
  `;
  const inject = () => {
    const style = document.createElement('style');
    style.id = '__rust_browser_adblock_style';
    style.textContent = css;
    (document.head || document.documentElement).appendChild(style);
  };
  if (document.head || document.documentElement) {
    inject();
  } else {
    document.addEventListener('DOMContentLoaded', inject, { once: true });
  }
})();
"#;

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://news.example.com/article";

    #[test]
    fn blocks_ad_resources_and_iframes() {
        assert!(should_block_request("https://securepubads.g.doubleclick.net/tag/js/gpt.js", PAGE, false));
        assert!(should_block_request("https://googleads.g.doubleclick.net/pagead/ads", PAGE, true));
        assert!(should_block_request("https://static.CRITEO.net/js/ld/publishertag.js", PAGE, false));
    }

    #[test]
    fn allows_ordinary_and_lookalike_hosts() {
        assert!(!should_block_request("https://cdn.example.com/app.js", PAGE, false));
        assert!(!should_block_request("https://notcriteo.com/app.js", PAGE, false));
        assert!(!should_block_request("https://criteo.com.example.org/app.js", PAGE, false));
        assert!(!should_block_request("https://example.org/?next=https://x.criteo.com/", PAGE, false));
        assert!(!should_block_request("not a url", PAGE, false));
    }

    #[test]
    fn tracker_websites_can_still_be_opened() {
        assert!(!should_block_url("https://www.hotjar.com/"));
        assert!(!should_block_request("https://www.hotjar.com/", "about:blank", true));
        assert!(!should_block_request("https://static.hotjar.com/a.js", "https://www.hotjar.com/", false));
        assert!(should_block_request("https://static.hotjar.com/a.js", PAGE, false));
    }

    #[test]
    fn navigation_blocking_is_unchanged() {
        assert!(should_block_url("https://ad.doubleclick.net/click"));
        assert!(should_block_url("https://pagead2.googlesyndication.com/x"));
        assert!(!should_block_url("https://www.google.com/"));
    }
}
