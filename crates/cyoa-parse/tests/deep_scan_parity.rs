#![allow(clippy::expect_used, clippy::unwrap_used)]
//! Parity with `fixtures/export_deep_scan.py` (live Python output).
use cyoa_parse::deep_scan::deep_scan_project_assets;
use serde_json::{Value, json};

/// Inputs Python rejects (`json.loads` fails) but Rust's JSON5 fallback accepts.
/// Documented "better" difference in FEATURE_PARITY.md.
const JSON5_IMPROVED: &[&str] = &[r#"{"image": "a.png",}"#];

#[test]
fn deep_scan_matches_python() {
    let cases: Value =
        serde_json::from_str(include_str!("../../../fixtures/deep_scan/cases.json")).unwrap();
    let mut fails = Vec::new();
    for c in cases.as_array().unwrap() {
        let src = c["json"].as_str().unwrap();
        let r = deep_scan_project_assets(src);
        let got = json!({"images": r.images, "audio": r.audio, "youtube": r.youtube});
        let want = json!({"images": c["images"], "audio": c["audio"], "youtube": c["youtube"]});
        if JSON5_IMPROVED.contains(&src) {
            assert!(want["images"].as_array().unwrap().is_empty());
            assert_eq!(got["images"].as_array().unwrap().len(), 1, "{src}");
            continue;
        }
        // Intentional fixes of Python bugs (pass 7): a direct audio URL is not
        // also an image, and `.MP3` playlist entries are audio.
        let want = if src.contains("\"useAudioURL\"") || src.contains("song.flac") {
            let audio: Vec<Value> = want["audio"].as_array().unwrap().clone();
            let images: Vec<Value> = want["images"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|v| !audio.contains(v))
                .cloned()
                .collect();
            json!({"images": images, "audio": audio, "youtube": want["youtube"]})
        } else if src.contains("music/a.MP3") {
            let mut audio: Vec<Value> = want["audio"].as_array().unwrap().clone();
            audio.push(json!("music/a.MP3"));
            audio.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
            json!({"images": want["images"], "audio": audio, "youtube": want["youtube"]})
        } else {
            want
        };
        // Intentional fix (CHANGELOG v1.1.9): document links (.html, .pdf)
        // are no longer fetched as images.
        let mut want = want;
        if src.contains("https://cdn.x/page.html") {
            want["images"] = Value::Array(
                want["images"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|v| !v.as_str().unwrap_or("").ends_with(".html"))
                    .cloned()
                    .collect(),
            );
        }
        if got != want {
            fails.push(format!("{src}\n  got  {got}\n  want {want}"));
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn collect_project_assets_matches_python() {
    let cases: Value =
        serde_json::from_str(include_str!("../../../fixtures/deep_scan/collect.json")).unwrap();
    let mut fails = Vec::new();
    for c in cases.as_array().unwrap() {
        let src = c["input"].as_str().unwrap();
        let r = cyoa_parse::deep_scan::collect_project_assets(src);
        let got = json!({"images": r.images, "audio": r.audio, "youtube": r.youtube, "aliases": r.image_field_aliases});
        let want = json!({"images": c["images"], "audio": c["audio"], "youtube": c["youtube"], "aliases": c["aliases"]});
        if got != want {
            fails.push(format!("{src}\n  got  {got}\n  want {want}"));
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
