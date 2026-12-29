//! Package manifest writing and output verification.
//!
//! Malformed project JSON diagnostics can differ from Python's json module;
//! serde_json supplies the parse text in this port.
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    io::Read,
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub const MANIFEST_NAME: &str = "cyoa_manifest.json";
const REPORTS: &[&str] = &[
    "backup_report.txt",
    "failed_assets.txt",
    "failed_images.txt",
    "failed_urls.txt",
    "skipped_youtube_audio.txt",
];

fn digest(path: &Path) -> Option<(String, u64)> {
    if !regular_file(path) {
        return None;
    }
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Sha256::new();
    let mut b = vec![0; 1 << 20];
    let mut length = 0u64;
    loop {
        let n = f.read(&mut b).ok()?;
        if n == 0 {
            break;
        }
        h.update(&b[..n]);
        length = length.checked_add(n as u64)?;
    }
    let mut hex = String::with_capacity(64);
    for byte in h.finalize() {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    Some((hex, length))
}
fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .into_owned()
}
fn rel_manifest(root: &Path, p: &Path) -> String {
    rel(root, p).replace('\\', "/")
}

fn portable_path(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    // On Unix, a literal backslash can be part of a component. Treating it
    // as a separator would merge two unrelated files into one manifest key.
    if !relative
        .components()
        .all(|part| part.as_os_str().to_str().is_some_and(|s| !s.contains('\\')))
    {
        return false;
    }
    cyoa_core::paths::safe_archive_rel_path(&rel_manifest(root, path), false).is_ok()
}
fn is_link(p: &Path) -> bool {
    cyoa_core::paths::is_link_or_junction(p)
}
fn regular_file(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file()) && !is_link(p)
}
fn contained(root: &Path, p: &Path) -> bool {
    root.canonicalize()
        .ok()
        .zip(p.canonicalize().ok())
        .is_some_and(|(a, b)| b.starts_with(a))
}
fn walk(root: &Path) -> (Vec<PathBuf>, Vec<String>) {
    let mut todo = vec![root.to_path_buf()];
    let mut files = Vec::new();
    let mut issues = Vec::new();
    while let Some(d) = todo.pop() {
        // An unreadable directory or entry must not let an incomplete scan pass.
        let Ok(rd) = std::fs::read_dir(&d) else {
            issues.push(format!(
                "unreadable directory in package: {}",
                rel(root, &d)
            ));
            continue;
        };
        let mut es = Vec::new();
        for e in rd {
            match e {
                Ok(e) => es.push(e),
                Err(_) => {
                    issues.push(format!("unreadable entry in package: {}", rel(root, &d)));
                }
            }
        }
        es.sort_by_key(|e| e.file_name());
        let mut dirs = Vec::new();
        for e in es {
            let p = e.path();
            let Ok(ft) = e.file_type() else {
                issues.push(format!("unreadable entry in package: {}", rel(root, &p)));
                continue;
            };
            if ft.is_dir() {
                if is_link(&p) || !contained(root, &p) {
                    issues.push(format!(
                        "linked/outside directory in package: {}",
                        rel(root, &p)
                    ));
                } else if !crate::output::is_site_lock_directory(&p) {
                    dirs.push(p)
                }
            } else if is_link(&p) || !contained(root, &p) {
                issues.push(format!("linked/outside file in package: {}", rel(root, &p)));
            } else if ft.is_file() && portable_path(root, &p) {
                files.push(p);
            } else if ft.is_file() {
                issues.push(format!("non-portable path in package: {}", rel(root, &p)));
            } else {
                issues.push(format!("non-regular entry in package: {}", rel(root, &p)));
            }
        }
        dirs.reverse();
        todo.extend(dirs);
    }
    (files, issues)
}
fn sorted(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut e: Vec<_> = m.iter().collect();
            e.sort_by(|a, b| a.0.cmp(b.0));
            let mut n = Map::new();
            for (k, v) in e {
                n.insert(k.clone(), sorted(v));
            }
            Value::Object(n)
        }
        Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
        _ => v.clone(),
    }
}
fn python_repr(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "None".into(),
        Some(Value::Bool(true)) => "True".into(),
        Some(Value::Bool(false)) => "False".into(),
        Some(Value::String(s)) => format!("'{s}'"),
        Some(v) => v.to_string(),
    }
}
fn created() -> String {
    use time::format_description::well_known::Rfc3339;
    time::OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_default()
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches('Z')
        .to_owned()
        + "Z"
}

/// Write a checksum manifest for an existing output folder.
pub fn write_package_manifest(folder: &Path) -> (bool, String) {
    if folder.as_os_str().is_empty() || !folder.is_dir() {
        return (
            false,
            format!("FAIL  folder does not exist: {}", folder.to_string_lossy()),
        );
    }
    let root = folder
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf());
    if crate::output::is_incomplete(&root) {
        return (
            false,
            "FAIL  download did not finish; manifest was not written".into(),
        );
    }
    let mp = root.join(MANIFEST_NAME);
    let (files, issues) = walk(&root);
    if let Some(issue) = issues.first() {
        return (false, format!("FAIL  {issue}; manifest was not written"));
    }
    let mut entries = BTreeMap::new();
    let mut skipped = 0;
    for p in files {
        if p == mp {
            continue;
        }
        let Some((hash, size)) = digest(&p) else {
            skipped += 1;
            continue;
        };
        entries.insert(
            rel_manifest(&root, &p),
            serde_json::json!({"sha256":hash,"size":size}),
        );
    }
    if skipped > 0 {
        return (
            false,
            format!("FAIL  {skipped} unreadable file(s); manifest was not written"),
        );
    }
    let obj = serde_json::json!({"manifest_version":1,"app_version":cyoa_core::app_version(),"created_utc":created(),"file_count":entries.len(),"files":entries});
    let text = serde_json::to_string_pretty(&sorted(&obj)).unwrap_or_default();
    if let Err(e) = cyoa_storage::atomic_io::atomic_write_text(&mp, &text) {
        return (false, format!("FAIL  could not write manifest: {e}"));
    }
    (
        true,
        format!(
            "OK  wrote {MANIFEST_NAME} with {} file checksum(s)",
            entries.len()
        ),
    )
}
fn load_manifest(root: &Path) -> Option<Value> {
    let path = root.join(MANIFEST_NAME);
    if !regular_file(&path) {
        return None;
    }
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    if v.is_object() && v["files"].is_object() {
        Some(v)
    } else {
        None
    }
}
fn failure_count(s: &str) -> usize {
    let total = regex::Regex::new(r"(?im)^\s*Total\s*:\s*(\d+)\s*$")
        .ok()
        .and_then(|r| r.captures(s))
        .and_then(|c| c[1].parse().ok());
    if let Some(n) = total {
        return n;
    }
    let mut urls = HashSet::new();
    if let Ok(re) = regex::Regex::new(r"(?im)^\s*(https?://\S+)") {
        for c in re.captures_iter(s) {
            urls.insert(c[1].trim_end_matches(['.', ',', ')', ';']).to_owned());
        }
    }
    if !urls.is_empty() {
        return urls.len();
    }
    s.lines()
        .filter(|l| {
            let l = l.trim();
            l.starts_with('✗') || l.starts_with("FAILED ")
        })
        .count()
}
fn optional_icon(s: &str) -> bool {
    let r = s.rsplit_once(" → ").map_or(s, |x| x.1).trim();
    let b = r
        .split(['?', '#'])
        .next()
        .unwrap_or(r)
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_lowercase();
    b.ends_with(".ico")
        || ["favicon.", "apple-touch-icon.", "mask-icon."]
            .iter()
            .any(|x| b.starts_with(x))
}
fn valid_asset_ref(s: &str) -> bool {
    static ASSET_REF: LazyLock<Option<regex::Regex>> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\.(?:png|jpe?g|gif|webp|avif|svg|bmp|ico|tiff?|mp3|ogg|wav|m4a|aac|opus|flac|mp4|webm|woff2?|ttf|otf|eot)(?:[?#].*)?$").ok()
    });
    ASSET_REF.as_ref().is_some_and(|r| r.is_match(s))
}
fn string_values(v: &Value) -> Vec<&str> {
    let mut out = Vec::new();
    let mut stack = vec![v];
    while let Some(x) = stack.pop() {
        match x {
            Value::Object(m) => stack.extend(m.values()),
            Value::Array(a) => stack.extend(a),
            Value::String(s) => out.push(s.as_str()),
            _ => (),
        }
    }
    out
}
fn cap(issues: &mut Vec<String>, items: &[String], prefix: &str, tail: &str) {
    for x in items.iter().take(25) {
        issues.push(format!("{prefix}{x}"))
    }
    if items.len() > 25 {
        issues.push(format!("... and {} {tail}", items.len() - 25))
    }
}

/// Verify an output package. The folder is printed exactly as supplied.
pub fn verify_output_package(folder: &Path) -> (bool, String) {
    let mut issues = Vec::new();
    let mut notes = Vec::new();
    let mut lines = vec![
        format!(
            "CYOA Downloader v{} package verification",
            cyoa_core::app_version()
        ),
        "=".repeat(56),
        format!("Folder: {}", folder.to_string_lossy()),
    ];
    if folder.as_os_str().is_empty() || !folder.is_dir() {
        lines.extend([
            String::new(),
            "FAIL  folder does not exist or is not a directory".into(),
        ]);
        return (false, lines.join("\n"));
    }
    let root = folder
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf());
    let (all, mut link_issues) = walk(&root);
    issues.append(&mut link_issues);
    if all.is_empty() {
        lines.extend([String::new(), "FAIL  folder is empty".into()]);
        return (false, lines.join("\n"));
    }
    // Logs and reports alone are not a package (e.g. a failed run).
    let package_file = all.iter().any(|p| {
        let name = p
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        !REPORTS.contains(&name.as_str())
            && name != "cyoa_downloader.log"
            && name != "backup_report.json"
            // A checksum sidecar alone (manifest of an empty folder) is
            // not content either.
            && name != MANIFEST_NAME.to_lowercase()
    });
    if !package_file {
        lines.extend([
            String::new(),
            "FAIL  no CYOA files found (only logs and reports)".into(),
        ]);
        return (false, lines.join("\n"));
    }
    let zeros: Vec<_> = all
        .iter()
        .filter(|p| {
            !REPORTS.contains(&p.file_name().unwrap_or_default().to_string_lossy().as_ref())
        })
        .filter_map(|p| {
            std::fs::metadata(p)
                .ok()
                .filter(|m| m.len() == 0)
                .map(|_| rel(&root, p))
        })
        .collect();
    cap(
        &mut issues,
        &zeros,
        "zero-byte asset: ",
        "more zero-byte files",
    );
    if crate::output::is_incomplete(&root) {
        issues
            .push("download did not finish (interrupted); download it again to complete it".into());
    }
    let mut project = None;
    let pj = root.join("project.json");
    // A linked project.json was already flagged by the walk: never read it.
    if pj.is_file() && !is_link(&pj) && contained(&root, &pj) {
        match std::fs::read_to_string(&pj).ok().and_then(|s| {
            serde_json::from_str::<Value>(s.strip_prefix('\u{feff}').unwrap_or(&s)).ok()
        }) {
            Some(v) => {
                if v.is_object() && cyoa_parse::project::looks_like_project_object(&v) {
                    lines.push("OK    project.json parses + looks like a project".into())
                } else if v.is_object() {
                    notes.push("project.json parses but lacks typical project keys".into())
                } else {
                    issues.push("project.json is valid JSON but not an object".into())
                }
                project = Some(v);
            }
            None => issues.push("project.json failed to parse: expected valid UTF-8 JSON".into()),
        }
    } else {
        notes.push("no project.json at root (expected for pure-website modes)".into())
    }
    let mp = root.join(MANIFEST_NAME);
    if let Some(m) = load_manifest(&root) {
        let Some(recorded) = m["files"].as_object() else {
            return (
                false,
                format!("invalid or unreadable {MANIFEST_NAME} sidecar"),
            );
        };
        let present: HashSet<_> = all
            .iter()
            .filter(|p| **p != mp)
            .map(|p| rel_manifest(&root, p))
            .collect();
        let mut errors = 0;
        let mut safe = BTreeMap::<String, &Value>::new();
        if m.get("manifest_version") != Some(&Value::from(1)) {
            issues.push("unsupported or missing manifest_version".into());
            errors += 1
        }
        let fc = m.get("file_count");
        if !fc.is_some_and(Value::is_u64)
            || fc.and_then(Value::as_u64) != Some(recorded.len() as u64)
        {
            issues.push(format!(
                "manifest file_count mismatch: declared {}, actual {}",
                python_repr(fc),
                recorded.len()
            ));
            errors += 1
        }
        for (raw, e) in recorded {
            match cyoa_core::paths::safe_archive_rel_path(raw, false) {
                Err(_) => {
                    issues.push(format!("unsafe path in manifest: {raw}"));
                    errors += 1
                }
                Ok(p) if p != raw.replace('\\', "/") => {
                    issues.push(format!("non-canonical path in manifest: {raw}"));
                    errors += 1
                }
                Ok(p) => {
                    if safe.insert(p, e).is_some() {
                        issues.push(format!("duplicate file path in manifest: {raw}"));
                        errors += 1;
                    }
                }
            }
        }
        let keys: HashSet<_> = safe.keys().cloned().collect();
        let mut missing: Vec<_> = keys.difference(&present).cloned().collect();
        missing.sort();
        let mut extra: Vec<_> = present.difference(&keys).cloned().collect();
        extra.sort();
        let mut corrupt = Vec::new();
        let mut sizes = Vec::new();
        let mut common: Vec<_> = keys.intersection(&present).cloned().collect();
        common.sort();
        for p in common {
            let e = safe[&p];
            if !e.is_object() {
                issues.push(format!("invalid manifest entry (expected object): {p}"));
                errors += 1;
                continue;
            }
            let want = e["sha256"].as_str();
            if !want.is_some_and(|s| {
                regex::Regex::new(r"^[0-9a-fA-F]{64}$").is_ok_and(|r| r.is_match(s))
            }) {
                issues.push(format!("invalid manifest checksum: {p}"));
                errors += 1;
                continue;
            }
            let size = e.get("size");
            if !size.is_some_and(Value::is_u64) {
                issues.push(format!("invalid manifest size: {p}"));
                errors += 1;
                continue;
            }
            let path = root.join(p.replace('/', std::path::MAIN_SEPARATOR_STR));
            let Some((got, actual_size)) = digest(&path) else {
                issues.push(format!("unreadable checksummed file: {p}"));
                errors += 1;
                continue;
            };
            if want.is_some_and(|w| !w.eq_ignore_ascii_case(&got)) {
                corrupt.push(p.clone());
            }
            if size.and_then(Value::as_u64) != Some(actual_size) {
                sizes.push(p)
            }
        }
        let count = m.get("file_count").map_or_else(
            || recorded.len().to_string(),
            |v| match v {
                Value::String(s) => s.clone(),
                Value::Bool(_) => python_repr(Some(v)),
                _ => v.to_string(),
            },
        );
        let created = match m.get("created_utc") {
            None => "?".to_owned(),
            Some(Value::String(s)) => s.clone(),
            Some(v) => python_repr(Some(v)),
        };
        lines.push(format!(
            "OK    manifest found ({count} recorded checksum(s), created {created})"
        ));
        cap(
            &mut issues,
            &corrupt,
            "checksum mismatch (corrupt/modified): ",
            "more checksum mismatch(es)",
        );
        cap(
            &mut issues,
            &sizes,
            "size mismatch (corrupt/modified): ",
            "more size mismatch(es)",
        );
        cap(
            &mut issues,
            &missing,
            "file in manifest but missing on disk: ",
            "more missing",
        );
        if !extra.is_empty() {
            notes.push(format!(
                "{} file(s) on disk not in manifest (added after manifest was written)",
                extra.len()
            ))
        }
        if corrupt.is_empty() && sizes.is_empty() && missing.is_empty() && errors == 0 {
            lines.push(format!(
                "OK    all {} checksummed file(s) intact",
                keys.intersection(&present).count()
            ))
        }
    } else if mp.is_file() {
        issues.push(format!("invalid or unreadable {MANIFEST_NAME} sidecar"))
    } else {
        notes.push(format!(
            "no {MANIFEST_NAME} sidecar — run with --write-manifest to enable checksum verification"
        ))
    }
    let (mut exact, mut bases, mut folded, mut folded_bases) = (
        HashSet::new(),
        HashSet::new(),
        HashSet::new(),
        HashSet::new(),
    );
    for p in &all {
        let r = rel_manifest(&root, p);
        let b = r.rsplit('/').next().unwrap_or(&r);
        exact.insert(r.clone());
        bases.insert(b.to_owned());
        folded.insert(r.to_lowercase());
        folded_bases.insert(b.to_lowercase());
    }
    let mut missing_refs = Vec::<(String, String)>::new();
    let mut missing_seen = HashSet::new();
    let mut checked = 0;
    if let Some(v) = project {
        for r in string_values(&v) {
            let r = r.trim();
            if ["http:", "https:", "data:", "//"].iter().any(|p| {
                r.get(..p.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(p))
            }) || !valid_asset_ref(r)
            {
                continue;
            }
            checked += 1;
            let mut raw = r.split(['?', '#']).next().unwrap_or("").replace('\\', "/");
            while raw.starts_with("./") {
                raw.drain(..2);
            }
            let n = match cyoa_core::paths::safe_archive_rel_path(&raw, true) {
                Ok(n) => n,
                Err(_) => {
                    issues.push(format!(
                        "unsafe local asset reference: {r}  (referenced by project.json)"
                    ));
                    continue;
                }
            };
            if !exact.contains(&n) && !(!n.contains('/') && bases.contains(&n)) {
                if folded.contains(&n.to_lowercase())
                    || (!n.contains('/') && folded_bases.contains(&n.to_lowercase()))
                {
                    issues.push(format!(
                        "asset reference case mismatch: {r}  (referenced by project.json)"
                    ))
                } else if missing_seen.insert(r.to_owned()) {
                    missing_refs.push((r.to_owned(), "project.json".into()))
                }
            }
        }
    }
    let integrity = crate::website::integrity::validate_integrity(&root);
    checked += integrity.ok.len() + integrity.missing.len() + integrity.external.len();
    for label in integrity.missing {
        let (src, r) = label
            .split_once(" → ")
            .map_or(("website files", label.as_str()), |(a, b)| (a, b));
        if missing_seen.insert(r.to_owned()) {
            missing_refs.push((r.into(), src.into()))
        }
    }
    let gone = gone_at_source(&root);
    for label in integrity.external {
        let url = label.split_once(" → ").map_or(label.as_str(), |(_, u)| u);
        if gone.iter().any(|g| g == url) {
            notes.push(format!("gone from the source server (HTTP 404): {label}"))
        } else if optional_icon(&label) {
            notes.push(format!("optional external icon remains: {label}"))
        } else if crate::website::page::is_archive_noise_url(url) {
            // Analytics never run offline and are skipped on purpose.
            notes.push(format!("analytics script left online-only: {label}"))
        } else {
            issues.push(format!("external dependency remains: {label}"))
        }
    }
    // A missing site favicon only costs the tab icon; a file the source
    // server itself answers 404 for cannot be bundled by any download.
    missing_refs.retain(|(r, s)| {
        let clean = r.trim_start_matches(['.', '/']);
        let icon = clean
            .rsplit('/')
            .next()
            .is_some_and(|n| n.eq_ignore_ascii_case("favicon.ico"));
        if icon {
            notes.push(format!(
                "site favicon not bundled: {r}  (referenced by {s})"
            ));
            return false;
        }
        // The reference resolved against its page's folder, so a 404 for
        // `chapter-a/cover.webp` cannot excuse `cover.webp` in chapter B.
        let full = package_join(s, r);
        let lost = !full.is_empty()
            && gone.iter().any(|g| {
                let g = g.split(['?', '#']).next().unwrap_or(g).replace('\\', "/");
                g.trim_start_matches(['.', '/']) == full || g.ends_with(&format!("/{full}"))
            });
        if lost {
            notes.push(format!(
                "gone from the source server (HTTP 404): {r}  (referenced by {s})"
            ));
        }
        !lost
    });
    if missing_refs.is_empty() {
        lines.push(format!(
            "OK    all {checked} local asset reference(s) resolve"
        ))
    } else {
        for (r, s) in missing_refs.iter().take(25) {
            issues.push(format!("missing asset: {r}  (referenced by {s})"))
        }
        if missing_refs.len() > 25 {
            issues.push(format!(
                "... and {} more missing asset(s)",
                missing_refs.len() - 25
            ))
        }
    }
    for name in ["failed_assets.txt", "failed_images.txt", "failed_urls.txt"] {
        if let Ok(bytes) = std::fs::read(root.join(name)) {
            let s = String::from_utf8_lossy(&bytes).replace('�', "");
            let n = failure_count(&s);
            if n > 0 {
                notes.push(format!(
                    "{name} lists {n} prior failure(s) from the original download"
                ))
            }
        }
    }
    lines.push(format!(
        "Files scanned: {} | asset references checked: {checked}",
        all.len()
    ));
    lines.push("-".repeat(56));
    if !issues.is_empty() {
        lines.push(format!("ISSUES ({}):", issues.len()));
        lines.extend(issues.iter().map(|x| format!("  ✗ {x}")))
    }
    if !notes.is_empty() {
        lines.push(format!("NOTES ({}):", notes.len()));
        lines.extend(notes.iter().map(|x| format!("  • {x}")))
    }
    let ok = issues.is_empty();
    lines.push("-".repeat(56));
    lines.push(if ok {
        "Result: PASS — package looks intact".into()
    } else {
        format!("Result: FAIL — {} blocking issue(s)", issues.len())
    });
    (ok, lines.join("\n"))
}

/// URLs and paths the download reports recorded as HTTP 404/410.
/// `rel` (as written in `source`) as a package path: `a/b.html` + `../c.png`
/// is `c.png`. Empty when it climbs out of the package.
fn package_join(source: &str, rel: &str) -> String {
    let rel = rel
        .split(['?', '#'])
        .next()
        .unwrap_or(rel)
        .replace('\\', "/");
    if rel.starts_with('/') {
        return join_parts("", &rel);
    }
    let src = source.replace('\\', "/");
    let dir = src.rsplit_once('/').map_or("", |(d, _)| d);
    join_parts(dir, &rel)
}

fn join_parts(dir: &str, rel: &str) -> String {
    let mut out: Vec<&str> = dir
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if out.pop().is_none() {
                    return String::new();
                }
            }
            p => out.push(p),
        }
    }
    out.join("/")
}

/// A report file inside the package: a regular file (not a link), read up
/// to a bound.
fn read_report(root: &Path, name: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    let p = root.join(name);
    if !regular_file(&p) {
        return None;
    }
    let mut buf = Vec::new();
    std::fs::File::open(&p)
        .ok()?
        .take(16 * 1024 * 1024)
        .read_to_end(&mut buf)
        .ok()?;
    Some(buf)
}

/// `Err  : HTTP 404` (exactly that status, not a 404 inside a file name).
fn gone_status(err: &str) -> bool {
    let code = err.trim().strip_prefix("HTTP ").unwrap_or("");
    let code: String = code.chars().take_while(char::is_ascii_digit).collect();
    code == "404" || code == "410"
}

fn gone_at_source(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(b) = read_report(root, "failed_assets.txt") {
        let text = String::from_utf8_lossy(&b);
        let (mut path, mut url) = (String::new(), String::new());
        for line in text.lines() {
            let t = line.trim();
            if let Some(v) = t.strip_prefix("Path :") {
                path = v.trim().to_owned();
            } else if let Some(v) = t.strip_prefix("URL  :") {
                url = v.trim().to_owned();
            } else if let Some(v) = t.strip_prefix("Err  :")
                && gone_status(v)
            {
                out.push(std::mem::take(&mut url));
                out.push(std::mem::take(&mut path));
            }
        }
    }
    if let Some(b) = read_report(root, "backup_report.txt") {
        for line in String::from_utf8_lossy(&b).lines() {
            if let Some(rest) = line.trim().strip_prefix("✗ ")
                && (rest.contains("(HTTP 404") || rest.contains("(HTTP 410"))
                && let Some(u) = rest.split_whitespace().next()
            {
                out.push(u.to_owned());
            }
        }
    }
    out.retain(|x| !x.is_empty());
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::chunks_exact_to_as_chunks)]
mod tests {
    #[test]
    fn verification_accepts_a_project_with_a_utf8_bom() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("project.json"),
            "\u{feff}{\"rows\":[],\"styling\":{},\"pointTypes\":[]}",
        )
        .unwrap();
        let (ok, report) = super::verify_output_package(dir.path());
        assert!(ok, "{report}");
        assert!(report.contains("project.json parses"));
    }
    #[test]
    fn checksum_verification_rejects_two_spellings_of_the_same_path() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::create_dir(root.join("assets")).unwrap();
        std::fs::write(root.join("assets/file.txt"), "example").unwrap();
        assert!(write_package_manifest(root).0);
        let mut manifest = load_manifest(root).unwrap();
        let entry = manifest["files"]["assets/file.txt"].clone();
        manifest["files"][r"assets\file.txt"] = entry;
        manifest["file_count"] = 2.into();
        std::fs::write(root.join(MANIFEST_NAME), manifest.to_string()).unwrap();
        let (ok, report) = verify_output_package(root);
        assert!(!ok);
        assert!(
            report.contains("duplicate file path in manifest"),
            "{report}"
        );
    }

    #[test]
    fn checksum_manifest_does_not_replace_an_existing_manifest_on_interrupted_output() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::write(root.join("index.html"), "example").unwrap();
        assert!(write_package_manifest(root).0);
        let manifest = std::fs::read(root.join(MANIFEST_NAME)).unwrap();
        std::fs::write(root.join(crate::output::INCOMPLETE_MARKER), "interrupted").unwrap();
        let (ok, report) = write_package_manifest(root);
        assert!(!ok);
        assert!(report.contains("download did not finish"));
        assert_eq!(std::fs::read(root.join(MANIFEST_NAME)).unwrap(), manifest);
    }

    #[cfg(unix)]
    #[test]
    fn checksum_manifest_rejects_literal_backslash_names() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::create_dir(root.join("assets")).unwrap();
        std::fs::write(root.join("assets/file.txt"), "nested").unwrap();
        std::fs::write(root.join(r"assets\file.txt"), "separate file").unwrap();
        assert!(!write_package_manifest(root).0);
        assert!(!root.join(MANIFEST_NAME).exists());
    }

    #[test]
    fn gone_matching_is_exact() {
        assert!(gone_status(" HTTP 404"));
        assert!(gone_status("HTTP 410 Gone"));
        assert!(!gone_status("HTTP 400 for cover-404.webp"));
        assert_eq!(
            package_join("chapter-b/index.html", "cover.webp"),
            "chapter-b/cover.webp"
        );
        assert_eq!(package_join("a/b/index.html", "../c.png"), "a/c.png");
        assert_eq!(package_join("index.html", "../x.png"), "");
        assert_eq!(package_join("a\\index.html", "/img/x.png?v=1"), "img/x.png");
    }

    use super::*;

    fn decode_hex(s: &str) -> Vec<u8> {
        s.as_bytes()
            .chunks_exact(2)
            .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
            .collect()
    }

    /// Reports carry the running app version; the Python fixtures say 1.1.6.
    fn fixture_version(report: &str) -> String {
        report.replace(
            &format!("CYOA Downloader v{} ", cyoa_core::app_version()),
            "CYOA Downloader v1.1.6 ",
        )
    }

    #[test]
    fn matches_python_package_fixtures() {
        let fixture: Value = serde_json::from_str(
            &std::fs::read_to_string(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../fixtures/verify.json"
            ))
            .unwrap(),
        )
        .unwrap();
        let timestamp_re = regex::Regex::new(r#""created_utc": "[^"]+""#).unwrap();
        let report_time_re = regex::Regex::new(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z").unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let temp = tempfile::tempdir().unwrap();
            let folder = temp.path().join("pkg");
            std::fs::create_dir_all(&folder).unwrap();
            for (name, hex) in case["tree"].as_object().unwrap() {
                let path = folder.join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, decode_hex(hex.as_str().unwrap())).unwrap();
            }
            let expected = &case["expected"];
            if case["manifest"] == true {
                let (ok, msg) = write_package_manifest(&folder);
                assert_eq!(ok, expected["manifest_ok"], "{} manifest ok", case["name"]);
                assert_eq!(
                    msg,
                    expected["manifest_msg"].as_str().unwrap(),
                    "{} manifest msg",
                    case["name"]
                );
                let got = std::fs::read_to_string(folder.join(MANIFEST_NAME))
                    .unwrap()
                    .replace(
                        &timestamp_re
                            .find(&std::fs::read_to_string(folder.join(MANIFEST_NAME)).unwrap())
                            .map_or(String::new(), |m| m.as_str().to_owned()),
                        r#""created_utc": "CREATED""#,
                    )
                    // The manifest records the running app version; the
                    // Python fixtures were exported by 1.1.6.
                    .replace(
                        &format!(r#""app_version": "{}""#, cyoa_core::app_version()),
                        r#""app_version": "1.1.6""#,
                    );
                assert_eq!(
                    got, expected["manifest_text"],
                    "{} manifest text",
                    case["name"]
                );
            }
            if let Some(raw) = case["raw_manifest"].as_str() {
                std::fs::write(folder.join(MANIFEST_NAME), raw).unwrap();
            }
            if let Some(after) = case["after"].as_object() {
                for (name, value) in after {
                    let path = folder.join(name);
                    if value.is_null() {
                        let _ = std::fs::remove_file(path);
                    } else {
                        std::fs::write(path, decode_hex(value.as_str().unwrap())).unwrap();
                    }
                }
            }
            let (ok, report) = verify_output_package(&folder);
            let report = report_time_re
                .replace_all(
                    &report.replace(&folder.to_string_lossy().to_string(), "FOLDER"),
                    "CREATED",
                )
                .into_owned();
            #[cfg(windows)]
            let expected_report = expected["report"].as_str().unwrap().to_owned();
            #[cfg(not(windows))]
            let expected_report = {
                expected["report"]
                    .as_str()
                    .unwrap()
                    .lines()
                    .map(|l| {
                        if l.contains("zero-byte asset:") {
                            l.replace('\\', "/")
                        } else {
                            l.to_owned()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            assert_eq!(ok, expected["verify_ok"], "{} verify ok", case["name"]);
            assert_eq!(
                fixture_version(&report),
                expected_report,
                "{} report",
                case["name"]
            );
        }
        let (ok, report) =
            verify_output_package(Path::new("this-folder-should-not-exist-cyoa-fixture"));
        assert_eq!(ok, fixture["missing_folder"]["verify_ok"]);
        assert_eq!(
            fixture_version(&report).replace("this-folder-should-not-exist-cyoa-fixture", "FOLDER"),
            fixture["missing_folder"]["report"].as_str().unwrap()
        );
    }
}
