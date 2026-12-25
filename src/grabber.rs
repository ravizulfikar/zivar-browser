//! Finds the files of a website: reads a page and the pages behind its links, one after the other,
//! and lists the files that they lead to. What to download is up to the person.

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::download_engine::{Page, PageReader};
use crate::download_rules as rules;

pub const MAX_FILES: usize = 500;
const MAX_PAGES: usize = 300;
const MAX_DEPTH: u8 = 3;
/// Longer pages are only read up to here.
const LONGEST_PAGE: u64 = 4 * 1024 * 1024;
/// So that a small server has time for others as well.
const PAUSE: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Deserialize)]
pub struct Order {
    pub address: String,
    /// How many clicks away from the first page to look.
    pub depth: u8,
    /// Kinds of files or extensions, such as `video, pdf`. Empty for all kinds that Zivar knows.
    pub types: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Link {
    pub address: String,
    /// The page with the link.
    #[serde(skip)]
    pub page: String,
    pub name: String,
    pub kind: &'static str,
    /// Zero when it is not known yet.
    pub size: u64,
}

/// Where the search is after another page.
#[derive(Debug, Default, Serialize)]
pub struct Step {
    pub pages: usize,
    /// Pages that are still to be read.
    pub left: usize,
    pub links: Vec<Link>,
}

/// Which files the person looks for.
struct Wanted {
    kinds: Vec<&'static str>,
    extensions: Vec<String>,
}

impl Wanted {
    fn read(types: &str) -> Self {
        let mut wanted = Self { kinds: Vec::new(), extensions: Vec::new() };
        for word in types.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';')) {
            let word = word.trim_start_matches(['*', '.']).to_ascii_lowercase();
            match word.trim_end_matches('s') {
                "" => {}
                "video" => wanted.kinds.push("video"),
                "audio" | "music" | "song" => wanted.kinds.push("audio"),
                "image" | "picture" | "photo" => wanted.kinds.push("image"),
                "document" => wanted.kinds.push("document"),
                "archive" => wanted.kinds.push("archive"),
                "program" => wanted.kinds.push("program"),
                _ => wanted.extensions.push(word),
            }
        }
        wanted
    }

    fn has(&self, name: &str) -> bool {
        let kind = rules::kind_of(name);
        let is_any = self.kinds.is_empty() && self.extensions.is_empty();
        is_any && kind != "other" || self.kinds.contains(&kind) || self.extensions.contains(&rules::extension(name).to_ascii_lowercase())
    }
}

/// Reads the website of the order. `tell` hears about each page and answers whether to go on.
pub fn grab(reader: &PageReader, order: &Order, mut tell: impl FnMut(Step) -> bool) -> Result<(), String> {
    let mut start = Url::parse(order.address.trim())
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
        .ok_or("That is not a web address")?;
    start.set_fragment(None);
    let wanted = Wanted::read(&order.types);
    let depth = order.depth.min(MAX_DEPTH);
    let home = start.clone();
    let mut site = start.clone();
    let mut seen = HashSet::from([start.to_string()]);
    let mut waiting = VecDeque::from([(start, String::new(), 0)]);
    let (mut pages, mut files) = (0, 0);
    while let Some((url, from, clicks)) = waiting.pop_front() {
        let signs_in = url.origin() == home.origin();
        let answer = reader.read(url.as_str(), &from, signs_in, LONGEST_PAGE);
        let mut links = Vec::new();
        match answer {
            Err(message) if pages == 0 => return Err(message),
            Err(_) => {}
            Ok(Page::File { name, total }) => {
                if wanted.has(&name) || pages == 0 {
                    links.push(Link { address: url.into(), page: from, kind: rules::kind_of(&name), name, size: total.unwrap_or(0) });
                }
            }
            Ok(Page::Text { address, html }) => {
                let Ok(address) = Url::parse(&address) else { continue };
                if pages == 0 {
                    // The website may have sent the person to its real address.
                    site = address.clone();
                    seen.insert(address.to_string());
                }
                if is_same_site(&site, &address) {
                    for (link, leads_on) in read_links(&html, &address) {
                        if !seen.insert(link.to_string()) {
                            continue;
                        }
                        let name = rules::name_from_url(link.as_str());
                        if wanted.has(&name) {
                            links.push(Link { address: link.into(), page: address.to_string(), kind: rules::kind_of(&name), name, size: 0 });
                        } else if leads_on && clicks < depth && is_same_site(&site, &link) && may_be_page(&link, &name) {
                            waiting.push_back((link, address.to_string(), clicks + 1));
                        }
                    }
                }
            }
        }
        pages += 1;
        links.truncate(MAX_FILES - files);
        files += links.len();
        waiting.truncate(MAX_PAGES.saturating_sub(pages));
        let is_full = files >= MAX_FILES;
        if !tell(Step { pages, left: if is_full { 0 } else { waiting.len() }, links }) || is_full {
            break;
        }
        if !waiting.is_empty() {
            std::thread::sleep(PAUSE);
        }
    }
    Ok(())
}

fn is_same_site(one: &Url, other: &Url) -> bool {
    let name = |url: &Url| url.host_str().map(|host| host.trim_start_matches("www.").to_string());
    // Both ways to the same website count, but not another server on the same computer.
    let port = |url: &Url| url.port().filter(|port| !matches!(port, 80 | 443));
    name(one) == name(other) && port(one) == port(other)
}

/// Whether to open a link in search of more. Reading a page must not change anything there, so
/// links that sign out or delete something are left alone.
fn may_be_page(url: &Url, name: &str) -> bool {
    const PARTS_OF_PAGES: [&str; 14] =
        ["css", "js", "mjs", "json", "xml", "rss", "atom", "map", "woff", "woff2", "ttf", "eot", "webmanifest", "wasm"];
    const ACTIONS: [&str; 10] =
        ["logout", "log-out", "log_out", "signout", "sign-out", "sign_out", "logoff", "delete", "remove", "unsubscribe"];
    let address = format!("{}?{}", url.path(), url.query().unwrap_or_default()).to_ascii_lowercase();
    rules::kind_of(name) == "other"
        && !PARTS_OF_PAGES.contains(&rules::extension(name).to_ascii_lowercase().as_str())
        && !ACTIONS.iter().any(|action| address.contains(action))
}

/// The addresses in a page, and whether each may lead to another page.
fn read_links(html: &str, address: &Url) -> Vec<(Url, bool)> {
    let mut base = address.clone();
    let mut links = Vec::new();
    for tag in Tags(html) {
        let get = |name: &str| tag.attributes.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
        if tag.name == "base" {
            if let Some(url) = get("href").and_then(|href| address.join(href.trim()).ok()) {
                base = url;
            }
            continue;
        }
        let mut add = |link: &str, leads_on: bool| {
            let link = link.trim();
            if link.is_empty() || link.starts_with('#') {
                return;
            }
            if let Some(mut url) = base.join(link).ok().filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host()) {
                url.set_fragment(None);
                links.push((url, leads_on));
            }
        };
        match tag.name.as_str() {
            "a" | "area" | "iframe" | "frame" => {
                [get("href"), get("src")].into_iter().flatten().for_each(|link| add(link, true));
            }
            "img" | "source" | "video" | "audio" | "embed" | "track" | "object" => {
                for name in ["src", "data-src", "data-original", "poster", "data"] {
                    if let Some(link) = get(name) {
                        add(link, false);
                    }
                }
                for name in ["srcset", "data-srcset"] {
                    if let Some(link) = get(name).and_then(largest) {
                        add(link, false);
                    }
                }
            }
            _ => {}
        }
    }
    links
}

/// The picture with the most detail from a list such as `a.jpg 1x, b.jpg 2x`.
fn largest(list: &str) -> Option<&str> {
    let size = |entry: &str| entry.split_whitespace().nth(1).and_then(|size| size.trim_end_matches(['x', 'w']).parse::<f64>().ok()).unwrap_or(1.0);
    list.split(", ").map(str::trim).filter(|entry| !entry.is_empty()).max_by(|a, b| size(a).total_cmp(&size(b)))?.split_whitespace().next()
}

struct Tag {
    /// In lower case, like the names of the attributes.
    name: String,
    attributes: Vec<(String, String)>,
}

/// The opening tags of a page, in order. Comments and scripts do not count.
struct Tags<'a>(&'a str);

impl Iterator for Tags<'_> {
    type Item = Tag;

    fn next(&mut self) -> Option<Tag> {
        loop {
            let rest = &self.0[self.0.find('<')? + 1..];
            if let Some(comment) = rest.strip_prefix("!--") {
                self.0 = comment.find("-->").map_or("", |end| &comment[end + 3..]);
                continue;
            }
            let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
            if end == 0 {
                self.0 = rest;
                continue;
            }
            let name = rest[..end].to_ascii_lowercase();
            let (attributes, rest) = read_attributes(&rest[end..]);
            self.0 = rest;
            if matches!(name.as_str(), "script" | "style") {
                self.0 = after_closing(rest, &name);
                continue;
            }
            return Some(Tag { name, attributes });
        }
    }
}

fn after_closing<'a>(text: &'a str, name: &str) -> &'a str {
    text.match_indices("</")
        .find(|(at, _)| text.as_bytes().get(at + 2..at + 2 + name.len()).is_some_and(|word| word.eq_ignore_ascii_case(name.as_bytes())))
        .map_or("", |(at, _)| &text[at + 2..])
}

/// Reads up to the end of the tag, and returns what comes after it.
fn read_attributes(mut text: &str) -> (Vec<(String, String)>, &str) {
    let mut attributes = Vec::new();
    loop {
        text = text.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if text.is_empty() {
            return (attributes, text);
        }
        if let Some(rest) = text.strip_prefix('>') {
            return (attributes, rest);
        }
        let end = text.char_indices().skip(1).find(|(_, c)| c.is_whitespace() || matches!(c, '=' | '>' | '/')).map_or(text.len(), |(at, _)| at);
        let name = text[..end].to_ascii_lowercase();
        text = text[end..].trim_start();
        let Some(value) = text.strip_prefix('=').map(str::trim_start) else {
            attributes.push((name, String::new()));
            continue;
        };
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
        let (value, rest) = match quote {
            Some(quote) => value[1..].split_once(quote).unwrap_or((&value[1..], "")),
            None => value.split_at(value.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(value.len())),
        };
        attributes.push((name, decode(value)));
        text = rest;
    }
}

/// Puts the characters back that HTML writes as `&amp;` and the like.
fn decode(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        result.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.char_indices().take(10).find(|(_, c)| *c == ';').map(|(at, _)| at);
        let character = end.and_then(|end| match &rest[1..end] {
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "nbsp" => Some(' '),
            code => {
                let code = code.strip_prefix('#')?;
                let number = match code.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => code.parse().ok()?,
                };
                char::from_u32(number)
            }
        });
        match (character, end) {
            (Some(character), Some(end)) => {
                result.push(character);
                rest = &rest[end + 1..];
            }
            _ => {
                result.push('&');
                rest = &rest[1..];
            }
        }
    }
    result + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download_engine::Login;
    use std::io::{BufRead, BufReader, Write};
    use std::sync::{Arc, Mutex};

    fn links(html: &str) -> Vec<(String, bool)> {
        let address = Url::parse("https://situs.test/a/b.html").unwrap();
        read_links(html, &address).into_iter().map(|(url, leads_on)| (url.to_string(), leads_on)).collect()
    }

    #[test]
    fn links_are_found_as_a_browser_finds_them() {
        let html = r##"<!-- <a href=/komentar.zip> --><script>"<a href='/skrip.zip'>"</SCRIPT>
            <A class=x HREF = "c.zip?a=1&amp;b=2#bagian">C</a> <a href='/d e.pdf'>D</a><a href=f.html>F<a href="mailto:a@b.id"><a href="#x">
            <img src="kecil.jpg" srcset="kecil.jpg 1x, https://cdn.test/besar.jpg 3x, sedang.jpg 2x" alt="a > b">
            <video poster=p.jpg><source src="v&#46;mp4"/></video><a disabled href="/z.zip">"##;
        let expected = [
            ("https://situs.test/a/c.zip?a=1&b=2", true),
            ("https://situs.test/d%20e.pdf", true),
            ("https://situs.test/a/f.html", true),
            ("https://situs.test/a/kecil.jpg", false),
            ("https://cdn.test/besar.jpg", false),
            ("https://situs.test/a/p.jpg", false),
            ("https://situs.test/a/v.mp4", false),
            ("https://situs.test/z.zip", true),
        ];
        assert_eq!(links(html), expected.map(|(url, leads_on)| (url.to_string(), leads_on)));
        assert_eq!(links("<base href='https://lain.test/x/'><a href=y>").len(), 1);
        assert_eq!(links("<base href='https://lain.test/x/'><a href=y>")[0].0, "https://lain.test/x/y");
        // Broken pages end somewhere, but do no harm.
        for broken in ["<", "<a", "<a href", "<a href=", "<a href='x", "<!--", "<script>é", "&", "<é>", "<a href=\"&#xZZ;é&\">"] {
            links(broken);
        }
    }

    #[test]
    fn the_person_chooses_kinds_or_extensions() {
        let wanted = Wanted::read("Videos, .PDF;*.r01");
        assert!(["a.mp4", "b.pdf", "c.R01"].iter().all(|name| wanted.has(name)));
        assert!(["a.zip", "b", "c.html"].iter().all(|name| !wanted.has(name)));
        let all = Wanted::read(" ");
        assert!(all.has("a.zip") && all.has("a.jpg") && !all.has("a.html") && !all.has("a"));
    }

    #[test]
    fn some_links_are_better_left_alone() {
        let page = |address: &str| {
            let url = Url::parse(address).unwrap();
            may_be_page(&url, &rules::name_from_url(address))
        };
        assert!(page("https://a.test/artikel") && page("https://a.test/v1.2") && page("https://a.test/a.php?id=1"));
        assert!(!page("https://a.test/logout") && !page("https://a.test/a.php?act=delete&id=1") && !page("https://a.test/a.css"));
        let same = |one: &str, other: &str| is_same_site(&Url::parse(one).unwrap(), &Url::parse(other).unwrap());
        assert!(same("http://a.test/", "https://www.a.test/x") && !same("https://a.test", "https://b.a.test") && !same("http://a.test:81", "http://a.test"));
    }

    /// Serves a few pages, and notes who asked for what.
    fn website() -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let notes = Arc::clone(&asked);
        std::thread::spawn(move || {
            for mut socket in listener.incoming().flatten() {
                let mut request = String::new();
                let mut input = BufReader::new(socket.try_clone().unwrap());
                while !request.ends_with("\r\n\r\n") && input.read_line(&mut request).is_ok_and(|count| count > 0) {}
                let path = request.split(' ').nth(1).unwrap_or_default().to_string();
                let cookie = if request.to_lowercase().contains("cookie: sesi=1") { "" } else { " tanpa login" };
                notes.lock().unwrap().push(format!("{path}{cookie}"));
                let html = "Content-Type: text/html\r\n";
                let (status, head, body) = match path.as_str() {
                    "/" => ("302 Found", "Location: /mulai\r\n", ""),
                    "/mulai" => ("200 OK", html, "<a href=/satu.zip><a href=/dalam/><a href=/logout><a href=http://lain.test/dua.zip><a href=http://lain.test/halaman>"),
                    "/dalam/" => ("200 OK", html, "<a href=../satu.zip><a href=tiga.zip><a href=/ambil?id=4><a href=/rusak><a href=lebih/dalam>"),
                    "/ambil?id=4" => ("200 OK", "Content-Disposition: attachment; filename=empat.zip\r\n", "isi"),
                    "/dalam/lebih/dalam" => ("200 OK", html, "<a href=lima.zip>"),
                    _ => ("500 Rusak", "", ""),
                };
                let _ = write!(socket, "HTTP/1.1 {status}\r\n{head}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        (base, asked)
    }

    #[test]
    fn a_website_is_read_as_deep_as_the_person_wants() {
        let (base, asked) = website();
        let run = |depth: u8, types: &str| {
            let reader = PageReader::new(Login { cookies: "sesi=1".into(), user_agent: "Uji".into() });
            let mut names = Vec::new();
            let mut pages = 0;
            let order = Order { address: format!(" {base}/#x "), depth, types: types.into() };
            grab(&reader, &order, |step| {
                names.extend(step.links.into_iter().map(|link| link.name));
                pages = step.pages;
                true
            })
            .unwrap();
            (names, pages)
        };
        assert_eq!(run(0, ""), (vec!["satu.zip".to_string(), "dua.zip".to_string()], 1));
        assert_eq!(run(1, ""), (["satu.zip", "dua.zip", "tiga.zip"].map(str::to_string).to_vec(), 2));
        assert_eq!(run(2, "archive"), (["satu.zip", "dua.zip", "tiga.zip", "empat.zip", "lima.zip"].map(str::to_string).to_vec(), 5));
        assert!(run(3, "pdf").0.is_empty());
        let asked = asked.lock().unwrap().clone();
        assert!(!asked.iter().any(|path| path.contains("logout") || path.contains("tanpa login")), "{asked:?}");

        let reader = PageReader::new(Login::default());
        let mut steps = 0;
        let order = Order { address: format!("{base}/mulai"), depth: 3, types: String::new() };
        grab(&reader, &order, |_| { steps += 1; false }).unwrap();
        assert_eq!(steps, 1);
        assert!(grab(&reader, &Order { address: format!("{base}/rusak"), ..order.clone() }, |_| true).is_err());
        assert!(grab(&reader, &Order { address: "ftp://a.test".into(), ..order }, |_| true).is_err());
    }
}
