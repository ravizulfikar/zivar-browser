//! Zivar's own pages for websites that cannot be opened. They take the place of the error
//! pages of WebView2, which carry the name of Microsoft Edge.

/// A function that takes the theme and the search engine.
const ERROR_JS: &str = include_str!("ui/error.js");
/// The script fills this page, as it does with every other error page.
pub const CRASH_HTML: &str = "<!DOCTYPE html><html lang=\"en\"><head></head><body></body></html>";

/// The script that has to run before every page. It does nothing on pages that are not an error.
/// `attrs` are the attributes of the new tab page, which hold the same two settings.
pub fn script(attrs: &str) -> String {
    let value = |name: &str| {
        let start = attrs.find(&format!("{name}=\"")).map(|at| at + name.len() + 2);
        start.and_then(|at| attrs[at..].split('"').next()).unwrap_or_default()
    };
    let code = ERROR_JS.trim_end();
    format!("{code}(\"{}\", \"{}\");\n", value("data-theme"), value("data-search"))
}

/// The page to show in place of one that crashed.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn crash_url(crashed: &str) -> String {
    let query: String = url::form_urlencoded::byte_serialize(crashed.as_bytes()).collect();
    format!("rustbrowser://crash/?url={query}")
}

/// WebView2 loads custom schemes through a stand-in http address, so both forms occur.
pub fn is_crash_page(url: &str) -> bool {
    url.starts_with("rustbrowser://crash/") || url.starts_with("http://rustbrowser.crash/")
}

pub fn is_error_page(url: &str) -> bool {
    url.starts_with("chrome-error://") || is_crash_page(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_gets_theme_and_search_engine() {
        let script = script(r#"data-theme="rose" data-search="brave""#);
        assert!(script.ends_with("})(\"rose\", \"brave\");\n"));
    }

    #[test]
    fn crash_page_keeps_the_whole_address() {
        let url = crash_url("https://example.com/a?b=c&d=e#f");
        assert_eq!(url, "rustbrowser://crash/?url=https%3A%2F%2Fexample.com%2Fa%3Fb%3Dc%26d%3De%23f");
        assert!(is_crash_page(&url));
    }

    #[test]
    fn websites_are_not_error_pages() {
        assert!(is_error_page("chrome-error://chromewebdata/"));
        assert!(is_error_page("http://rustbrowser.crash/?url=x"));
        assert!(!is_error_page("http://rustbrowser.crash.example.com/"));
        assert!(!is_error_page("https://example.com/?chrome-error://"));
        assert!(!is_crash_page("http://rustbrowser.newtab/"));
    }
}
