//! F-033 Retry Images (Python GUI `_retry_failed_images`): re-download the
//! URLs listed in every `failed_images.txt` under the output folder and embed
//! them as `data:` URIs into the project JSON files that reference them.

use cyoa_net::client::{FetchClient, FetchOptions, header};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

const RETRY_SPOOL_LIMIT_BYTES: usize = 512 * 1024 * 1024;

/// What Retry Images found before downloading (Python's early dialogs).
#[derive(Debug, PartialEq, Eq)]
pub enum RetryImagesPlan {
    /// "failed_images.txt tidak ditemukan di:\n{outdir}"
    NoReports,
    /// "No failed image URLs found in failed_images.txt"
    NoUrls,
    /// "Tidak ada .json project ditemukan di:\n{outdir}"
    NoProjects,
    Ready {
        urls: Vec<String>,
        json_files: Vec<PathBuf>,
    },
}

pub(crate) fn retry_files(root: &Path) -> Vec<PathBuf> {
    retry_files_until(root, &CancellationToken::new()).unwrap_or_default()
}

fn retry_files_until(root: &Path, cancel: &CancellationToken) -> Option<Vec<PathBuf>> {
    let mut pending = vec![root.to_path_buf()];
    let mut files = Vec::new();
    while let Some(dir) = pending.pop() {
        if cancel.is_cancelled() {
            return None;
        }
        // The caller may explicitly choose a linked output directory. Only
        // links found inside it are excluded from the scan.
        if dir != root && cyoa_core::paths::is_link_or_junction(&dir) {
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        let mut ordered = Vec::new();
        for entry in entries.flatten() {
            if cancel.is_cancelled() {
                return None;
            }
            ordered.push(entry);
        }
        let mut entries = ordered;
        entries.sort_unstable_by_key(|entry| entry.file_name());
        let mut dirs = Vec::new();
        for entry in entries {
            if cancel.is_cancelled() {
                return None;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if cyoa_core::paths::is_link_or_junction(&path) {
                continue;
            }
            if kind.is_dir() {
                if !crate::output::is_site_lock_directory(&path) {
                    dirs.push(path);
                }
            } else if kind.is_file() {
                files.push(path);
            }
        }
        pending.extend(dirs.into_iter().rev());
    }
    Some(files)
}

/// Collect failed URLs in first-seen order and find project JSON candidates.
pub fn plan_retry_images(outdir: &Path) -> RetryImagesPlan {
    plan_retry_images_cancellable(outdir, &CancellationToken::new())
        .unwrap_or(RetryImagesPlan::NoReports)
}

pub fn plan_retry_images_cancellable(
    outdir: &Path,
    cancel: &CancellationToken,
) -> Option<RetryImagesPlan> {
    if cancel.is_cancelled() {
        return None;
    }
    let files = retry_files_until(outdir, cancel)?;
    let reports: Vec<&PathBuf> = files
        .iter()
        .filter(|p| p.file_name().is_some_and(|n| n == "failed_images.txt"))
        .collect();
    if reports.is_empty() {
        return Some(RetryImagesPlan::NoReports);
    }
    let mut urls: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for r in reports {
        if cancel.is_cancelled() {
            return None;
        }
        let Ok(bytes) = fs::read(r) else {
            tracing::warn!("Cannot read {} during image retry", r.display());
            continue;
        };
        for (reference, source, base) in report_entries(&String::from_utf8_lossy(&bytes)) {
            if cancel.is_cancelled() {
                return None;
            }
            if let Some(url) = resolve_image_reference(reference, base.or(source))
                && seen.insert(url.clone())
            {
                urls.push(url);
            }
        }
    }
    if urls.is_empty() {
        return Some(RetryImagesPlan::NoUrls);
    }
    let json_files: Vec<PathBuf> = files
        .into_iter()
        .take_while(|_| !cancel.is_cancelled())
        .filter(|p| {
            let n = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            n.ends_with(".json")
                && !n.ends_with("_metadata.json")
                && !is_original_backup(p, &n)
                && n != "download_state.json"
                && n != "download_history.json"
        })
        .collect();
    if cancel.is_cancelled() {
        return None;
    }
    Some(if json_files.is_empty() {
        RetryImagesPlan::NoProjects
    } else {
        RetryImagesPlan::Ready { urls, json_files }
    })
}

fn is_original_backup(path: &Path, name: &str) -> bool {
    let Some(stem) = name.strip_suffix("_original.json") else {
        return false;
    };
    path.with_file_name(format!("{stem}.json")).is_file()
        && !path
            .with_file_name(format!("{stem}_original_metadata.json"))
            .is_file()
}

fn report_entries(text: &str) -> impl Iterator<Item = (&str, Option<&str>, Option<&str>)> {
    let mut source = None;
    let mut base = None;
    text.lines().filter_map(move |line| {
        let line = line.trim();
        if line.starts_with("# ---") {
            source = None;
            base = None;
        } else if let Some(value) = line.strip_prefix("# Source CYOA :") {
            source = Some(value.trim());
        } else if let Some(value) = line.strip_prefix("# Project Base :") {
            base = Some(value.trim());
        } else if !line.is_empty() && !line.starts_with('#') {
            return Some((line.split('\t').next()?.trim(), source, base));
        }
        None
    })
}

fn resolve_image_reference(reference: &str, base: Option<&str>) -> Option<String> {
    if reference.is_empty() || reference.starts_with('#') {
        return None;
    }
    let url = url::Url::parse(reference)
        .or_else(|_| url::Url::parse(base.unwrap_or_default())?.join(reference))
        .ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.into())
}

fn project_base(path: &Path) -> Option<String> {
    let parent = path.parent()?;
    let stem = path.file_stem()?.to_str()?;
    let metadata = fs::read_to_string(parent.join(format!("{stem}_metadata.json")))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
    let url_field = |key| {
        metadata
            .as_ref()?
            .get(key)?
            .as_str()
            .filter(|value| !value.is_empty())
    };
    if let Some(base) = url_field("base_url") {
        return Some(base.to_owned());
    }
    let report = fs::read_to_string(parent.join("failed_images.txt")).unwrap_or_default();
    let source = url_field("source_url");
    let bases: BTreeSet<_> = report_entries(&report)
        .filter(|(_, report_source, _)| source.is_none() || source == *report_source)
        .filter_map(|(_, report_source, base)| base.or(report_source))
        .collect();
    if bases.len() == 1 {
        return bases.into_iter().next().map(str::to_owned);
    }
    url_field("project_url").or(source).map(str::to_owned)
}

fn project_references(text: &str, path: &Path, urls: &[String]) -> HashMap<String, Vec<String>> {
    let mut references = HashMap::<String, Vec<String>>::new();
    let base = project_base(path);
    let urls: HashSet<&str> = urls.iter().map(String::as_str).collect();
    for path in cyoa_parse::deep_scan::collect_project_assets(text).images {
        if let Some(url) = resolve_image_reference(&path, base.as_deref())
            && url != path
            && urls.contains(url.as_str())
            && let Ok(quoted) = serde_json::to_string(&path)
        {
            references.entry(url).or_default().push(quoted);
        }
    }
    references
}

async fn fetch_data_uri(
    client: &FetchClient,
    url: &str,
    cancel: &CancellationToken,
) -> Result<String, String> {
    let parsed = url::Url::parse(url).map_err(|e| e.to_string())?;
    let mut opts = FetchOptions::default();
    opts.headers.insert(
        header::USER_AGENT,
        header::HeaderValue::from_static("Mozilla/5.0"),
    );
    let resp = client
        .get(&parsed, &opts, cancel)
        .await
        .map_err(|e| e.to_string())?;
    let mut mime = resp
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if mime.is_empty() {
        mime = crate::fetch::guess_mime_from_url(url)
            .unwrap_or("image/webp")
            .to_owned();
    }
    if !mime.strip_prefix("image/").is_some_and(|subtype| {
        !subtype.is_empty()
            && subtype
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"+._-".contains(&c))
    }) {
        return Err(format!("response is not an image ({mime})"));
    }
    let body = FetchClient::bytes(resp, 256 * 1024 * 1024)
        .await
        .map_err(|e| e.to_string())?;
    if body.is_empty() {
        return Err("downloaded image is empty".into());
    }
    if crate::localize::asset_is_error_document(&mime, &body, true) {
        return Err("response body contains an error document".into());
    }
    Ok(format!(
        "data:{mime};base64,{}",
        crate::pipeline::encode_base64(&body)
    ))
}

/// Characters that continue a URL: a match followed by one is a prefix of
/// a longer URL (`a.png` in `a.png?size=2`), not a reference to it.
pub(crate) fn continues_url(tail: &str) -> bool {
    // Characters that keep a URL going inside a JSON string (`@2x.png`,
    // `:8080`, `;v=1`), plus the original set. Prose delimiters such as `)`
    // and `,` stay terminators so `url(https://x/a.png)` still patches.
    tail.starts_with("\\/")
        || tail.starts_with("\\u")
        || tail
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || "?&=._~%/-+#:@;".contains(c))
}

fn find_bounded(text: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    let mut from = 0;
    while let Some(i) = text[from..].find(needle).map(|i| i + from) {
        let end = i + needle.len();
        let tail = &text[end..];
        // JSON-escaped continuations (`\/other.png`, `&x=1`) also
        // extend the URL.
        if !continues_url(tail) {
            return Some(i);
        }
        from = i + 1;
        while !text.is_char_boundary(from) {
            from += 1;
        }
    }
    None
}

fn replace_bounded(text: &str, needle: &str, with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = find_bounded(rest, needle) {
        out.push_str(&rest[..i]);
        out.push_str(with);
        rest = &rest[i + needle.len()..];
    }
    out.push_str(rest);
    out
}

fn json_string_values(text: &str) -> impl Iterator<Item = regex::Match<'_>> {
    static STRINGS: std::sync::LazyLock<Option<regex::Regex>> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#""(?:[^"\\]|\\.)*""#).ok());
    STRINGS.as_ref().into_iter().flat_map(move |regex| {
        regex
            .find_iter(text)
            .filter(move |token| !text[token.end()..].trim_ascii_start().starts_with(':'))
    })
}

fn matches_image_value(value: &str, plain: &str, escaped: &str, aliases: &[&str]) -> bool {
    aliases.contains(&value)
        || find_bounded(value, plain).is_some()
        || find_bounded(value, escaped).is_some()
}

fn patch_image_values(
    text: &str,
    plain: &str,
    escaped: &str,
    aliases: &[&str],
    uri: &str,
) -> String {
    let mut result = String::with_capacity(text.len());
    let mut last = 0;
    for token in json_string_values(text) {
        let value = token.as_str();
        if !matches_image_value(value, plain, escaped, aliases) {
            continue;
        }
        result.push_str(&text[last..token.start()]);
        if aliases.contains(&value) {
            result.push('"');
            result.push_str(uri);
            result.push('"');
        } else {
            result.push_str(&replace_bounded(
                &replace_bounded(value, plain, uri),
                escaped,
                uri,
            ));
        }
        last = token.end();
    }
    result.push_str(&text[last..]);
    result
}

/// Python `_do_retry`: returns the number of patched references.
pub async fn retry_failed_images(
    client: &FetchClient,
    urls: &[String],
    json_files: &[PathBuf],
    cancel: &CancellationToken,
) -> usize {
    let mut patched = 0usize;
    let spool = tempfile::tempdir()
        .inspect_err(|e| tracing::warn!("Could not create retry image cache: {e}"))
        .ok();
    let mut embedded: HashMap<&str, PathBuf> = HashMap::new();
    let mut spool_bytes = 0;
    let mut failed = HashSet::new();
    'projects: for path in json_files {
        if cancel.is_cancelled() {
            break;
        }
        if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
            || cyoa_core::paths::is_link_or_junction(path)
        {
            continue;
        }
        let Ok(original) = fs::read_to_string(path) else {
            tracing::warn!("  Cannot read {}", path.display());
            continue;
        };
        let valid = |text: &str| {
            serde_json::from_str::<serde_json::Value>(text.strip_prefix('\u{feff}').unwrap_or(text))
                .is_ok_and(|v| v.is_object())
        };
        if !valid(&original) {
            continue;
        }
        let mut text = original.clone();
        let references = project_references(&text, path, urls);
        let mut file_patched = 0usize;
        let mut changed = false;
        // Counted only once the file is written (a locked file patches nothing).
        for url in urls {
            if cancel.is_cancelled() {
                break 'projects;
            }
            if failed.contains(url) {
                continue;
            }
            // Bounded matches only: a bare substring replace would also
            // rewrite the prefix of `a.png?size=2`.
            let plain = url.as_str();
            let escaped = url.replace('/', "\\/");
            let relative: Vec<String> = references
                .get(url)
                .into_iter()
                .flatten()
                .flat_map(|reference| [reference.clone(), reference.replace('/', "\\/")])
                .collect();
            let aliases: Vec<&str> = relative.iter().map(String::as_str).collect();
            if !json_string_values(&text)
                .any(|token| matches_image_value(token.as_str(), plain, &escaped, &aliases))
            {
                continue;
            }
            let name = url.rsplit('/').next().unwrap_or(url);
            let cached = match embedded.get(url.as_str()) {
                Some(path) => tokio::fs::read_to_string(path).await.ok(),
                None => None,
            };
            let uri = if let Some(uri) = cached {
                tracing::info!("  Reused retry image: {name}");
                uri
            } else {
                match fetch_data_uri(client, url, cancel).await {
                    Ok(uri) => {
                        tracing::info!("  Re-embedded: {name}");
                        if let Some(dir) = &spool
                            && !embedded.contains_key(url.as_str())
                            && uri.len() <= RETRY_SPOOL_LIMIT_BYTES - spool_bytes
                        {
                            let file = dir.path().join(embedded.len().to_string());
                            match tokio::fs::write(&file, uri.as_bytes()).await {
                                Ok(()) => {
                                    embedded.insert(url, file);
                                    spool_bytes += uri.len();
                                }
                                Err(error) => {
                                    let _ = tokio::fs::remove_file(file).await;
                                    tracing::warn!("Could not cache retry image: {error}");
                                }
                            }
                        }
                        uri
                    }
                    Err(e) => {
                        let short: String = url.chars().take(60).collect();
                        tracing::warn!("  Still failing: {short} - {e}");
                        failed.insert(url);
                        continue;
                    }
                }
            };
            text = patch_image_values(&text, plain, &escaped, &aliases, &uri);
            changed = true;
            file_patched += 1;
        }
        if changed {
            if cancel.is_cancelled() {
                break;
            }
            if !valid(&text)
                || cyoa_core::paths::is_link_or_junction(path)
                || !fs::read_to_string(path).is_ok_and(|current| current == original)
            {
                tracing::warn!(
                    "  Retry Images left {} unchanged because an edit or invalid data was detected",
                    path.display()
                );
                continue;
            }
            match cyoa_storage::atomic_io::atomic_write_text(path, &text) {
                Ok(_) => {
                    patched += file_patched;
                    tracing::info!(
                        "  Updated: {}",
                        path.file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    )
                }
                Err(e) => tracing::error!("  Write failed for {}: {e}", path.display()),
            }
        }
    }
    if patched > 0 {
        tracing::info!("[Retry Images] Done — {patched} gambar berhasil di-embed.");
    } else {
        tracing::warn!("[Retry Images] No project images were updated.");
    }
    patched
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn cancelled_plan_exits_before_scanning() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(plan_retry_images_cancellable(Path::new("."), &cancel).is_none());
    }

    #[test]
    fn image_retry_preserves_json_keys_even_when_they_match_a_url_or_alias() {
        let url = "https://x.test/a.png";
        let text = r#"{"https://x.test/a.png":0,"assets/a.png":1,"image":"assets/a.png","html":"url(https://x.test/a.png)"}"#;
        let result = patch_image_values(
            text,
            url,
            "",
            &[r#""assets/a.png""#],
            "data:image/png;base64,eA==",
        );
        let json: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(json[url], 0);
        assert_eq!(json["assets/a.png"], 1);
        assert_eq!(json["image"], "data:image/png;base64,eA==");
        assert_eq!(json["html"], "url(data:image/png;base64,eA==)");
    }

    #[test]
    fn bounded_replace_skips_longer_urls() {
        let text =
            r#"{"a":"https://x/a.png","b":"https://x/a.png?size=2","c":"url(https://x/a.png)"}"#;
        assert_eq!(
            replace_bounded(text, "https://x/a.png", "data:"),
            r#"{"a":"data:","b":"https://x/a.png?size=2","c":"url(data:)"}"#
        );
    }

    #[test]
    fn bounded_replace_skips_retina_and_matrix_suffixes() {
        for text in [
            r#"{"a":"https://x/a.png@2x.png"}"#,
            r#"{"a":"https://x/a.png;v=2"}"#,
            r#"{"a":"https://x/a.png:8080/x"}"#,
        ] {
            assert_eq!(replace_bounded(text, "https://x/a.png", "data:"), text);
        }
    }

    #[test]
    fn bounded_replace_skips_escaped_longer_urls() {
        let text = r#"{"a":"https:\/\/x\/a.png","b":"https:\/\/x\/a.png\/other.png"}"#;
        assert_eq!(
            replace_bounded(text, r"https:\/\/x\/a.png", "data:"),
            r#"{"a":"data:","b":"https:\/\/x\/a.png\/other.png"}"#
        );
    }

    #[test]
    fn resolves_relative_reports_and_project_references_against_project_base() {
        let out = tempfile::tempdir().unwrap();
        let path = out.path().join("project.json");
        let text = r#"{"image":"../art/a.png","other":{"image":"../art/b.png"}}"#;
        fs::write(&path, text).unwrap();
        fs::write(out.path().join("failed_images.txt"),
            "# Source CYOA : https://catalog.example/story\n# Project Base : https://site.example/story/data/\n../art/a.png\tHTTP 404\n"
        ).unwrap();
        let RetryImagesPlan::Ready { urls, .. } = plan_retry_images(out.path()) else {
            panic!("expected retry plan");
        };
        assert_eq!(urls, ["https://site.example/story/art/a.png"]);
        assert_eq!(
            project_references(text, &path, &urls),
            HashMap::from([(urls[0].clone(), vec![r#""../art/a.png""#.to_owned()])])
        );
    }

    #[test]
    fn plan_reads_reports_and_projects() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(plan_retry_images(t.path()), RetryImagesPlan::NoReports);
        fs::create_dir_all(t.path().join("a")).unwrap();
        fs::write(
            t.path().join("a/failed_images.txt"),
            "# header\n\nnot-url\tx\n",
        )
        .unwrap();
        assert_eq!(plan_retry_images(t.path()), RetryImagesPlan::NoUrls);
        fs::write(
            t.path().join("a/failed_images.txt"),
            "https://x.example/a.png\tHTTP 404\nhttps://x.example/a.png\nhttps://x.example/b.png\n",
        )
        .unwrap();
        assert_eq!(plan_retry_images(t.path()), RetryImagesPlan::NoProjects);
        fs::write(t.path().join("a/p.json"), "{}").unwrap();
        fs::write(t.path().join("a/p_metadata.json"), "{}").unwrap();
        fs::write(t.path().join("download_state.json"), "{}").unwrap();
        match plan_retry_images(t.path()) {
            RetryImagesPlan::Ready { urls, json_files } => {
                assert_eq!(
                    urls,
                    vec!["https://x.example/a.png", "https://x.example/b.png"]
                );
                assert_eq!(json_files, vec![t.path().join("a/p.json")]);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn live_project_names_ending_in_original_are_retryable() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(
            root.join("failed_images.txt"),
            "https://example.test/image.png\n",
        )
        .unwrap();
        for name in [
            "one.json",
            "one_original.json",
            "custom_original.json",
            "two.json",
            "two_original.json",
            "two_original_metadata.json",
        ] {
            fs::write(root.join(name), "{}").unwrap();
        }
        let RetryImagesPlan::Ready { json_files, .. } = plan_retry_images(root) else {
            panic!("plan")
        };
        assert!(json_files.contains(&root.join("custom_original.json")));
        assert!(json_files.contains(&root.join("two_original.json")));
        assert!(!json_files.contains(&root.join("one_original.json")));
    }
}
