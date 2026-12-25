use super::*;

fn info(text: &str) -> Info {
    read_info(text.as_bytes()).unwrap()
}

#[test]
fn addresses_from_a_page_are_checked() {
    let asked = Asked {
        page: "https://situs.test/film".into(),
        src: "blob:https://situs.test/1".into(),
        streams: vec!["file:///etc/passwd".into(), "https://cdn.test/a.m3u8?x=1".into(), "javascript:1".into()],
        ..Asked::default()
    }
    .tidy();
    assert_eq!(asked.src, "");
    assert_eq!(asked.addresses(), ["https://cdn.test/a.m3u8?x=1", "https://situs.test/film"]);

    let playlist = Asked { src: "https://cdn.test/B.M3U8".into(), ..Asked::default() }.tidy();
    assert_eq!((playlist.src.as_str(), playlist.streams.len()), ("", 1));

    let youtube = Asked { page: "https://www.youtube.com/watch?v=1".into(), streams: vec!["https://manifest.test/x.m3u8".into()], ..Asked::default() }.tidy();
    assert_eq!(youtube.addresses(), ["https://www.youtube.com/watch?v=1"]);
    assert!(!is_youtube("https://notyoutube.com/watch?v=1"));
}

#[test]
fn plain_files_get_the_name_of_the_page() {
    let asked = Asked { title: "Rapat: bagian  1/2 ".into(), src: "https://cdn.test/v/123.webm?t=1".into(), ..Asked::default() };
    assert_eq!(asked.file_name("video/webm"), "Rapat_ bagian 1_2.webm");
    let bare = Asked { src: "https://cdn.test/v/klip.php".into(), ..Asked::default() };
    assert_eq!(bare.file_name("video/mp4"), "klip.mp4");
}

#[test]
fn qualities_come_with_their_sizes() {
    let info = info(
        r#"{"title":"T","duration":100,"formats":[
        {"ext":"mhtml","vcodec":"none","acodec":"none","height":90},
        {"ext":"m4a","vcodec":"none","acodec":"mp4a","filesize":1000},
        {"ext":"mp4","vcodec":"avc1.4d","acodec":"none","height":720,"width":1280,"filesize":5000},
        {"ext":"webm","vcodec":"none","acodec":"opus","filesize":1500},
        {"ext":"mp4","vcodec":"avc1.4d","acodec":"none","height":720,"width":1280,"filesize_approx":8000},
        {"ext":"webm","vcodec":"vp9","acodec":"none","height":720,"width":1280,"filesize":9000},
        {"ext":"mp4","vcodec":"av01","acodec":"none","height":480,"width":854,"tbr":8},
        {"ext":"mp4","vcodec":"avc1","acodec":"mp4a","height":360,"width":640,"filesize_approx":3000.5},
        {"ext":"mp4","vcodec":"avc1","acodec":"none","height":1080,"width":1920,"has_drm":true}]}"#,
    );
    let choices = choices(&info).unwrap();
    let list: Vec<_> = choices.iter().map(|choice| (choice.label.as_str(), choice.size, choice.extension())).collect();
    assert_eq!(
        list,
        [("720p", 6000, "mp4"), ("480p", 101_000, "mp4"), ("360p", 3000, "mp4"), ("Sound only, M4A", 1000, "m4a"), ("Sound only, MP3", 0, "mp3")]
    );
    assert!(choices[0].format.starts_with("bv*[height=720][vcodec^=avc]+ba[ext=m4a]/"));
}

#[test]
fn upright_videos_go_by_their_width() {
    let info = info(r#"{"formats":[{"height":1920,"width":1080},{"height":3840,"width":2160}]}"#);
    let labels: Vec<_> = choices(&info).unwrap().into_iter().map(|choice| choice.label).collect();
    assert_eq!(labels, ["4K (2160p)", "1080p", "Sound only, M4A", "Sound only, MP3"]);
}

#[test]
fn videos_that_cannot_be_saved_say_why() {
    let problem = |text: &str| choices(&info(text)).unwrap_err();
    assert!(problem(r#"{"formats":[{"height":720,"has_drm":true}]}"#).contains("DRM"));
    assert!(problem(r#"{"is_live":true,"formats":[{"height":720}]}"#).contains("live"));
    assert!(problem("{}").contains("No video"));
    assert!(read_info(b"null").is_err() && read_info(br#"{"entries":[]}"#).is_err());
    let several = info(r#"{"entries":[null,{"title":"Pertama","formats":[{"height":720}]}]}"#);
    assert_eq!(several.title.as_deref(), Some("Pertama"));
}

#[test]
fn errors_are_put_into_words() {
    let (text, signs_in, _) = explain("ERROR: [youtube] abc: Sign in to confirm your age. Use --cookies");
    assert!(text.contains("sign in") && signs_in);
    assert!(explain("ERROR: [x] 1: This video is DRM protected").0.contains("DRM"));
    assert!(explain("ERROR: Unable to download: <urlopen error timed out>").2);
    assert_eq!(explain("ERROR: [aneh] 12: Sesuatu; please report this issue on").0, "12: Sesuatu");
}

#[test]
fn picture_and_sound_count_together() {
    let mut parts = Parts::default();
    let mut add = |name: &str, received: f64, total: f64| {
        let part = Part { filename: name.into(), downloaded_bytes: Some(received), total_bytes: Some(total), ..Part::default() };
        let progress = parts.add(part, 150);
        (progress.received, progress.total)
    };
    assert_eq!(add("a", 50.0, 100.0), (50, 150));
    assert_eq!(add("a", 100.0, 100.0), (100, 150));
    assert_eq!(add("b", 10.0, 60.0), (110, 160));
}

#[test]
fn values_cannot_leave_their_quotes() {
    assert_eq!(option("--add-headers", "Cookie:a=it's; b=1\n--exec x"), "--add-headers 'Cookie:a=it'\"'\"'s; b=1--exec x'\n");
}
