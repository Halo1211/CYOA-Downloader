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

fn walk_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(root) else { return };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    let mut dirs = Vec::new();
    for p in entries {
        if cyoa_core::paths::is_link_or_junction(&p) {
            continue;
        }
        if p.is_dir() {
            dirs.push(p);
        } else {
            out.push(p);
        }
    }
    for d in dirs {
        walk_files(&d, out);
    }
}

/// Collect failed URLs in first-seen order and find project JSON candidates.
pub fn plan_retry_images(outdir: &Path) -> RetryImagesPlan {
    let mut files = Vec::new();
    walk_files(outdir, &mut files);
    let reports: Vec<&PathBuf> = files
        .iter()
        .filter(|p| p.file_name().is_some_and(|n| n == "failed_images.txt"))
        .collect();
    if reports.is_empty() {
        return RetryImagesPlan::NoReports;
    }
    let mut urls: Vec<String> = Vec::new();
    for r in reports {
        let Ok(bytes) = fs::read(r) else {
            tracing::warn!("Cannot read {} during image retry", r.display());
            continue;
        };
        for (reference, source, base) in report_entries(&String::from_utf8_lossy(&bytes)) {
            if let Some(url) = resolve_image_reference(reference, base.or(source))
                && !urls.contains(&url)
            {
                urls.push(url);
            }
        }
    }
    if urls.is_empty() {
        return RetryImagesPlan::NoUrls;
    }
    let json_files: Vec<PathBuf> = files
        .into_iter()
        .filter(|p| {
            let n = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            n.ends_with(".json")
                && !n.ends_with("_metadata.json")
                && n != "download_state.json"
                && n != "download_history.json"
        })
        .collect();
    if json_files.is_empty() {
        return RetryImagesPlan::NoProjects;
    }
    RetryImagesPlan::Ready { urls, json_files }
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
    let Some(base) = project_base(path) else {
        return references;
    };
    let urls: HashSet<&str> = urls.iter().map(String::as_str).collect();
    for path in cyoa_parse::deep_scan::collect_project_assets(text).images {
        if url::Url::parse(&path).is_err()
            && let Some(url) = resolve_image_reference(&path, Some(&base))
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
        .to_owned();
    if mime.is_empty() {
        mime = crate::fetch::guess_mime_from_url(url)
            .unwrap_or("image/webp")
            .to_owned();
    }
    if !mime.starts_with("image/") {
        return Err(format!("response is not an image ({mime})"));
    }
    let body = FetchClient::bytes(resp, 256 * 1024 * 1024)
        .await
        .map_err(|e| e.to_string())?;
    if body.is_empty() {
        return Err("downloaded image is empty".into());
    }
    Ok(format!(
        "data:{mime};base64,{}",
        crate::pipeline::encode_base64(&body)
    ))
}

/// Characters that continue a URL: a match followed by one is a prefix of
/// a longer URL (`a.png` in `a.png?size=2`), not a reference to it.
fn continues_url(c: char) -> bool {
    // Characters that keep a URL going inside a JSON string (`@2x.png`,
    // `:8080`, `;v=1`), plus the original set. Prose delimiters such as `)`
    // and `,` stay terminators so `url(https://x/a.png)` still patches.
    c.is_ascii_alphanumeric() || "?&=._~%/-+#:@;".contains(c)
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
        let escaped = tail.starts_with("\\/") || tail.starts_with("\\u");
        if !escaped && !tail.chars().next().is_some_and(continues_url) {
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

/// Python `_do_retry`: returns the number of patched references.
pub async fn retry_failed_images(
    client: &FetchClient,
    urls: &[String],
    json_files: &[PathBuf],
    cancel: &CancellationToken,
) -> usize {
    let mut patched = 0usize;
    let mut embedded: HashMap<String, String> = HashMap::new();
    for path in json_files {
        if cancel.is_cancelled() {
            break;
        }
        let Ok(bytes) = fs::read(path) else {
            tracing::warn!("  Cannot read {}", path.display());
            continue;
        };
        let mut text = String::from_utf8_lossy(&bytes).into_owned();
        let references = project_references(&text, path, urls);
        let mut file_patched = 0usize;
        let mut changed = false;
        // Counted only once the file is written (a locked file patches nothing).
        for url in urls {
            // Bounded matches only: a bare substring replace would also
            // rewrite the prefix of `a.png?size=2`.
            let plain = url.as_str();
            let escaped = url.replace('/', "\\/");
            let relative = references.get(url).map(Vec::as_slice).unwrap_or_default();
            if find_bounded(&text, plain).is_none()
                && find_bounded(&text, &escaped).is_none()
                && !relative.iter().any(|reference| {
                    text.contains(reference) || text.contains(&reference.replace('/', "\\/"))
                })
            {
                continue;
            }
            let name = url.rsplit('/').next().unwrap_or(url);
            let uri = if let Some(uri) = embedded.get(url) {
                tracing::info!("  Reused retry image: {name}");
                uri
            } else {
                match fetch_data_uri(client, url, cancel).await {
                    Ok(uri) => {
                        tracing::info!("  Re-embedded: {name}");
                        embedded.entry(url.clone()).or_insert(uri)
                    }
                    Err(e) => {
                        let short: String = url.chars().take(60).collect();
                        tracing::warn!("  Still failing: {short} - {e}");
                        continue;
                    }
                }
            };
            text = replace_bounded(&replace_bounded(&text, plain, uri), &escaped, uri);
            let quoted = format!("\"{uri}\"");
            for reference in relative {
                text = text
                    .replace(reference, &quoted)
                    .replace(&reference.replace('/', "\\/"), &quoted);
            }
            changed = true;
            file_patched += 1;
        }
        if changed {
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
        tracing::warn!("[Retry Images] No images were successfully downloaded.");
    }
    patched
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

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
}
