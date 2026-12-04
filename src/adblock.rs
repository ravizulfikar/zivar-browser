use url::Url;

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
    "pagead2.googlesyndication.com",
    "amazon-adsystem.com",
];

pub fn should_block_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host_lower = host.to_ascii_lowercase();
    BLOCKED_DOMAINS
        .iter()
        .any(|domain| host_lower == *domain || host_lower.ends_with(&format!(".{domain}")))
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
