//! F-033 Retry Assets (Python `download/website_recovery.py`): retry the
//! failed URLs recorded in `failed_assets.txt` / `backup_report.txt`,
//! re-localize text assets, mark recovered rows and rewrite the failure log.
//!
//! Manual recovery also continues route archives with failures, pending
//! routes, or interrupted checkpoints.

use crate::website::AssetSink;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebsiteRecoverySummary {
    pub discovered_assets: usize,
    pub recovered_assets: usize,
    /// URLs recovered in each canonical output folder during manual recovery.
    pub recovered_by_folder: BTreeMap<PathBuf, BTreeSet<String>>,
    pub cancelled: bool,
    pub failed_assets: usize,
    pub archives_resumed: usize,
    pub new_routes: usize,
    /// Archives identified for continuation whose resume attempt failed.
    pub archives_pending: usize,
}

fn re(p: &str) -> Option<regex::Regex> {
    regex::Regex::new(p).ok()
}
static SOURCE_RE: LazyLock<Option<regex::Regex>> =
    LazyLock::new(|| re(r"(?i)^(?:Source|Start URL)\s*:\s*(https?://\S+)"));
static URL_RE: LazyLock<Option<regex::Regex>> =
    LazyLock::new(|| re(r"(?i)^\s*URL\s*:\s*(https?://\S+)"));
static FAILED_LINE_RE: LazyLock<Option<regex::Regex>> = LazyLock::new(|| re(r"(?i)(https?://\S+)"));

fn cap(r: &LazyLock<Option<regex::Regex>>, s: &str, anchored: bool) -> Option<String> {
    let r = r.as_ref()?;
    let c = r.captures(s)?;
    let m = c.get(1)?;
    if anchored && c.get(0)?.start() != 0 {
        return None;
    }
    Some(m.as_str().to_owned())
}

fn is_failure_row(stripped: &str) -> bool {
    ["✗", "×", "âœ—"].iter().any(|p| stripped.starts_with(p))
}

/// The failure URL on one report line (Python `_URL_RE.match(line) or ...`).
fn line_url(line: &str) -> Option<String> {
    cap(&URL_RE, line, true).or_else(|| {
        if is_failure_row(line.trim()) {
            cap(&FAILED_LINE_RE, line, false)
        } else {
            None
        }
    })
}

/// Python `str.splitlines()` (all universal newline separators).
fn py_splitlines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let sep = matches!(
            c,
            '\n' | '\r'
                | '\x0b'
                | '\x0c'
                | '\x1c'
                | '\x1d'
                | '\x1e'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        );
        if sep {
            out.push(&s[start..i]);
            let mut end = i + c.len_utf8();
            if c == '\r' && chars.peek().is_some_and(|(_, n)| *n == '\n') {
                chars.next();
                end += 1;
            }
            start = end;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Track collision rows in both the parser and the report rewriter.
fn report_lines(text: &str) -> impl Iterator<Item = (&str, bool)> {
    let mut in_collisions = false;
    py_splitlines(text).into_iter().map(move |line| {
        let t = line.trim().trim_start_matches('\u{feff}');
        if t == "PATH COLLISIONS" {
            in_collisions = true;
            return (line, true);
        }
        if in_collisions {
            let collision_line = t.is_empty()
                || t.starts_with("====")
                || t.starts_with("These files had name conflicts")
                || t.starts_with("The JS/CSS referencing them")
                || ["URL ", "Wanted ", "Saved as "]
                    .iter()
                    .any(|p| t.starts_with(p));
            if collision_line {
                return (line, true);
            }
            in_collisions = false;
        }
        (line, false)
    })
}

/// Python `_parse_failure_report`: `(source, urls)` in first-seen order.
pub fn parse_failure_report_text(text: &str) -> (String, Vec<String>) {
    let mut source = String::new();
    let mut urls = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (line, collision) in report_lines(text.strip_prefix('\u{feff}').unwrap_or(text)) {
        if collision {
            continue;
        }
        if source.is_empty()
            && let Some(s) = cap(&SOURCE_RE, line.trim(), true)
        {
            source = s.trim().to_owned();
        }
        if let Some(u) = line_url(line)
            && seen.insert(u.clone())
        {
            urls.push(u);
        }
    }
    (source, urls)
}

fn read_regular_file(path: &Path) -> Option<Vec<u8>> {
    if !fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
        || cyoa_core::paths::is_link_or_junction(path)
    {
        return None;
    }
    fs::read(path).ok()
}

fn read_lossy(path: &Path) -> Option<String> {
    read_regular_file(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Python `_mark_recovered_backup_urls` on text; `None` when unchanged.
pub fn mark_recovered_text(text: &str, recovered: &BTreeSet<String>) -> Option<(String, usize)> {
    let mut changed = 0;
    let mut updated = Vec::new();
    for (line, collision) in report_lines(text) {
        let content = line.strip_prefix('\u{feff}').unwrap_or(line);
        let Some(url) = (!collision)
            .then(|| line_url(content))
            .flatten()
            .filter(|url| recovered.contains(url))
        else {
            updated.push(line.to_owned());
            continue;
        };
        let indent = &line[..line.len() - content.trim_start().len()];
        if cap(&URL_RE, content, true).is_some() {
            updated.push(format!("{indent}Recovered URL : {url}"));
        } else {
            updated.push(format!("{indent}✓ RECOVERED {url}"));
        }
        changed += 1;
    }
    (changed > 0).then(|| (updated.join("\n").trim_end().to_owned() + "\n", changed))
}

fn mark_recovered_backup_urls(path: &Path, recovered: &BTreeSet<String>) {
    if recovered.is_empty()
        || !path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().to_lowercase() == "backup_report.txt")
    {
        return;
    }
    let Some(text) = read_lossy(path) else {
        return;
    };
    if let Some((new, n)) = mark_recovered_text(&text, recovered) {
        match cyoa_storage::atomic_io::atomic_write_text(path, &new) {
            Ok(_) => tracing::info!("Marked {n} recovered failure row(s) in {}", path.display()),
            Err(error) => tracing::warn!("Could not update {}: {error}", path.display()),
        }
    }
}

/// Reports under `root` (Python `rglob("failed_assets.txt") + rglob("backup_report.txt")`).
fn reports(root: &Path) -> Vec<PathBuf> {
    let mut failed = Vec::new();
    let mut backup = Vec::new();
    for p in crate::image_retry::retry_files(root) {
        match p.file_name().and_then(|n| n.to_str()) {
            Some(name) if name.eq_ignore_ascii_case("failed_assets.txt") => failed.push(p),
            Some(name) if name.eq_ignore_ascii_case("backup_report.txt") => backup.push(p),
            _ => {}
        }
    }
    failed.extend(backup);
    failed
}

fn manifests(root: &Path) -> Vec<PathBuf> {
    crate::image_retry::retry_files(root)
        .into_iter()
        .filter(|p| p.file_name().is_some_and(|n| n == "archive_manifest.json"))
        .collect()
}

fn read_manifest(path: &Path) -> Option<serde_json::Value> {
    let bytes = read_regular_file(path)?;
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()
}

fn manifest_source(v: &serde_json::Value) -> Option<&str> {
    ["start_url", "source_url"]
        .into_iter()
        .filter_map(|key| v.get(key).and_then(serde_json::Value::as_str))
        .map(str::trim)
        .find(|value| !value.is_empty())
}

fn manifest_needs_routes(path: &Path) -> Option<String> {
    let v = read_manifest(path)?;
    let truthy = |k: &str| match v.get(k) {
        None | Some(serde_json::Value::Null) | Some(serde_json::Value::Bool(false)) => false,
        Some(serde_json::Value::Array(a)) => !a.is_empty(),
        Some(serde_json::Value::Object(o)) => !o.is_empty(),
        Some(serde_json::Value::String(s)) => !s.is_empty(),
        Some(serde_json::Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(serde_json::Value::Bool(true)) => true,
    };
    (truthy("route_failures") || truthy("route_limit_reached"))
        .then(|| manifest_source(&v).unwrap_or_default().to_owned())
}

fn interrupted(root: &Path) -> Vec<(PathBuf, String)> {
    cyoa_storage::archive_checkpoint::default_root()
        .map(|cp| cyoa_storage::archive_checkpoint::interrupted(root, &cp))
        .unwrap_or_default()
}

/// Python `has_website_recovery_work`.
pub fn has_website_recovery_work(root: &Path) -> bool {
    if !root.is_dir() {
        return false;
    }
    if reports(root)
        .iter()
        .any(|r| read_lossy(r).is_some_and(|t| !parse_failure_report_text(&t).1.is_empty()))
    {
        return true;
    }
    if manifests(root)
        .iter()
        .any(|m| manifest_needs_routes(m).is_some())
    {
        return true;
    }
    !interrupted(root).is_empty()
}

/// Python `retry_website_assets`, including route continuation.
pub fn retry_website_assets(
    root: &Path,
    client: &cyoa_net::client::FetchClient,
    handle: &tokio::runtime::Handle,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<WebsiteRecoverySummary, String> {
    let folder = lock_recovery_folder(root)?;
    retry_website_assets_with(&folder, client, handle, cancel, true)
}

fn lock_recovery_folder(root: &Path) -> Result<crate::output::SiteFolder, String> {
    if !root.is_dir() {
        return Err(format!("Output folder not found: {}", root.display()));
    }
    let path = fs::canonicalize(root).map_err(|error| error.to_string())?;
    crate::output::SiteFolder::try_lock(path)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("Another archive operation is using {}", root.display()))
}

fn lock_archive_under_root(
    root: &Path,
    archive: &Path,
) -> Result<Vec<crate::output::SiteFolder>, String> {
    let relative = archive
        .strip_prefix(root)
        .map_err(|_| format!("Archive is outside {}", root.display()))?;
    let mut leases = Vec::new();
    let mut path = root.to_path_buf();
    for component in relative.components() {
        path.push(component);
        leases.push(lock_recovery_folder(&path)?);
    }
    Ok(leases)
}

/// `retry_website_assets`; `resume_routes = false` retries assets only
/// (the automatic pass leaves route archives to the manual action).
fn retry_website_assets_with(
    root: &crate::output::SiteFolder,
    client: &cyoa_net::client::FetchClient,
    handle: &tokio::runtime::Handle,
    cancel: &tokio_util::sync::CancellationToken,
    resume_routes: bool,
) -> Result<WebsiteRecoverySummary, String> {
    let root = root.path();
    if !root.is_dir() {
        return Err(format!("Output folder not found: {}", root.display()));
    }
    let base =
        cyoa_storage::archive_checkpoint::py_realpath(root).map_err(|error| error.to_string())?;
    let mut summary = WebsiteRecoverySummary::default();
    if cancel.is_cancelled() {
        summary.cancelled = true;
        return Ok(summary);
    }
    let mut groups = BTreeMap::<PathBuf, Vec<PathBuf>>::new();
    for report in reports(&base) {
        let folder = report.parent().unwrap_or(&base).to_path_buf();
        if !resume_routes && folder != base {
            continue;
        }
        groups.entry(folder).or_default().push(report);
    }
    for (folder, group_reports) in groups {
        if cancel.is_cancelled() {
            summary.cancelled = true;
            return Ok(summary);
        }
        let _lease = match lock_archive_under_root(&base, &folder) {
            Ok(lease) => lease,
            Err(error) => {
                tracing::warn!("Retry Assets skipped {}: {error}", folder.display());
                continue;
            }
        };
        let mut source = String::new();
        let mut urls = BTreeSet::new();
        for text in group_reports.iter().filter_map(|path| read_lossy(path)) {
            let (report_source, failures) = parse_failure_report_text(&text);
            if failures.is_empty() {
                continue;
            }
            if source.is_empty() {
                source = report_source;
            }
            urls.extend(failures);
        }
        if urls.is_empty() {
            continue;
        }
        summary.discovered_assets += urls.len();
        if source.is_empty() {
            source = read_manifest(&folder.join("archive_manifest.json"))
                .and_then(|v| manifest_source(&v).map(str::to_owned))
                .unwrap_or_default();
        }
        if source.is_empty() {
            tracing::warn!(
                "Retry Assets skipped {}: source URL is missing",
                folder.display()
            );
            summary.failed_assets += urls.len();
            continue;
        }
        let base_url = crate::website::js::directory_base_url(&source);
        let mut sink = crate::website::mirror::MirrorSink::new(
            folder.clone(),
            &source,
            &base_url,
            client.clone(),
            handle.clone(),
            cancel.clone(),
            512 << 20,
        );
        sink.no_overwrite = true;
        let mut remaining: Vec<(String, String)> = Vec::new();
        let mut recovered: BTreeSet<String> = BTreeSet::new();
        for url in urls {
            let downloaded = sink.download(&url, "", None);
            if cancel.is_cancelled() {
                summary.cancelled = true;
                return Ok(summary);
            }
            match downloaded {
                Some(_) => {
                    recovered.insert(url);
                }
                None => {
                    let error = sink
                        .failed
                        .iter()
                        .rev()
                        .find(|(u, _)| *u == url)
                        .map_or_else(|| "retry failed".to_owned(), |(_, e)| e.clone());
                    remaining.push((url, error));
                }
            }
        }
        if !recovered.is_empty() {
            sink.localize_existing_text_assets();
        }
        if cancel.is_cancelled() {
            summary.cancelled = true;
            return Ok(summary);
        }
        // A recovered stylesheet (or the localize pass above) can pull in new
        // dependencies that fail (`@import`); keep those retryable.
        let mut seen: BTreeSet<_> = remaining.iter().map(|(url, _)| url.as_str()).collect();
        let new_failures = sink
            .failed
            .iter()
            .filter(|(url, _)| !recovered.contains(url) && seen.insert(url.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        remaining.extend(new_failures);
        summary.failed_assets += remaining.len();
        summary.recovered_assets += recovered.len();
        // A failed automatic retry leaves the original diagnostics intact.
        if !resume_routes && recovered.is_empty() {
            continue;
        }
        for report in &group_reports {
            mark_recovered_backup_urls(report, &recovered);
        }
        if !recovered.is_empty()
            && let Ok(path) = folder.canonicalize()
        {
            summary.recovered_by_folder.insert(path, recovered);
        }
        let failed_log = folder.join("failed_assets.txt");
        if remaining.is_empty() {
            if failed_log.is_file() {
                let _ = fs::remove_file(&failed_log);
            }
        } else {
            let items: Vec<crate::reports::FailedItem<'_>> = remaining
                .iter()
                .map(|(u, e)| crate::reports::FailedItem {
                    url: u,
                    path: "",
                    error: e,
                    kind: "",
                })
                .collect();
            if let Err(e) = crate::reports::write_failed_assets_log(
                &items,
                &folder,
                &source,
                "Asset Download Failures",
            ) {
                tracing::warn!(
                    "Retry Assets could not write failures for {}: {e}",
                    folder.display()
                );
            }
        }
    }
    // Python: continue unresolved route graphs (failed routes, page limit,
    // unfinished checkpoints) after the asset retries.
    if !resume_routes {
        summary.cancelled = cancel.is_cancelled();
        return Ok(summary);
    }
    let max_pages = current_max_pages(&cyoa_storage::settings::default_path());
    let mut route_folders = BTreeMap::new();
    for m in manifests(&base) {
        if let Some(folder) = m.parent() {
            route_folders.insert(folder.to_path_buf(), None);
        }
    }
    for (folder, source) in interrupted(&base) {
        route_folders.insert(folder, Some(source));
    }
    for (folder, checkpoint_source) in route_folders {
        if cancel.is_cancelled() {
            break;
        }
        let _lease = match lock_archive_under_root(&base, &folder) {
            Ok(lease) => lease,
            Err(error) => {
                tracing::warn!("Retry Assets skipped {}: {error}", folder.display());
                continue;
            }
        };
        let manifest = folder.join("archive_manifest.json");
        let Some(start_url) = manifest_needs_routes(&manifest)
            .filter(|s| !s.is_empty())
            .or_else(|| checkpoint_source.filter(|_| !manifest.exists()))
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        match resume_existing_archive_with_max_pages(
            &folder, &start_url, client, handle, cancel, max_pages,
        ) {
            Ok((before, after)) => {
                summary.archives_resumed += 1;
                summary.new_routes += after.saturating_sub(before);
            }
            Err(e) => {
                if !cancel.is_cancelled() {
                    summary.archives_pending += 1;
                }
                tracing::warn!("Retry Assets could not resume {}: {e}", folder.display());
            }
        }
    }
    summary.cancelled = cancel.is_cancelled();
    Ok(summary)
}

fn current_max_pages(settings_path: &Path) -> Option<usize> {
    use serde_json::Value;

    let text = fs::read_to_string(settings_path).ok()?;
    let root: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let settings = root
        .get("settings")
        .and_then(Value::as_object)
        .or_else(|| root.as_object())?;
    settings.get("archive_max_pages")?;
    usize::try_from(crate::icc::ArchivePolicy::from_settings(settings).max_pages).ok()
}

fn remove_local_route_links(
    node: &mut crate::website::html::Element,
    local_page: &url::Url,
    folder: &Path,
) {
    if node.name == "a"
        && (node.attr("data-cyoa-local-route").is_some()
            || node.attr("href").is_some_and(|href| {
                let href = href.trim();
                if href.is_empty()
                    || href.starts_with(['/', '\\', '#', '?'])
                    || url::Url::parse(href).is_ok()
                {
                    return false;
                }
                let Ok(target) = local_page.join(href) else {
                    return false;
                };
                let path = target.path().trim_start_matches('/');
                if !path.starts_with("routes/") {
                    return false;
                }
                // A remote relative link can also resolve under routes/; only a
                // link whose target was actually saved is local.
                percent_encoding::percent_decode_str(path)
                    .decode_utf8()
                    .ok()
                    .and_then(|p| crate::website::mirror::contained_path(folder, &p))
                    .is_some_and(|p| p.is_file() || p.join("index.html").is_file())
            }))
    {
        node.remove_attr("href");
    }
    for child in &mut node.children {
        if let crate::website::html::Node::Element(child) = child {
            remove_local_route_links(child, local_page, folder);
        }
    }
}

/// Python `resume_existing_archive`: continue only the unresolved same-story
/// routes of an archive folder. Existing pages are kept; seeds are missing
/// pages, failed routes, saved pending routes and unarchived links found in
/// the existing pages. Rewrites `archive_manifest.json` and returns
/// (pages before, pages after).
///
/// Deviation: the continuation always uses the route crawler (Smart); a
/// Browser-strategy archive is not re-captured at runtime, and the previous
/// `runtime` section is kept unchanged.
pub fn resume_existing_archive(
    folder: &Path,
    start_url: &str,
    client: &cyoa_net::client::FetchClient,
    handle: &tokio::runtime::Handle,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<(usize, usize), String> {
    let folder = lock_recovery_folder(folder)?;
    let max_pages = current_max_pages(&cyoa_storage::settings::default_path());
    resume_existing_archive_with_max_pages(
        folder.path(),
        start_url,
        client,
        handle,
        cancel,
        max_pages,
    )
}

fn resume_existing_archive_with_max_pages(
    folder: &Path,
    start_url: &str,
    client: &cyoa_net::client::FetchClient,
    handle: &tokio::runtime::Handle,
    cancel: &tokio_util::sync::CancellationToken,
    current_max_pages: Option<usize>,
) -> Result<(usize, usize), String> {
    use crate::website::routes::RouteCrawler;
    use serde_json::{Value, json};
    let manifest_path = folder.join("archive_manifest.json");
    let old = match fs::symlink_metadata(&manifest_path) {
        Ok(_) => match read_manifest(&manifest_path) {
            Some(Value::Object(value)) => value,
            _ => {
                return Err(format!(
                    "Unreadable archive manifest: {}",
                    manifest_path.display()
                ));
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::Map::new(),
        Err(error) => {
            return Err(format!(
                "Could not access {}: {error}",
                manifest_path.display()
            ));
        }
    };
    let policy = old.get("policy").cloned().unwrap_or(Value::Null);
    let max_pages = current_max_pages.unwrap_or_else(|| {
        policy
            .get("max_pages")
            .and_then(Value::as_i64)
            .filter(|n| *n > 0)
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(300)
    });
    let max_depth = usize::try_from(
        policy
            .get("max_depth")
            .and_then(Value::as_i64)
            .filter(|n| *n >= 0)
            .unwrap_or(8),
    )
    .unwrap_or(8);

    let mut existing: Vec<(String, String)> = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    let mut repairs = BTreeMap::new();
    for item in ["pages", "route_repairs"]
        .into_iter()
        .filter_map(|key| old.get(key).and_then(Value::as_array))
        .flatten()
    {
        let (Some(url), Some(local)) = (
            item.get("url").and_then(Value::as_str),
            item.get("local").and_then(Value::as_str),
        ) else {
            continue;
        };
        let Some(path) = crate::website::mirror::contained_path(folder, local) else {
            continue;
        };
        let url = RouteCrawler::canonicalize(url);
        if path.is_file() {
            existing.push((url, local.to_owned()));
        } else {
            pending.push(url.clone());
            repairs.insert(url, local.to_owned());
        }
    }
    if old.is_empty() {
        pending.push(start_url.to_owned());
    }
    for item in old
        .get("route_failures")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(u) = item.get("url").and_then(Value::as_str) {
            pending.push(u.to_owned());
        }
    }
    for u in old
        .get("pending_routes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(u) = u.as_str() {
            pending.push(u.to_owned());
        }
    }
    let link_bases: Vec<(String, String)> = old
        .get("route_link_bases")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| {
                    v.as_str()
                        .map(|b| (RouteCrawler::canonicalize(k), b.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default();

    // Seeds: pending routes plus unarchived links on the existing pages.
    let mut crawler = RouteCrawler::new(start_url);
    for (page, base) in &link_bases {
        crawler.page_link_bases.insert(page.clone(), base.clone());
    }
    let known: std::collections::HashSet<String> =
        existing.iter().map(|(u, _)| u.clone()).collect();
    let local_root = url::Url::parse("https://archive.invalid/").map_err(|e| e.to_string())?;
    let mut seeds: BTreeSet<String> = BTreeSet::new();
    for u in &pending {
        let c = RouteCrawler::canonicalize(u);
        if !c.is_empty() && crawler.is_allowed(&c) && !known.contains(&c) {
            seeds.insert(c);
        }
    }
    for (url, local) in &existing {
        let Some(path) = crate::website::mirror::contained_path(folder, local) else {
            continue;
        };
        let Some(mut doc) =
            read_lossy(&path).and_then(|html| crate::website::html::parse(&html).ok())
        else {
            continue;
        };
        let mut local_page = local_root.clone();
        if let Ok(mut segments) = local_page.path_segments_mut() {
            segments.extend(local.split('/'));
        }
        remove_local_route_links(&mut doc, &local_page, folder);
        let base = crawler
            .page_link_bases
            .get(url)
            .cloned()
            .unwrap_or_else(|| url.clone());
        for link in crawler.links_from(&crate::website::html::serialize(&doc), &base) {
            if !known.contains(&link) {
                seeds.insert(link);
            }
        }
    }
    let before = existing.len();
    let base_url = crate::website::js::directory_base_url(start_url);
    let mut sink = crate::website::mirror::MirrorSink::new(
        folder.to_path_buf(),
        start_url,
        &base_url,
        client.clone(),
        handle.clone(),
        cancel.clone(),
        512 << 20,
    );
    sink.no_overwrite = true;
    let seed_count = seeds.len();
    existing.extend(
        repairs
            .iter()
            .map(|(url, local)| (url.clone(), local.clone())),
    );
    let crawl = sink.crawl_routes_from(
        Some(seeds.into_iter().collect()),
        existing,
        link_bases,
        max_pages,
        max_depth,
    );
    // Assets that failed while crawling the recovered routes must reach
    // failed_assets.txt, or a later Retry Assets never sees them.
    if !sink.failed.is_empty() {
        let items: Vec<crate::reports::FailedItem<'_>> = sink
            .failed
            .iter()
            .map(|(u, e)| crate::reports::FailedItem {
                url: u,
                path: "",
                error: e,
                kind: "",
            })
            .collect();
        if let Err(e) = crate::reports::write_asset_failure_summary(
            &items,
            folder,
            start_url,
            "Asset Download Failures",
        ) {
            tracing::warn!("Archive resume could not record asset failures: {e}");
        }
    }
    let mut manifest = old.clone();
    manifest.insert("format".into(), json!(1));
    manifest.insert("start_url".into(), json!(start_url));
    manifest.insert(
        "pages".into(),
        Value::Array(
            crawl
                .pages
                .iter()
                .map(|(u, l)| json!({"url": u, "local": l}))
                .collect(),
        ),
    );
    manifest.insert(
        "route_failures".into(),
        Value::Array(
            crawl
                .failed
                .iter()
                .map(|(u, e)| json!({"url": u, "error": e}))
                .collect(),
        ),
    );
    let mut bases = serde_json::Map::new();
    for (k, v) in &crawl.link_bases {
        bases.insert(k.clone(), json!(v));
    }
    manifest.insert("route_link_bases".into(), Value::Object(bases));
    // Keep reservations for missing pages that failed again or reached the page cap.
    for (url, _) in &crawl.pages {
        repairs.remove(url);
    }
    if repairs.is_empty() {
        manifest.remove("route_repairs");
    } else {
        manifest.insert(
            "route_repairs".into(),
            Value::Array(
                repairs
                    .into_iter()
                    .map(|(url, local)| json!({"url": url, "local": local}))
                    .collect(),
            ),
        );
    }
    // A cancelled crawl drops its queue: publishing this manifest would turn
    // the unattempted routes into a "successful" resume.
    if cancel.is_cancelled() {
        return Err("Archive resume cancelled".into());
    }
    manifest.insert("pending_routes".into(), json!(crawl.pending));
    manifest.insert("route_limit_reached".into(), json!(crawl.limit_reached));
    manifest.insert(
        "remaining_queued_routes".into(),
        json!(crawl.remaining_queued),
    );
    let text = serde_json::to_string_pretty(&Value::Object(manifest)).map_err(|e| e.to_string())?;
    cyoa_storage::atomic_io::atomic_write_text(&manifest_path, &text).map_err(|e| e.to_string())?;
    tracing::info!(
        "Archive resume: {seed_count} seed(s), {} total page(s), {} failed",
        crawl.pages.len(),
        crawl.failed.len()
    );
    Ok((before, crawl.pages.len()))
}

/// Merge final archive failures, counting one failed URL once across the
/// project, mirror and recovery reports.
pub(crate) fn archive_failures(
    site: &Path,
    mut failed: Vec<crate::pipeline::FailedAsset>,
    mirror_failed: Vec<(String, String)>,
    recovered: &BTreeSet<String>,
) -> Vec<crate::pipeline::FailedAsset> {
    use crate::pipeline::FailedAsset;
    failed.extend(mirror_failed.into_iter().map(|(url, error)| FailedAsset {
        url,
        error,
        path: String::new(),
        kind: "website".into(),
    }));
    for report in reports(site) {
        if let Some(text) = read_lossy(&report) {
            let (_, urls) = parse_failure_report_text(&text);
            failed.extend(urls.into_iter().map(|url| FailedAsset {
                url,
                error: "See archive failure report".into(),
                path: String::new(),
                kind: "website".into(),
            }));
        }
    }
    let mut seen = BTreeSet::new();
    failed.retain(|item| {
        if item.url.is_empty() {
            seen.insert((item.url.clone(), item.path.clone()))
        } else {
            !recovered.contains(&item.url) && seen.insert((item.url.clone(), String::new()))
        }
    });
    failed
}

/// Automatic backup pass (deviation, better than Python, which only offers
/// the manual Retry Assets action): when the finished site folder still lists
/// failed assets, wait a short cool-down (rate limits) and run the Retry
/// Assets recovery once before the output is finalized. Never fails the run.
pub async fn auto_recover_site(
    site: &Path,
    client: &cyoa_net::client::FetchClient,
    cancel: &tokio_util::sync::CancellationToken,
) -> BTreeSet<String> {
    auto_recover_site_guarded(site, client, cancel, None).await
}

pub(crate) async fn auto_recover_site_guarded(
    site: &Path,
    client: &cyoa_net::client::FetchClient,
    cancel: &tokio_util::sync::CancellationToken,
    folder: Option<&crate::output::SiteFolder>,
) -> BTreeSet<String> {
    if cancel.is_cancelled()
        || !["failed_assets.txt", "backup_report.txt"]
            .into_iter()
            .any(|file| {
                read_lossy(&site.join(file))
                    .is_some_and(|text| !parse_failure_report_text(&text).1.is_empty())
            })
    {
        return BTreeSet::new();
    }
    tracing::info!("[Auto recovery] Failed assets found; retrying once after a 10 s cool-down…");
    tokio::select! {
        () = tokio::time::sleep(std::time::Duration::from_secs(10)) => {}
        () = cancel.cancelled() => return BTreeSet::new(),
    }
    let reserved = folder.cloned();
    let (site_b, client, cancel, handle) = (
        site.to_path_buf(),
        client.clone(),
        cancel.clone(),
        tokio::runtime::Handle::current(),
    );
    let outcome = tokio::task::spawn_blocking(move || {
        let reserved = match reserved {
            Some(folder) => folder,
            None => lock_recovery_folder(&site_b)?,
        };
        retry_website_assets_with(&reserved, &client, &handle, &cancel, false)
    })
    .await;
    match outcome {
        Ok(Ok(s)) => {
            tracing::info!(
                "[Auto recovery] {}/{} asset(s) recovered.",
                s.recovered_assets,
                s.discovered_assets
            );
            return s.recovered_by_folder.into_values().flatten().collect();
        }
        Ok(Err(e)) => tracing::warn!("[Auto recovery] skipped: {e}"),
        Err(e) => tracing::warn!("[Auto recovery] worker failed: {e}"),
    }
    BTreeSet::new()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use cyoa_net::client::{ClientConfig, FetchClient};
    use serde_json::json;
    use tokio_util::sync::CancellationToken;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn manual_recovery_waits_for_an_exclusive_archive_folder() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("site");
        let active =
            crate::output::SiteFolder::claim(&root, "https://example.test/", "icc").unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let client = FetchClient::new(ClientConfig::default()).unwrap();
        let cancel = CancellationToken::new();
        let error = retry_website_assets(&root, &client, rt.handle(), &cancel)
            .err()
            .unwrap();
        assert!(error.contains("Another archive operation"));
        drop(active);
        assert!(retry_website_assets(&root, &client, rt.handle(), &cancel).is_ok());
    }

    #[test]
    fn manual_recovery_skips_active_child_archives_and_their_nested_reports() {
        let (rt, server, client) = resume_fixture();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("out");
        let source = format!("{}/story/", server.uri());
        let active =
            crate::output::SiteFolder::claim(&root.join("active"), &source, "icc").unwrap();
        let nested = active.path().join("nested");
        let idle = root.join("idle");
        fs::create_dir(&nested).unwrap();
        fs::create_dir(&idle).unwrap();
        let active_report = format!("Source    : {source}\n  URL  : {source}active.png\n");
        fs::write(nested.join("failed_assets.txt"), &active_report).unwrap();
        fs::write(
            idle.join("failed_assets.txt"),
            format!("Source    : {source}\n  URL  : {source}idle.png\n"),
        )
        .unwrap();
        let manifest =
            json!({"start_url":source,"route_failures":[{"url":format!("{source}chapter")}]});
        fs::write(
            active.path().join("archive_manifest.json"),
            manifest.to_string(),
        )
        .unwrap();
        rt.block_on(async {
            for route in ["/story/active.png", "/story/chapter"] {
                Mock::given(path(route))
                    .respond_with(ResponseTemplate::new(500))
                    .expect(0)
                    .mount(&server)
                    .await;
            }
            Mock::given(path("/story/idle.png"))
                .respond_with(ResponseTemplate::new(200).set_body_raw(b"PNG", "image/png"))
                .expect(1)
                .mount(&server)
                .await;
        });
        let summary =
            retry_website_assets(&root, &client, rt.handle(), &CancellationToken::new()).unwrap();
        assert_eq!(
            summary.recovered_assets,
            1,
            "{summary:?}; report={:?}",
            fs::read_to_string(idle.join("failed_assets.txt"))
        );
        assert_eq!(summary.archives_resumed, 0);
        assert_eq!(
            fs::read_to_string(nested.join("failed_assets.txt")).unwrap(),
            active_report
        );
        assert_eq!(
            fs::read_to_string(active.path().join("archive_manifest.json")).unwrap(),
            manifest.to_string()
        );
        assert!(!idle.join("failed_assets.txt").exists());
        rt.block_on(server.verify());
    }

    #[test]
    fn cancelled_recovery_preserves_original_failure_reports() {
        let (rt, server, client) = resume_fixture();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("site");
        let source = format!("{}/story/", server.uri());
        fs::create_dir(&root).unwrap();
        let original = format!(
            "Source    : {source}\n  URL  : {source}first.png\n  Err  : HTTP 503\n  URL  : {source}second.png\n  Err  : HTTP 403\n"
        );
        fs::write(root.join("failed_assets.txt"), &original).unwrap();
        let cancel = CancellationToken::new();
        let cancel_in_request = cancel.clone();
        rt.block_on(async {
            Mock::given(path("/story/first.png"))
                .respond_with(move |_: &wiremock::Request| {
                    cancel_in_request.cancel();
                    ResponseTemplate::new(200).set_body_raw(b"PNG", "image/png")
                })
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(path("/story/second.png"))
                .respond_with(ResponseTemplate::new(404))
                .expect(0)
                .mount(&server)
                .await;
        });
        let summary = retry_website_assets(&root, &client, rt.handle(), &cancel).unwrap();
        assert!(
            summary.cancelled,
            "{summary:?}; report={:?}",
            fs::read_to_string(root.join("failed_assets.txt"))
        );
        assert_eq!(
            fs::read_to_string(root.join("failed_assets.txt")).unwrap(),
            original
        );
        rt.block_on(server.verify());
    }

    #[test]
    fn unsuccessful_automatic_recovery_does_not_create_or_rewrite_reports() {
        let (rt, server, client) = resume_fixture();
        let temp = tempfile::tempdir().unwrap();
        let source = format!("{}/story/", server.uri());
        let folder =
            crate::output::SiteFolder::claim(&temp.path().join("site"), &source, "pure").unwrap();
        let backup = folder.path().join("backup_report.txt");
        let original = format!("Start URL : {source}\r\n✗ {source}gone.png (HTTP 403)\r\n");
        fs::write(&backup, &original).unwrap();
        rt.block_on(
            Mock::given(path("/story/gone.png"))
                .respond_with(ResponseTemplate::new(404))
                .expect(1)
                .mount(&server),
        );
        let summary = retry_website_assets_with(
            &folder,
            &client,
            rt.handle(),
            &CancellationToken::new(),
            false,
        )
        .unwrap();
        assert_eq!(
            (
                summary.discovered_assets,
                summary.recovered_assets,
                summary.failed_assets
            ),
            (1, 0, 1)
        );
        assert_eq!(fs::read_to_string(backup).unwrap(), original);
        assert!(!folder.path().join("failed_assets.txt").exists());
    }

    fn resume_fixture() -> (tokio::runtime::Runtime, MockServer, FetchClient) {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let server = rt.block_on(MockServer::start());
        let client = FetchClient::new(ClientConfig {
            policy: cyoa_net::policy::DestinationPolicy {
                origin: None,
                allow_internal: true,
            },
            proxy: cyoa_net::proxy::ProxyConfig::disabled(),
            ..Default::default()
        })
        .unwrap();
        (rt, server, client)
    }

    #[test]
    fn partial_archive_counts_unique_remaining_failures() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("failed_assets.txt"),
            "  URL  : https://example.test/still-missing.png\n  URL  : https://example.test/deep.css\n"
        ).unwrap();
        let failed = archive_failures(
            folder.path(),
            Vec::new(),
            vec![
                (
                    "https://example.test/still-missing.png".into(),
                    "HTTP 404".into(),
                ),
                (
                    "https://example.test/recovered.png".into(),
                    "HTTP 404".into(),
                ),
            ],
            &BTreeSet::from(["https://example.test/recovered.png".into()]),
        );
        assert_eq!(failed.len(), 2);
        assert_eq!(failed[0].error, "HTTP 404");
    }

    #[test]
    fn resume_leaves_a_corrupt_manifest_and_existing_pages_intact() {
        let (rt, server, client) = resume_fixture();
        let folder = tempfile::tempdir().unwrap();
        let manifest = folder.path().join("archive_manifest.json");
        let page = folder.path().join("index.html");
        fs::write(&page, b"saved page").unwrap();
        for corrupt in [b"{truncated".as_slice(), b"{\"title\":\"\xff\"}"] {
            fs::write(&manifest, corrupt).unwrap();
            let error = resume_existing_archive(
                folder.path(),
                &server.uri(),
                &client,
                rt.handle(),
                &tokio_util::sync::CancellationToken::new(),
            )
            .unwrap_err();
            assert!(error.contains("Unreadable archive manifest"), "{error}");
            assert_eq!(fs::read(&manifest).unwrap(), corrupt);
        }
        assert_eq!(fs::read(&page).unwrap(), b"saved page");
        assert!(rt.block_on(server.received_requests()).unwrap().is_empty());
    }

    #[test]
    fn resume_uses_current_page_cap_over_saved_cap() {
        let (rt, server, client) = resume_fixture();
        rt.block_on(
            Mock::given(method("GET"))
                .and(path("/story/ch2"))
                .respond_with(ResponseTemplate::new(200).set_body_raw("chapter two", "text/html"))
                .mount(&server),
        );
        let start = format!("{}/story/", server.uri());
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("index.html"), "<p>chapter one</p>").unwrap();
        fs::write(
            folder.path().join("archive_manifest.json"),
            json!({
                "policy": {"max_pages": 1},
                "pages": [{"url": start, "local": "index.html"}],
                "pending_routes": [format!("{start}ch2")],
                "route_limit_reached": true,
            })
            .to_string(),
        )
        .unwrap();
        let settings = folder.path().join("settings.json");
        fs::write(&settings, r#"{"archive_max_pages":10}"#).unwrap();

        let counts = resume_existing_archive_with_max_pages(
            folder.path(),
            &start,
            &client,
            rt.handle(),
            &CancellationToken::new(),
            current_max_pages(&settings),
        )
        .unwrap();

        assert_eq!(counts, (1, 2));
    }

    #[test]
    fn resume_restores_colliding_missing_routes_to_recorded_paths() {
        let (rt, server, client) = resume_fixture();
        for (url, body) in [("/story/a_b/", "single"), ("/story/a__b/", "double")] {
            rt.block_on(
                Mock::given(method("GET"))
                    .and(path(url))
                    .respond_with(ResponseTemplate::new(200).set_body_raw(body, "text/html"))
                    .mount(&server),
            );
        }
        let start = format!("{}/story/", server.uri());
        let folder = tempfile::tempdir().unwrap();
        let single_url = format!("{start}a_b/");
        let double_url = format!("{start}a__b/");
        let mut crawler = crate::website::routes::RouteCrawler::new(&start);
        let single = crawler.route_local_path(&single_url);
        let double = crawler.route_local_path(&double_url);
        fs::write(
            folder.path().join("archive_manifest.json"),
            json!({"pages": [
                {"url": single_url, "local": single},
                {"url": double_url, "local": double},
            ]})
            .to_string(),
        )
        .unwrap();

        for (cap, counts) in [(1, (0, 1)), (2, (1, 2))] {
            assert_eq!(
                resume_existing_archive_with_max_pages(
                    folder.path(),
                    &start,
                    &client,
                    rt.handle(),
                    &CancellationToken::new(),
                    Some(cap),
                )
                .unwrap(),
                counts
            );
        }

        assert!(
            fs::read_to_string(folder.path().join(single))
                .unwrap()
                .contains("single")
        );
        assert!(
            fs::read_to_string(folder.path().join(double))
                .unwrap()
                .contains("double")
        );
    }

    #[test]
    fn resume_skips_links_into_local_routes_tree() {
        let (rt, server, client) = resume_fixture();
        rt.block_on(
            Mock::given(method("GET"))
                .and(path("/story/ch2/next"))
                .respond_with(ResponseTemplate::new(200).set_body_raw("next chapter", "text/html"))
                .mount(&server),
        );
        let start = format!("{}/story/", server.uri());
        let folder = tempfile::tempdir().unwrap();
        fs::write(
            folder.path().join("index.html"),
            r#"<a href="routes/ch2/index.html">chapter two</a>"#,
        )
        .unwrap();
        fs::create_dir_all(folder.path().join("routes/ch2")).unwrap();
        fs::write(
            folder.path().join("routes/ch2/index.html"),
            r##"<a href="index.html#chapter">local chapter</a><a href="next">next chapter</a>"##,
        )
        .unwrap();
        fs::write(
            folder.path().join("archive_manifest.json"),
            json!({"pages": [
                {"url": start, "local": "index.html"},
                {"url": format!("{start}ch2/"), "local": "routes/ch2/index.html"},
            ]})
            .to_string(),
        )
        .unwrap();

        resume_existing_archive_with_max_pages(
            folder.path(),
            &start,
            &client,
            rt.handle(),
            &CancellationToken::new(),
            None,
        )
        .unwrap();

        let requests = rt.block_on(server.received_requests()).unwrap();
        let paths: Vec<_> = requests.iter().map(|request| request.url.path()).collect();
        assert_eq!(paths, ["/story/ch2/next"]);
    }

    #[test]
    fn parse_and_mark_follow_python_rules() {
        let text = "Asset Download Failures\r\nSource    : https://site.example/cyoa/\n\n[1] image\n  URL  : https://site.example/a.png\n  Err  : HTTP 404\n✗ https://site.example/b.css (HTTP 500)\nnote https://not-a-failure.example/\n  URL  : https://site.example/a.png\n";
        let (source, urls) = parse_failure_report_text(text);
        assert_eq!(source, "https://site.example/cyoa/");
        assert_eq!(
            urls,
            vec!["https://site.example/a.png", "https://site.example/b.css"]
        );
        let rec: BTreeSet<String> = ["https://site.example/a.png".to_owned()].into();
        let (new, n) = mark_recovered_text(text, &rec).unwrap();
        assert_eq!(n, 2);
        assert!(new.contains("  Recovered URL : https://site.example/a.png"));
        assert!(new.contains("✗ https://site.example/b.css"));
        assert_eq!(
            parse_failure_report_text(&new).1,
            vec!["https://site.example/b.css"]
        );
        assert!(mark_recovered_text("nothing\n", &rec).is_none());
    }
}
