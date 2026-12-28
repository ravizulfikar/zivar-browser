//! Zivar's own pages, such as zivar://settings. The toolbar's webview draws them over the page of
//! their tab. That page itself stays empty, and is there so that Back, Forward and restoring the
//! session work as on any website.

/// The pages with the names of their tabs. `PANELS` in pages.js draws them.
const PAGES: [(&str, &str); 13] = [
    ("settings", "Settings"),
    ("bookmarks", "Bookmarks"),
    ("history", "History"),
    ("downloads", "Downloads"),
    ("passwords", "Passwords"),
    ("forms", "Form details"),
    ("workspaces", "Workspaces"),
    ("containers", "Containers"),
    ("agents", "AI agents"),
    ("developer", "Developer"),
    ("api", "API client"),
    ("utilities", "Dev utilities"),
    ("about", "About Zivar"),
];

const SCHEME: &str = "zivar://";
/// The empty page behind them. The part after `#` tells which one it is, so going from one to
/// another loads nothing.
const EMPTY_PAGE: &str = "rustbrowser://pages/";
const EMPTY_PAGE_ON_WINDOWS: &str = "http://rustbrowser.pages/";

/// The empty page. `attrs` are the attributes of the new tab page, which hold the theme. It has the
/// background of the page drawn over it, so nothing flashes when the tab opens.
pub fn empty_html(attrs: &str) -> String {
    format!(
        "<!DOCTYPE html><html {attrs}><head><title>Zivar</title><style>\
         html{{background:#121b27}}\
         html[data-theme=light]{{background:#f8fafc}}\
         html[data-theme=midnight]{{background:#101318}}\
         html[data-theme=rose]{{background:#1f181b}}\
         </style></head><body></body></html>"
    )
}

pub fn address(page: &str) -> String {
    format!("{SCHEME}{page}")
}

pub fn is_own(url: &str) -> bool {
    url.starts_with(SCHEME)
}

pub fn title(url: &str) -> Option<&'static str> {
    let name = url.strip_prefix(SCHEME)?;
    PAGES.iter().find(|(page, _)| *page == name).map(|(_, title)| *title)
}

/// Reads what somebody typed: zivar://settings, and also zivar:settings or zivar::settings.
/// An unknown page leads to the settings.
pub fn typed(input: &str) -> Option<String> {
    let input = input.trim().to_ascii_lowercase();
    let name = input.strip_prefix("zivar:")?.trim_matches([':', '/']);
    if name.contains(char::is_whitespace) {
        return None;
    }
    let known = PAGES.iter().find(|(page, _)| *page == name);
    Some(address(known.map_or("settings", |(page, _)| page)))
}

/// The address that the engine loads for one of these pages.
pub fn empty_page(url: &str) -> Option<String> {
    url.strip_prefix(SCHEME).map(|name| format!("{EMPTY_PAGE}#{name}"))
}

/// The opposite of `empty_page`.
pub fn from_empty_page(url: &str) -> Option<String> {
    let rest = url.strip_prefix(EMPTY_PAGE_ON_WINDOWS).or_else(|| url.strip_prefix(EMPTY_PAGE))?;
    typed(&address(rest.trim_start_matches('#')))
}

pub fn is_empty_page(url: &str) -> bool {
    url.starts_with(EMPTY_PAGE_ON_WINDOWS) || url.starts_with(EMPTY_PAGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_to_type_a_page_leads_to_it() {
        for input in ["zivar://settings", "zivar::settings", " Zivar:Settings ", "zivar://settings/"] {
            assert_eq!(typed(input).as_deref(), Some("zivar://settings"), "{input}");
        }
        assert_eq!(typed("zivar://history").as_deref(), Some("zivar://history"));
        assert_eq!(typed("zivar://nothing").as_deref(), Some("zivar://settings"));
        for other in ["zivar browser", "zivar: apa itu", "zivar.my.id", "https://zivar.my.id/"] {
            assert_eq!(typed(other), None, "{other}");
        }
    }

    #[test]
    fn the_engine_address_leads_back_to_the_page() {
        for (page, title_) in PAGES {
            let url = address(page);
            assert_eq!(from_empty_page(&empty_page(&url).unwrap()), Some(url.clone()));
            assert_eq!(title(&url), Some(title_));
        }
        assert_eq!(from_empty_page("http://rustbrowser.pages/#api").as_deref(), Some("zivar://api"));
        assert_eq!(from_empty_page("http://rustbrowser.newtab/"), None);
        assert_eq!(empty_page("https://a.id/"), None);
    }
}
