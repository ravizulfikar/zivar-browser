//! The languages of Zivar's own texts: English and Indonesian.
//!
//! Every text stands in the code in English. In the scripts it is inside `tr("…")`, and values
//! come after it for `{0}`, `{1}` and so on. `ui/id.json` has the Indonesian for each of them, so
//! a text without one stays English. `page` and `script` put the texts into a page before it
//! loads, so nothing has to be looked up while it runs. `say` is for what Rust says.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(serde::Deserialize)]
struct Dictionary {
    /// What the pages, scripts and menus show.
    texts: HashMap<String, String>,
    /// What Rust says about something that happened.
    messages: HashMap<String, String>,
}

static DICTIONARY: LazyLock<Dictionary> =
    LazyLock::new(|| serde_json::from_str(include_str!("ui/id.json")).expect("ui/id.json"));
/// The messages with values in them, starting with the one that says the most itself.
static PATTERNS: LazyLock<Vec<(Vec<&str>, &str)>> = LazyLock::new(|| {
    let mut patterns: Vec<_> = DICTIONARY
        .messages
        .iter()
        .filter(|(text, _)| text.contains("{0}"))
        .map(|(text, translated)| (parts(text), translated.as_str()))
        .collect();
    patterns.sort_by_key(|(parts, translated)| (std::cmp::Reverse(parts.iter().map(|part| part.len()).sum::<usize>()), *translated));
    patterns
});
static IS_INDONESIAN: AtomicBool = AtomicBool::new(false);

/// Takes the choice in the settings: "en", "id", or "system" for the language of the computer.
pub fn choose(choice: &str) {
    let is_indonesian = match choice {
        "id" => true,
        "en" => false,
        _ => system_is_indonesian(),
    };
    IS_INDONESIAN.store(is_indonesian, Ordering::Relaxed);
}

pub fn is_indonesian() -> bool {
    IS_INDONESIAN.load(Ordering::Relaxed)
}

#[cfg(target_os = "windows")]
fn system_is_indonesian() -> bool {
    const LANG_INDONESIAN: u16 = 0x21;
    let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    id & 0x3ff == LANG_INDONESIAN
}

#[cfg(target_os = "macos")]
fn system_is_indonesian() -> bool {
    let answer = std::process::Command::new("defaults").args(["read", "-g", "AppleLanguages"]).output();
    let list = answer.map(|answer| String::from_utf8_lossy(&answer.stdout).into_owned()).unwrap_or_default();
    // A list with one language on each line, the first one in use.
    list.lines().nth(1).is_some_and(|line| line.trim().trim_matches('"').starts_with("id"))
}

#[cfg(target_os = "linux")]
fn system_is_indonesian() -> bool {
    let set = ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()));
    set.is_some_and(|value| value.starts_with("id"))
}

/// The pieces of a text between its values. A text always has its values in order.
fn parts(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(&format!("{{{}}}", parts.len())) {
        parts.push(&rest[..at]);
        rest = &rest[at + 3..];
    }
    parts.push(rest);
    parts
}

/// The values in a message that was made from these parts.
fn values<'a>(message: &'a str, parts: &[&str]) -> Option<Vec<&'a str>> {
    let (first, others) = parts.split_first()?;
    let (last, middle) = others.split_last()?;
    let mut rest = message.strip_prefix(first)?.strip_suffix(last)?;
    let mut values = Vec::new();
    for part in middle {
        let at = rest.find(part)?;
        values.push(&rest[..at]);
        rest = &rest[at + part.len()..];
    }
    values.push(rest);
    values.iter().all(|value| !value.is_empty()).then_some(values)
}

fn translate(message: &str) -> Option<String> {
    let dictionary = &*DICTIONARY;
    if let Some(text) = dictionary.messages.get(message).or_else(|| dictionary.texts.get(message)) {
        return Some(text.clone());
    }
    PATTERNS.iter().find_map(|(parts, translated)| {
        let mut text = translated.to_string();
        // A value can be a message as well, such as the reason why something failed.
        let values: Vec<String> = values(message, parts)?.into_iter().map(|value| translate(value).unwrap_or_else(|| value.to_string())).collect();
        for (at, value) in values.iter().enumerate().rev() {
            text = text.replacen(&format!("{{{at}}}"), value, 1);
        }
        Some(text)
    })
}

/// A message in the language of the person.
pub fn say(message: &str) -> String {
    is_indonesian().then(|| translate(message)).flatten().unwrap_or_else(|| message.to_string())
}

/// Puts the texts of a script into the language of the person. `tr` stays only around those that
/// take values.
pub fn script(code: &str) -> String {
    const CALL: &str = "tr(\"";
    let mut out = String::with_capacity(code.len());
    let mut rest = code;
    while let Some(at) = rest.find(CALL) {
        let start = at + CALL.len() - 1;
        let is_call = !rest[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || "_$.\"'-".contains(c));
        let end = is_call.then(|| string_end(&rest[start..])).flatten().map(|end| start + end);
        let Some((end, text)) = end.and_then(|end| Some((end, serde_json::from_str::<String>(&rest[start..end]).ok()?))) else {
            out.push_str(&rest[..start]);
            rest = &rest[start..];
            continue;
        };
        out.push_str(&rest[..at]);
        let shown = if is_indonesian() { DICTIONARY.texts.get(&text) } else { None };
        let shown = shown.map_or_else(|| rest[start..end].to_string(), |text| serde_json::json!(text).to_string());
        if let Some(after) = rest[end..].strip_prefix(')') {
            out.push_str(&shown);
            rest = after;
        } else {
            out.push_str("tr(");
            out.push_str(&shown);
            rest = &rest[end..];
        }
    }
    out.push_str(rest);
    out
}

/// Where a string in double quotes ends, with its quotes.
fn string_end(code: &str) -> Option<usize> {
    let mut escaped = false;
    for (at, c) in code.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return Some(at + 1),
            _ => {}
        }
    }
    None
}

/// Puts a whole page into the language of the person, with its scripts.
pub fn page(html: &str) -> String {
    const SHOWN: [&str; 3] = ["title", "aria-label", "placeholder"];
    let shown = |text: &str| -> Option<String> {
        let words = text.trim();
        let translated = DICTIONARY.texts.get(words).filter(|_| is_indonesian() && !words.is_empty())?;
        Some(text.replacen(words, translated, 1))
    };
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        let text = &rest[..open];
        out.push_str(shown(text).as_deref().unwrap_or(text));
        rest = &rest[open..];
        let end = if rest.starts_with("<!--") { rest.find("-->").map(|at| at + 3) } else { rest.find('>').map(|at| at + 1) };
        let Some(end) = end else { break };
        let mut tag = rest[..end].to_string();
        rest = &rest[end..];
        for name in SHOWN {
            let start = format!(" {name}=\"");
            let Some(at) = tag.find(&start).map(|at| at + start.len()) else { continue };
            let Some(length) = tag[at..].find('"') else { continue };
            if let Some(text) = shown(&tag[at..at + length]) {
                tag.replace_range(at..at + length, &text.replace('"', "&quot;"));
            }
        }
        if tag.starts_with("<html") && is_indonesian() {
            tag = tag.replacen("lang=\"en\"", "lang=\"id\"", 1);
        }
        out.push_str(&tag);
        for (name, is_script) in [("script", true), ("style", false)] {
            if tag.starts_with(&format!("<{name}")) {
                let end = rest.find(&format!("</{name}>")).unwrap_or(rest.len());
                out.push_str(&if is_script { script(&rest[..end]) } else { rest[..end].to_string() });
                rest = &rest[end..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The texts that the toolbar needs to translate what Rust tells it, as JSON.
pub fn messages() -> String {
    if !is_indonesian() {
        return "{}".to_string();
    }
    serde_json::json!(DICTIONARY.messages).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPTS: [(&str, &str); 7] = [
        ("chrome.html", include_str!("ui/chrome.html")),
        ("pages.js", include_str!("ui/pages.js")),
        ("api_core.js", include_str!("ui/api_core.js")),
        ("api_client.js", include_str!("ui/api_client.js")),
        ("translate_card.js", include_str!("ui/translate_card.js")),
        ("error.js", include_str!("ui/error.js")),
        ("video.js", include_str!("ui/video.js")),
    ];

    /// Every text inside `tr` of a script.
    fn texts_in(code: &str) -> Vec<String> {
        code.split("tr(\"").skip(1).filter_map(|rest| {
            let quoted = format!("\"{rest}");
            serde_json::from_str(&quoted[..string_end(&quoted)?]).ok()
        }).collect()
    }

    #[test]
    fn every_text_has_its_indonesian() {
        let main = include_str!("main.rs");
        let missing: Vec<_> = SCRIPTS
            .iter()
            .chain([&("main.rs", main)])
            .flat_map(|(file, code)| texts_in(code).into_iter().map(move |text| (*file, text)))
            .filter(|(_, text)| !DICTIONARY.texts.contains_key(text))
            .collect();
        assert!(missing.is_empty(), "not in ui/id.json: {missing:#?}");
    }

    #[test]
    fn translations_take_the_same_values() {
        let count = |text: &str| (0..9).map(|n| text.matches(&format!("{{{n}}}")).count()).collect::<Vec<_>>();
        for (text, translated) in DICTIONARY.texts.iter().chain(&DICTIONARY.messages) {
            assert_eq!(count(text), count(translated), "{text}");
            assert_eq!(text.starts_with(' '), translated.starts_with(' '), "{text}");
            assert_eq!(text.ends_with(' '), translated.ends_with(' '), "{text}");
        }
    }

    #[test]
    fn messages_with_values_are_found_again() {
        let said = |text: &str| translate(text);
        assert_eq!(said("Wrong master password").as_deref(), Some("Kata sandi utama salah"));
        assert_eq!(said("Downloading berkas.zip").as_deref(), Some("Mengunduh berkas.zip"));
        assert_eq!(said("Downloading 3 files").as_deref(), Some("Mengunduh 3 file"));
        assert_eq!(said("Passwords were not imported: The file is damaged").as_deref(), Some("Kata sandi tidak jadi diimpor: Filenya rusak"));
        assert_eq!(said("The proxy a.id:80 did not connect to b.id (timed out)").as_deref(), Some("Proxy a.id:80 tidak terhubung ke b.id (timed out)"));
        assert_eq!(said("Selamat datang"), None);
    }
}
