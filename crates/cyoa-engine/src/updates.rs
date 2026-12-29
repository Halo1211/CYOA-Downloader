//! F-052: app update check and history batch update check (Python
//! `diagnostics/updates.py`). Decision logic is pure and unit-tested; the
//! network wrappers use the policy-checked [`FetchClient`].

use cyoa_net::client::header::{HeaderMap, HeaderName, HeaderValue};
use cyoa_net::client::{FetchClient, FetchOptions};
use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;

/// Python `app_info._GITHUB_RELEASE_API`.
pub const GITHUB_RELEASE_API: &str =
    "https://api.github.com/repos/Halo1211/CYOA-Downloader/releases/latest";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
    pub notes: String,
}

/// Python `_ver`: leading digits of the first three components, padded.
pub fn parse_version(s: &str) -> [u64; 3] {
    let mut out = [0; 3];
    for (slot, part) in out.iter_mut().zip(s.split('.')) {
        let digits: String = part
            .trim()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        *slot = digits.parse().unwrap_or(0);
    }
    out
}

/// Decide from a GitHub `releases/latest` payload (Python
/// `_check_for_app_updates` after the HTTP 200 check).
pub fn release_update(data: &Value, local_version: &str) -> Result<Option<UpdateInfo>, String> {
    let tag = data
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_owned();
    if tag.is_empty() {
        return Err("Update check failed: release tag is missing".into());
    }
    if !tag.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return Err("Update check failed: invalid release version".into());
    }
    if parse_version(&tag) <= parse_version(local_version) {
        return Ok(None);
    }
    let s = |k: &str| data.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
    Ok(Some(UpdateInfo {
        version: tag,
        url: s("html_url"),
        notes: s("body").chars().take(500).collect(),
    }))
}

fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in pairs {
        if let Ok(v) = HeaderValue::from_str(v) {
            h.insert(HeaderName::from_static(k), v);
        }
    }
    h
}

/// Python `_check_for_app_updates`.
pub async fn check_for_app_updates(
    client: &FetchClient,
    cancel: &CancellationToken,
) -> Result<Option<UpdateInfo>, String> {
    let url =
        url::Url::parse(GITHUB_RELEASE_API).map_err(|e| format!("Update check failed: {e}"))?;
    let opts = FetchOptions {
        headers: headers(&[
            ("accept", "application/vnd.github+json"),
            ("user-agent", "CYOA-Downloader"),
        ]),
        return_error_response: true,
        ..FetchOptions::default()
    };
    let resp = client
        .get(&url, &opts, cancel)
        .await
        .map_err(|e| format!("Update check failed: {e}"))?;
    if resp.status.as_u16() != 200 {
        return Err(format!(
            "Update check failed: GitHub returned HTTP {}",
            resp.status.as_u16()
        ));
    }
    let body = FetchClient::bytes(resp, 4 * 1024 * 1024)
        .await
        .map_err(|e| format!("Update check failed: {e}"))?;
    let data: Value =
        serde_json::from_slice(&body).map_err(|e| format!("Update check failed: {e}"))?;
    release_update(&data, cyoa_core::app_version())
}

/// Python `identity_response_total_length`.
pub fn identity_total_length(h: &HeaderMap) -> Option<u64> {
    let get = |k: &str| {
        h.get(k)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    let enc = get("content-encoding").to_lowercase();
    if !enc.is_empty() && enc != "identity" {
        return None;
    }
    let cr = get("content-range");
    let lower = cr.to_lowercase();
    if let Some(rest) = lower.strip_prefix("bytes") {
        let rest = rest.trim_start();
        // `bytes\s+`: at least one whitespace after the unit.
        if rest.len() < lower.len() - 5
            && let Some((range, total)) = rest.split_once('/')
            && let Some(total) = header_number(total)
        {
            let valid = range == "*"
                || range.split_once('-').is_some_and(|(first, last)| {
                    header_number(first)
                        .zip(header_number(last))
                        .is_some_and(|(first, last)| first <= last && last < total)
                });
            return valid.then_some(total);
        }
    }
    // A partial response without a numeric total (`bytes 0-0/*`): its
    // Content-Length is the slice, not the file size.
    if !cr.is_empty() {
        return None;
    }
    header_number(&get("content-length"))
}

fn header_number(value: &str) -> Option<u64> {
    value
        .bytes()
        .all(|c| c.is_ascii_digit())
        .then(|| value.parse().ok())
        .flatten()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryCheck {
    pub url: String,
    pub name: String,
    /// "updated" | "current" | "unreachable" | "error".
    pub status: String,
    pub reason: String,
    pub date: String,
}

fn meta_str(meta: &Map<String, Value>, k: &str) -> String {
    match meta.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(v) => v.to_string(),
    }
}

fn history_name(meta: &Map<String, Value>) -> String {
    let name = meta_str(meta, "filename");
    if name.is_empty() {
        meta_str(meta, "file_name")
    } else {
        name
    }
}

fn history_date(meta: &Map<String, Value>) -> String {
    let date = meta_str(meta, "date");
    if date.is_empty() {
        meta_str(meta, "last_downloaded")
    } else {
        date
    }
}

/// Entries the batch check probes (Python: `meta.get("success")` truthy).
pub fn checkable_entries(history: &Map<String, Value>) -> Vec<(String, Map<String, Value>)> {
    history
        .iter()
        .filter_map(|(url, meta)| match meta {
            Value::Object(m)
                if m.get("success").is_some_and(|s| match s {
                    Value::Bool(b) => *b,
                    Value::Null => false,
                    Value::Number(n) => n.as_f64() != Some(0.0),
                    Value::String(s) => !s.is_empty(),
                    Value::Array(a) => !a.is_empty(),
                    Value::Object(o) => !o.is_empty(),
                }) =>
            {
                Some((url.clone(), m.clone()))
            }
            _ => None,
        })
        .collect()
}

/// Entries whose baseline metadata is not usable (checked before probing).
pub fn precheck(url: &str, meta: &Map<String, Value>) -> Option<HistoryCheck> {
    let state = meta_str(meta, "metadata_state");
    if !["pending", "unavailable", "cancelled", "skipped"].contains(&state.as_str()) {
        return None;
    }
    let reason = if state == "pending" {
        "Baseline metadata is not ready; collection may be pending or interrupted. The download remains successful."
    } else {
        "No saved metadata to compare; the download remains successful."
    };
    Some(HistoryCheck {
        url: url.into(),
        name: history_name(meta),
        status: "error".into(),
        reason: reason.into(),
        date: history_date(meta),
    })
}

/// Compare a probe response with the stored baseline (Python `_check`).
pub fn compare_entry(
    url: &str,
    meta: &Map<String, Value>,
    status: u16,
    h: &HeaderMap,
) -> HistoryCheck {
    let name = history_name(meta);
    let date = history_date(meta);
    if !(200..300).contains(&status) {
        let code = if status == 0 {
            "request failed".to_owned()
        } else {
            status.to_string()
        };
        return HistoryCheck {
            url: url.into(),
            name,
            status: "unreachable".into(),
            reason: format!("HTTP {code}"),
            date,
        };
    }
    let header = |k: &str| {
        h.get(k)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned()
    };
    let old_cl = meta_str(meta, "content_length").trim().parse::<u64>().ok();
    let new_cl = probe_total_length(status, h);
    let mut reasons = Vec::new();
    let (old_etag, new_etag) = (meta_str(meta, "etag"), header("etag"));
    let etag_comparable = !old_etag.is_empty() && !new_etag.is_empty();
    if etag_comparable && old_etag != new_etag {
        reasons.push("ETag".to_owned());
    }
    let (old_lm, new_lm) = (meta_str(meta, "last_modified"), header("last-modified"));
    let date_comparable = !old_lm.is_empty() && !new_lm.is_empty();
    if date_comparable && old_lm != new_lm {
        reasons.push("Last-Modified".to_owned());
    }
    let sizes = old_cl.zip(new_cl);
    if let Some((old, new)) = sizes
        && old != new
    {
        reasons.push(format!("size {old}→{new}"));
    }
    let comparable = etag_comparable || date_comparable || sizes.is_some();
    HistoryCheck {
        url: url.into(),
        name,
        status: if !comparable {
            "error"
        } else if reasons.is_empty() {
            "current"
        } else {
            "updated"
        }
        .into(),
        reason: if comparable {
            reasons.join(", ")
        } else {
            "No matching metadata available to compare.".into()
        },
        date,
    }
}

fn probe_total_length(status: u16, headers: &HeaderMap) -> Option<u64> {
    if matches!(status, 204 | 205) {
        return None;
    }
    if status == 206 {
        let range = headers.get("content-range")?.to_str().ok()?;
        if !range
            .split_whitespace()
            .nth(1)
            .is_some_and(|part| !part.starts_with('*'))
        {
            return None;
        }
    }
    identity_total_length(headers)
}

async fn probe_response(
    client: &FetchClient,
    url: &url::Url,
    cancel: &CancellationToken,
) -> Result<cyoa_net::client::FetchResponse, cyoa_net::client::FetchError> {
    let opts = FetchOptions {
        headers: headers(&[
            ("user-agent", "Mozilla/5.0"),
            ("range", "bytes=0-0"),
            ("accept-encoding", "identity"),
        ]),
        priority: 20,
        return_error_response: true,
        domain: None,
        follow_redirects: true,
    };
    client.get(url, &opts, cancel).await
}

pub(crate) async fn probe_history_baseline(
    client: &FetchClient,
    url: &url::Url,
    cancel: &CancellationToken,
) -> cyoa_storage::history::HistoryProbe {
    use cyoa_storage::history::{HistoryMetadata, HistoryProbe};
    let response = tokio::select! {
        biased;
        () = cancel.cancelled() => return HistoryProbe::Cancelled,
        result = tokio::time::timeout(std::time::Duration::from_secs(4), probe_response(client, url, cancel)) => result,
    };
    if cancel.is_cancelled() {
        return HistoryProbe::Cancelled;
    }
    let Ok(Ok(response)) = response else {
        return HistoryProbe::Unavailable;
    };
    if !response.status.is_success() {
        return HistoryProbe::Unavailable;
    }
    let header = |key| {
        response
            .headers
            .get(key)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("")
            .to_owned()
    };
    HistoryProbe::Response(HistoryMetadata {
        etag: header("etag"),
        last_modified: header("last-modified"),
        content_length: probe_total_length(response.status.as_u16(), &response.headers),
    })
}

/// Python `_batch_check_updates`: bounded concurrent probes (1..=32 workers).
pub async fn batch_check_updates(
    client: &FetchClient,
    history: &Map<String, Value>,
    max_workers: usize,
    cancel: &CancellationToken,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<Vec<HistoryCheck>, crate::run::RunError> {
    if cancel.is_cancelled() {
        return Err(crate::run::RunError::Cancelled);
    }
    let mut entries = checkable_entries(history).into_iter();
    let total = entries.len();
    let mut set = tokio::task::JoinSet::new();
    let spawn_probe = |set: &mut tokio::task::JoinSet<_>,
                       (url, meta): (String, Map<String, Value>)| {
        let (client, cancel) = (client.clone(), cancel.clone());
        set.spawn(async move { probe_entry(&client, &url, &meta, &cancel).await });
    };
    for entry in entries.by_ref().take(max_workers.clamp(1, 32)) {
        spawn_probe(&mut set, entry);
    }
    let mut out = Vec::new();
    loop {
        let next = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(crate::run::RunError::Cancelled),
            next = set.join_next() => next,
        };
        let Some(joined) = next else { break };
        let result = joined.map_err(|error| {
            crate::run::RunError::Website(format!("Update check worker failed: {error}"))
        })?;
        out.push(result);
        progress(out.len(), total);
        if cancel.is_cancelled() {
            return Err(crate::run::RunError::Cancelled);
        }
        if let Some(entry) = entries.next() {
            spawn_probe(&mut set, entry);
        }
    }
    Ok(out)
}

async fn probe_entry(
    client: &FetchClient,
    url: &str,
    meta: &Map<String, Value>,
    cancel: &CancellationToken,
) -> HistoryCheck {
    if let Some(r) = precheck(url, meta) {
        return r;
    }
    let Ok(parsed) = url::Url::parse(url) else {
        return compare_entry(url, meta, 0, &HeaderMap::new());
    };
    match probe_response(client, &parsed, cancel).await {
        Ok(resp) => compare_entry(url, meta, resp.status.as_u16(), &resp.headers),
        Err(e) => HistoryCheck {
            url: url.into(),
            name: history_name(meta),
            status: "error".into(),
            reason: e.to_string().chars().take(80).collect(),
            date: history_date(meta),
        },
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn update_errors_keep_legacy_history_details() {
        let meta = Map::from_iter([
            ("file_name".into(), Value::from("Older archive")),
            ("last_downloaded".into(), Value::from("2026-12-27")),
            ("metadata_state".into(), Value::from("unavailable")),
        ]);
        let pending = precheck("https://example.test/", &meta).unwrap();
        let unreachable = compare_entry("https://example.test/", &meta, 404, &HeaderMap::new());
        for row in [pending, unreachable] {
            assert_eq!(row.name, "Older archive");
            assert_eq!(row.date, "2026-12-27");
        }
        assert!(release_update(&serde_json::json!({"tag_name": "latest"}), "1.0").is_err());
        assert!(
            release_update(&serde_json::json!({"tag_name": " v2.0 "}), "1.0")
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn history_probe_records_the_full_length_of_a_partial_response() {
        use cyoa_storage::history::{
            HistoryProbe, load_history, merge_history_metadata, record_history,
        };
        use wiremock::{
            Mock, MockServer, ResponseTemplate,
            matchers::{header, path},
        };

        let server = MockServer::start().await;
        Mock::given(path("/project.json"))
            .and(header("range", "bytes=0-0"))
            .and(header("accept-encoding", "identity"))
            .respond_with(
                ResponseTemplate::new(206)
                    .insert_header("Content-Range", "bytes 0-0/128")
                    .insert_header("ETag", "\"original\"")
                    .set_body_bytes(b"x".to_vec()),
            )
            .expect(1)
            .mount(&server)
            .await;
        let url: url::Url = format!("{}/project.json", server.uri()).parse().unwrap();
        let client = FetchClient::new(cyoa_net::client::ClientConfig {
            policy: cyoa_net::policy::DestinationPolicy {
                origin: Some(url.clone()),
                allow_internal: true,
            },
            proxy: cyoa_net::proxy::ProxyConfig::disabled(),
            ..Default::default()
        })
        .unwrap();
        let cancel = CancellationToken::new();
        let probe = probe_history_baseline(&client, &url, &cancel).await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        record_history(
            &path,
            url.as_str(),
            "Game",
            "embed",
            true,
            || "2026-12-27T00:00:00".into(),
            "1",
        )
        .unwrap();
        merge_history_metadata(&path, url.as_str(), "1", probe).unwrap();
        let metadata = load_history(path);
        let entry = metadata[url.as_str()].as_object().unwrap();
        assert_eq!(entry["content_length"], "128");
        let changed = compare_entry(
            url.as_str(),
            entry,
            200,
            &headers(&[("etag", "\"changed\"")]),
        );
        assert_eq!(changed.status, "updated");
        cancel.cancel();
        assert!(matches!(
            probe_history_baseline(&client, &url, &cancel).await,
            HistoryProbe::Cancelled
        ));
    }

    #[test]
    fn version_parse_matches_python() {
        assert_eq!(parse_version("1.0.2-rev4"), [1, 0, 2]);
        assert_eq!(parse_version("1.1"), [1, 1, 0]);
        assert_eq!(parse_version("x.2.3.9"), [0, 2, 3]);
        assert!(parse_version("1.0.2") <= parse_version("1.0.2-rev4"));
    }

    #[test]
    fn release_decision() {
        let d = serde_json::json!({"tag_name": "v1.2.0", "html_url": "u", "body": "n"});
        assert_eq!(
            release_update(&d, "1.1.6").unwrap(),
            Some(UpdateInfo {
                version: "1.2.0".into(),
                url: "u".into(),
                notes: "n".into()
            })
        );
        assert_eq!(release_update(&d, "1.2.0").unwrap(), None);
        assert!(release_update(&serde_json::json!({}), "1.0").is_err());
    }

    fn h(pairs: &[(&'static str, &str)]) -> HeaderMap {
        headers(pairs)
    }

    #[test]
    fn identity_length_like_python() {
        assert_eq!(
            identity_total_length(&h(&[("content-range", "bytes 0-0/1234")])),
            Some(1234)
        );
        assert_eq!(
            identity_total_length(&h(&[("content-range", "bytes */99")])),
            Some(99)
        );
        assert_eq!(
            identity_total_length(&h(&[("content-length", "50")])),
            Some(50)
        );
        assert_eq!(
            identity_total_length(&h(&[
                ("content-length", "50"),
                ("content-encoding", "gzip")
            ])),
            None
        );
        assert_eq!(
            identity_total_length(&h(&[
                ("content-range", "bytes 0-0/abc"),
                ("content-length", "1")
            ])),
            None
        );
        // Unknown total: the 1-byte slice is not the file size.
        assert_eq!(
            identity_total_length(&h(&[
                ("content-range", "bytes 0-0/*"),
                ("content-length", "1")
            ])),
            None
        );
    }

    #[test]
    fn compare_like_python() {
        let meta: Map<String, Value> = serde_json::from_value(serde_json::json!({
            "success": true, "filename": "F", "etag": "\"a\"", "last_modified": "L1", "content_length": 10, "date": "D"
        }))
        .unwrap();
        let same = compare_entry(
            "u",
            &meta,
            206,
            &h(&[("etag", "\"a\""), ("content-range", "bytes 0-0/10")]),
        );
        assert_eq!(
            (
                same.status.as_str(),
                same.reason.as_str(),
                same.date.as_str()
            ),
            ("current", "", "D")
        );
        let changed = compare_entry(
            "u",
            &meta,
            200,
            &h(&[
                ("etag", "\"b\""),
                ("last-modified", "L2"),
                ("content-length", "11"),
            ]),
        );
        assert_eq!(changed.status, "updated");
        assert_eq!(changed.reason, "ETag, Last-Modified, size 10→11");
        let down = compare_entry("u", &meta, 404, &HeaderMap::new());
        assert_eq!(
            (down.status.as_str(), down.reason.as_str()),
            ("unreachable", "HTTP 404")
        );
        let pending: Map<String, Value> = serde_json::from_value(
            serde_json::json!({"success": true, "metadata_state": "pending"}),
        )
        .unwrap();
        assert!(
            precheck("u", &pending)
                .unwrap()
                .reason
                .starts_with("Baseline metadata is not ready")
        );
        let hist: Map<String, Value> = serde_json::from_value(
            serde_json::json!({"a": {"success": true}, "b": {"success": false}, "c": 1}),
        )
        .unwrap();
        assert_eq!(checkable_entries(&hist).len(), 1);
    }

    #[test]
    fn invalid_partial_ranges_cannot_establish_a_file_size() {
        let meta = serde_json::json!({"content_length": 99});
        for range in [
            "bytes 4-1/99",
            "bytes 0-99/99",
            "bytes */99",
            "bytes 0-0/+99",
        ] {
            let result = compare_entry(
                "u",
                meta.as_object().unwrap(),
                206,
                &h(&[("content-range", range), ("content-length", "1")]),
            );
            assert_eq!(result.status, "error", "{range}");
        }
    }

    #[tokio::test]
    async fn progress_callback_cancelling_the_final_result_cancels_the_update_check() {
        let client = FetchClient::new(Default::default()).unwrap();
        let history = serde_json::json!({"https://example.test": {
            "success": true, "metadata_state": "pending"
        }});
        let cancel = CancellationToken::new();
        let result = batch_check_updates(
            &client,
            history.as_object().unwrap(),
            1,
            &cancel,
            &|done, total| {
                assert_eq!((done, total), (1, 1));
                cancel.cancel();
            },
        )
        .await;
        assert!(matches!(result, Err(crate::run::RunError::Cancelled)));
    }

    #[test]
    fn update_check_requires_shared_metadata_and_ignores_partial_body_length() {
        let meta =
            serde_json::json!({"filename": "game", "content_length": "00020", "etag": "\"old\""})
                .as_object()
                .unwrap()
                .clone();
        let insufficient = compare_entry("u", &meta, 206, &h(&[("content-length", "1")]));
        assert_eq!(insufficient.status, "error");
        let same_etag = compare_entry(
            "u",
            &meta,
            206,
            &h(&[("content-length", "1"), ("etag", "\"old\"")]),
        );
        assert_eq!(same_etag.status, "current");
        let same_size = compare_entry("u", &meta, 200, &h(&[("content-length", "20")]));
        assert_eq!(same_size.status, "current");
    }
}
