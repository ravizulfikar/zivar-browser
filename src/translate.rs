//! Translates pages on this computer with the engine and the models of Firefox, see
//! `src/translate`. The models come from Mozilla once the person agrees. After that nothing
//! goes over the internet: the page gives its texts to Zivar's window, and a worker there
//! translates them.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{lang, storage, update};

const PAGE_JS: &str = include_str!("ui/translate.js");
/// Tells the language of each page that opens.
pub const DETECT_JS: &str = include_str!("ui/detect.js");
const WORKER_JS: &str = include_str!("ui/translator.js");
const ENGINE_JS: &str = include_str!("translate/bergamot-translator.js");
const ENGINE: &[u8] = include_bytes!("translate/bergamot-translator.wasm.gz");

/// The scheme under which Zivar's window reads the engine and the models. Tabs do not have it.
pub const SCHEME: &str = "zivar-translate";

const LIST: &str = "https://firefox.settings.services.mozilla.com/v1/buckets/main/collections/translations-models-v2/records";
const FILES: &str = "https://firefox-settings-attachments.cdn.mozilla.net/";
/// Larger than any model, so that a wrong answer cannot fill the disk.
const LARGEST: u64 = 200 * 1024 * 1024;
const KINDS: [&str; 5] = ["model", "lex", "vocab", "srcvocab", "trgvocab"];

/// The bytes to download for each language, from it to English and from English to it.
static LANGUAGES: LazyLock<BTreeMap<String, [u64; 2]>> =
    LazyLock::new(|| serde_json::from_str(include_str!("translate/languages.json")).expect("languages.json"));

/// Only one thread at a time changes the models.
static CHANGING: Mutex<()> = Mutex::new(());

/// The sizes as JSON, for the window.
pub fn languages() -> &'static str {
    include_str!("translate/languages.json")
}

/// One direction, always from or to English. Any other pair goes through English.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Direction {
    from: String,
    to: String,
}

impl Direction {
    fn folder(&self) -> String {
        format!("{}-{}", self.from, self.to)
    }

    fn size(&self) -> Option<u64> {
        let (code, at) = if self.to == "en" { (&self.from, 0) } else { (&self.to, 1) };
        LANGUAGES.get(code).map(|sizes| sizes[at]).filter(|size| *size > 0)
    }
}

/// `None` when Mozilla has no models for this. Only names from the list become folders.
fn directions(from: &str, to: &str) -> Option<Vec<Direction>> {
    let way = |from: &str, to: &str| {
        let way = Direction { from: from.to_string(), to: to.to_string() };
        way.size().is_some().then_some(way)
    };
    match (from, to) {
        _ if from == to => None,
        ("en", _) | (_, "en") => Some(vec![way(from, to)?]),
        _ => Some(vec![way(from, "en")?, way("en", to)?]),
    }
}

/// What the worker needs to know about the files of one direction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    from: String,
    to: String,
    /// Of the model file. Its end tells how precise the numbers in it are.
    name: String,
    kinds: Vec<String>,
}

pub fn dir() -> PathBuf {
    storage::app_data_dir().join("translation")
}

fn model_in(dir: &Path, way: &Direction) -> Option<Model> {
    let dir = dir.join(way.folder());
    let model: Model = serde_json::from_slice(&fs::read(dir.join("model.json")).ok()?).ok()?;
    model.kinds.iter().all(|kind| KINDS.contains(&kind.as_str()) && dir.join(kind).is_file()).then_some(model)
}

pub enum Way {
    Ready(Vec<Model>),
    /// How many bytes to download first.
    Missing(u64),
    Unknown,
}

pub fn way(from: &str, to: &str) -> Way {
    let Some(ways) = directions(from, to) else { return Way::Unknown };
    let dir = dir();
    let found: Vec<_> = ways.iter().map(|way| (way, model_in(&dir, way))).collect();
    let missing: u64 = found.iter().filter(|(_, model)| model.is_none()).filter_map(|(way, _)| way.size()).sum();
    if missing > 0 { Way::Missing(missing) } else { Way::Ready(found.into_iter().filter_map(|(_, model)| model).collect()) }
}

/// A file in Mozilla's list.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    name: String,
    version: String,
    file_type: String,
    source_language: String,
    target_language: String,
    decompressed_hash: String,
    #[serde(default, rename = "filter_expression")]
    filter: String,
    attachment: Attachment,
}

#[derive(Debug, Clone, Deserialize)]
struct Attachment {
    hash: String,
    size: u64,
    location: String,
}

#[derive(Deserialize)]
struct List {
    data: Vec<Record>,
}

/// The newest files for one direction that are for computers and no trial versions.
fn pick(list: &[Record], way: &Direction) -> Option<Vec<Record>> {
    let number = |version: &str| -> Option<(u32, u32)> {
        let (major, minor) = version.split_once('.')?;
        Some((major.parse().ok()?, minor.parse().ok()?))
    };
    let fits = |record: &&Record| {
        record.source_language == way.from
            && record.target_language == way.to
            && KINDS.contains(&record.file_type.as_str())
            // The engine here reads version 3 and no later one.
            && number(&record.version).is_some_and(|(major, _)| major == 3)
            && ["", "env.appinfo.OS != 'Android'"].contains(&record.filter.as_str())
            && record.attachment.size <= LARGEST
    };
    let newest = list.iter().filter(fits).filter_map(|record| number(&record.version)).max()?;
    let files: Vec<_> = list.iter().filter(fits).filter(|record| number(&record.version) == Some(newest)).cloned().collect();
    let has = |kind: &str| files.iter().filter(|file| file.file_type == kind).count() == 1;
    (has("model") && (has("vocab") || has("srcvocab") && has("trgvocab"))).then_some(files)
}

fn cannot_save(error: std::io::Error) -> String {
    format!("Could not save the language on this computer. ({error})")
}

fn damaged() -> String {
    "The language did not arrive complete. Try again.".to_string()
}

/// Gets the models that are missing. `progress` hears a percentage.
pub fn install(from: &str, to: &str, progress: &dyn Fn(u32)) -> Result<(), String> {
    let _changing = CHANGING.lock();
    let ways = directions(from, to).ok_or("Zivar cannot translate between these languages")?;
    let dir = dir();
    let missing: Vec<_> = ways.into_iter().filter(|way| model_in(&dir, way).is_none()).collect();
    if missing.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(&dir).map_err(cannot_save)?;
    let agent = update::http_agent();
    let answer = agent.get(LIST).call().map_err(explain)?;
    let list: List = serde_json::from_reader(answer.into_body().into_reader().take(20 * 1024 * 1024))
        .map_err(|_| "Mozilla sent an answer that Zivar does not understand. Try again later.".to_string())?;
    let mut files = Vec::new();
    for way in &missing {
        let picked = pick(&list.data, way).ok_or("Mozilla does not offer this language at the moment. Try again later.")?;
        files.push((way, picked));
    }
    let total: u64 = files.iter().flat_map(|(_, files)| files).map(|file| file.attachment.size).sum();
    let mut before = 0;
    for (way, files) in files {
        // Only a complete folder gets its name.
        let draft = dir.join(format!("{}.new", way.folder()));
        let _ = fs::remove_dir_all(&draft);
        fs::create_dir_all(&draft).map_err(cannot_save)?;
        let saved = files.iter().try_for_each(|file| {
            get(&agent, file, &draft, &|received| progress(((before + received) * 100 / total.max(1)).min(99) as u32))?;
            before += file.attachment.size;
            Ok(())
        });
        let done = saved.and_then(|()| finish(&dir, way, &draft, &files));
        if let Err(message) = done {
            let _ = fs::remove_dir_all(&draft);
            return Err(message);
        }
    }
    Ok(())
}

fn explain(error: ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(code) => format!("Mozilla could not answer (error {code}). Try again later."),
        error => format!("The download stopped. Check your internet connection and try again. ({error})"),
    }
}

fn finish(dir: &Path, way: &Direction, draft: &Path, files: &[Record]) -> Result<(), String> {
    let name = files.iter().find(|file| file.file_type == "model").map(|file| file.name.clone()).unwrap_or_default();
    let kinds = files.iter().map(|file| file.file_type.clone()).collect();
    let model = Model { from: way.from.clone(), to: way.to.clone(), name, kinds };
    fs::write(draft.join("model.json"), serde_json::to_vec(&model).unwrap_or_default()).map_err(cannot_save)?;
    let folder = dir.join(way.folder());
    let _ = fs::remove_dir_all(&folder);
    fs::rename(draft, folder).map_err(cannot_save)
}

fn is_hash(bytes: &[u8], expected: &str) -> bool {
    let actual: String = Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    actual.eq_ignore_ascii_case(expected)
}

/// Downloads and unpacks one file into the folder.
fn get(agent: &ureq::Agent, file: &Record, folder: &Path, progress: &dyn Fn(u64)) -> Result<(), String> {
    // The list only names a place on Mozilla's server for files.
    let location = file.attachment.location.trim_start_matches('/');
    let answer = agent.get(format!("{FILES}{location}")).call().map_err(explain)?;
    let mut body = answer.into_body().into_reader().take(file.attachment.size + 1);
    let mut packed = Vec::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let count = body.read(&mut buffer).map_err(|error| {
            format!("The download stopped. Check your internet connection and try again. ({error})")
        })?;
        if count == 0 {
            break;
        }
        packed.extend_from_slice(&buffer[..count]);
        progress((packed.len() as u64).min(file.attachment.size));
    }
    if !is_hash(&packed, &file.attachment.hash) {
        return Err(damaged());
    }
    let bytes = unpack(&packed).ok_or_else(damaged)?;
    if !is_hash(&bytes, &file.decompressed_hash) {
        return Err(damaged());
    }
    fs::write(folder.join(&file.file_type), bytes).map_err(cannot_save)
}

fn unpack(packed: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    ruzstd::decoding::StreamingDecoder::new(packed).ok()?.take(LARGEST).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// A downloaded direction, for the settings.
#[derive(Debug, PartialEq, Serialize)]
pub struct Downloaded {
    pub from: String,
    pub to: String,
    pub bytes: u64,
}

pub fn list() -> Vec<Downloaded> {
    list_in(&dir())
}

fn list_in(dir: &Path) -> Vec<Downloaded> {
    let ways = LANGUAGES.keys().flat_map(|code| {
        [(code.as_str(), "en"), ("en", code.as_str())].map(|(from, to)| Direction { from: from.into(), to: to.into() })
    });
    ways.filter(|way| model_in(dir, way).is_some())
        .map(|way| {
            let files = fs::read_dir(dir.join(way.folder())).into_iter().flatten().flatten();
            let bytes = files.filter_map(|file| file.metadata().ok()).map(|data| data.len()).sum();
            Downloaded { from: way.from, to: way.to, bytes }
        })
        .collect()
}

/// Takes all languages off this computer. Zivar asks again before it downloads one.
pub fn remove() -> Result<(), String> {
    let _changing = CHANGING.lock();
    match fs::remove_dir_all(dir()) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(format!("Could not remove the languages. ({error})")),
        _ => Ok(()),
    }
}

/// A part of the engine or a model, for the worker.
pub fn serve(path: &str) -> Option<(&'static str, Vec<u8>)> {
    serve_from(&dir(), path)
}

fn serve_from(dir: &Path, path: &str) -> Option<(&'static str, Vec<u8>)> {
    match path.trim_start_matches('/') {
        "worker.js" => Some(("text/javascript", format!("{ENGINE_JS}\n{WORKER_JS}").into_bytes())),
        "engine.wasm" => {
            let mut bytes = Vec::new();
            flate2::read::GzDecoder::new(ENGINE).read_to_end(&mut bytes).ok()?;
            Some(("application/wasm", bytes))
        }
        path => {
            let (folder, kind) = path.split_once('/')?;
            let (from, to) = folder.rsplit_once("-en").filter(|(_, rest)| rest.is_empty()).map(|(from, _)| (from, "en"))
                .or_else(|| folder.strip_prefix("en-").map(|to| ("en", to)))?;
            let way = directions(from, to)?.pop()?;
            let kind = KINDS.iter().find(|known| **known == kind)?;
            Some(("application/octet-stream", fs::read(dir.join(way.folder()).join(kind)).ok()?))
        }
    }
}

/// The language that the person most likely wants to read.
pub fn usual_target() -> &'static str {
    if lang::is_indonesian() { "id" } else { "en" }
}

/// What a tab shows instead of the original. It goes on when the tab opens another page in the
/// same language.
#[derive(Debug, Clone)]
pub struct Translation {
    pub from: String,
    pub to: String,
    pub models: Vec<Model>,
    /// Of the page that is translated now. `None` while the tab loads.
    pub token: Option<u32>,
}

/// Puts the translation into a page. The token keeps answers for an earlier page out of it.
pub fn page_script(token: u32, to: &str) -> String {
    let options = serde_json::json!({ "token": token, "to": to });
    PAGE_JS.replacen("OPTIONS", &options.to_string(), 1)
}

pub const STOP_JS: &str = "window.__zvTranslate?.stop()";

/// Hands the page its translated lines.
pub fn answer_script(token: u32, batch: u32, lines: &[String]) -> String {
    let lines = serde_json::to_string(lines).unwrap_or_default();
    format!("window.__zvTranslate?.token === {token} && window.__zvTranslate.done({batch}, {lines})")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(from: &str, to: &str, kind: &str, version: &str, filter: &str) -> Record {
        Record {
            name: format!("{kind}.{from}{to}.{version}"),
            version: version.into(),
            file_type: kind.into(),
            source_language: from.into(),
            target_language: to.into(),
            decompressed_hash: String::new(),
            filter: filter.into(),
            attachment: Attachment { hash: String::new(), size: 10, location: String::new() },
        }
    }

    #[test]
    fn other_pairs_go_through_english() {
        let folders = |from, to| directions(from, to).map(|ways| ways.iter().map(Direction::folder).collect::<Vec<_>>());
        assert_eq!(folders("en", "id").unwrap(), ["en-id"]);
        assert_eq!(folders("zh-Hans", "id").unwrap(), ["zh-Hans-en", "en-id"]);
        assert_eq!(folders("id", "id"), None);
        assert_eq!(folders("../x", "en"), None);
        assert_eq!(folders("en", "xx"), None);
    }

    #[test]
    fn the_newest_complete_files_for_computers_are_picked() {
        let way = Direction { from: "ja".into(), to: "en".into() };
        let mut list = vec![
            record("ja", "en", "model", "3.0", "env.appinfo.OS != 'Android'"),
            record("ja", "en", "srcvocab", "3.0", ""),
            record("ja", "en", "trgvocab", "3.0", ""),
            record("ja", "en", "model", "3.1", "env.appinfo.OS == 'Android'"),
            record("ja", "en", "model", "3.2a1", ""),
            record("ja", "en", "model", "4.0", ""),
            record("ko", "en", "model", "3.5", ""),
        ];
        let names = |list: &[Record]| pick(list, &way).map(|files| files.into_iter().map(|file| file.name).collect::<Vec<_>>());
        assert_eq!(names(&list).unwrap(), ["model.jaen.3.0", "srcvocab.jaen.3.0", "trgvocab.jaen.3.0"]);
        list.remove(2);
        assert_eq!(names(&list), None);
    }

    #[test]
    fn the_worker_gets_the_engine_and_nothing_else_from_the_disk() {
        let dir = std::env::temp_dir().join(format!("zivar-translate-{}", std::process::id()));
        fs::create_dir_all(dir.join("zh-Hans-en")).unwrap();
        fs::write(dir.join("zh-Hans-en").join("model"), "m").unwrap();
        fs::write(dir.join("secret"), "s").unwrap();
        assert_eq!(serve_from(&dir, "/zh-Hans-en/model").unwrap().1, b"m");
        for path in ["/secret", "/zh-Hans-en/../secret", "/../secret", "/zh-Hans-en/model.json", "/en-/model", ""] {
            assert!(serve_from(&dir, path).is_none(), "{path}");
        }
        fs::remove_dir_all(&dir).unwrap();
        let engine = serve_from(&dir, "/engine.wasm").unwrap().1;
        assert!(is_hash(&engine, "f38ef807636a7c994afedaab7ff8ffe0d590d21897f05139f747b80fd7bbe926"));
        assert!(String::from_utf8(serve_from(&dir, "/worker.js").unwrap().1).unwrap().contains("function loadBergamot"));
    }

    #[test]
    fn models_are_unpacked_and_damaged_ones_refused() {
        // "Zivar " 500 times.
        let packed = [40, 181, 47, 253, 96, 184, 10, 109, 0, 0, 48, 90, 105, 118, 97, 114, 32, 1, 0, 175, 139, 95, 138];
        assert_eq!(unpack(&packed).unwrap(), "Zivar ".repeat(500).as_bytes());
        assert_eq!(unpack(&packed[..14]), None);
        assert_eq!(unpack(b"<html>"), None);
    }

    #[test]
    fn a_direction_counts_once_all_of_its_files_are_there() {
        let dir = std::env::temp_dir().join(format!("zivar-translate-list-{}", std::process::id()));
        let way = Direction { from: "en".into(), to: "id".into() };
        let draft = dir.join("en-id.new");
        fs::create_dir_all(&draft).unwrap();
        fs::write(draft.join("model"), "12345").unwrap();
        finish(&dir, &way, &draft, &[record("en", "id", "model", "3.0", ""), record("en", "id", "vocab", "3.0", "")]).unwrap();
        assert!(model_in(&dir, &way).is_none() && list_in(&dir).is_empty());
        fs::write(dir.join("en-id").join("vocab"), "1").unwrap();
        assert_eq!(model_in(&dir, &way).unwrap().name, "model.enid.3.0");
        assert_eq!((list_in(&dir)[0].from.as_str(), list_in(&dir).len()), ("en", 1));
        fs::remove_dir_all(&dir).unwrap();
    }
}
