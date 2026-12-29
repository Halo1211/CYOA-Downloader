//! F-038 + F-037: make a CYOA Manager JSON entry playable by the local Serve.
//!
//! Port of Python `integrations/cyoa_manager.py::prepare_cyoa_manager_serve_folder`.
//! Difference: the temporary root is a parameter (Python:
//! `tempfile.gettempdir()`). Bundled viewers are registered first, as in Python.
// Nested `if`s mirror the Python control flow.
#![allow(clippy::collapsible_if)]
use crate::offline_viewer::{ApplyOptions, AssetFetcher, apply_offline_viewer};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const ASSET_DIRS: [&str; 8] = [
    "images",
    "audio",
    "assets",
    "media",
    "videos",
    "fonts",
    "img",
    "backgrounds",
];
const MEDIA_SUFFIXES: [&str; 16] = [
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".svg", ".mp3", ".ogg", ".wav", ".m4a",
    ".mp4", ".webm", ".woff", ".woff2", ".ttf",
];
const COMPLETE_MARKER: &str = ".complete";

fn cached_entry(cache_root: &Path) -> Option<PathBuf> {
    let marker = cache_root.join(COMPLETE_MARKER);
    if !marker.is_file() || is_link(&marker) {
        return None;
    }
    let text = fs::read_to_string(marker).ok()?;
    let entry = if text.is_empty() {
        "manager_offline/index.html"
    } else {
        text.as_str()
    };
    let path = cyoa_core::paths::safe_archive_join(cache_root.to_str()?, entry, false).ok()?;
    path.is_file().then_some(path)
}

fn lock_preview(
    project_cache: &Path,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<crate::output::SiteFolder, String> {
    crate::output::SiteFolder::lock_cancellable(project_cache, cancel).map_err(|error| {
        if cancel.is_cancelled() {
            "Cancelled".into()
        } else {
            error.to_string()
        }
    })
}

fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// `json.dumps(value, sort_keys=True, default=str)` (ensure_ascii, ", " / ": ").
fn py_dumps_sorted(v: &Value) -> String {
    fn sort(v: &Value) -> Value {
        match v {
            Value::Object(m) => {
                let mut keys: Vec<&String> = m.keys().collect();
                keys.sort();
                let mut out = Map::new();
                for k in keys {
                    out.insert(k.clone(), sort(&m[k]));
                }
                Value::Object(out)
            }
            Value::Array(a) => Value::Array(a.iter().map(sort).collect()),
            other => other.clone(),
        }
    }
    let compact = crate::offline_viewer::py_json(&sort(v), false);
    // ensure_ascii=True: escape every non-ASCII code unit.
    let mut out = String::with_capacity(compact.len());
    for c in compact.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut units = [0_u16; 2];
            for u in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    out
}

fn mtime_ns(m: &fs::Metadata) -> u128 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

fn is_link(p: &Path) -> bool {
    cyoa_core::paths::is_link_or_junction(p)
}

/// `sorted()` order of Python paths (case-insensitive parts on Windows).
fn path_key(p: &Path) -> Vec<String> {
    p.components()
        .map(|c| {
            let s = c.as_os_str().to_string_lossy().into_owned();
            if cfg!(windows) { s.to_lowercase() } else { s }
        })
        .collect()
}

/// `Path.rglob("*")`, files and directories, sorted like Python.
fn rglob(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) && !is_link(&p) {
                stack.push(p.clone());
            }
            out.push(p);
        }
    }
    out.sort_by_key(|p| path_key(p));
    out
}

/// Python `prepare_cyoa_manager_serve_folder`: returns the folder to serve.
pub fn prepare_cyoa_manager_serve_folder(
    project_json_path: &Path,
    viewers_dir: &Path,
    temp_root: &Path,
    fetcher: &dyn AssetFetcher,
) -> Result<PathBuf, String> {
    prepare_cyoa_manager_serve_folder_cancellable(
        project_json_path,
        viewers_dir,
        temp_root,
        fetcher,
        &tokio_util::sync::CancellationToken::new(),
    )
}

/// [`prepare_cyoa_manager_serve_folder`] that stops between the local scan,
/// build and copy steps once `cancel` fires; a cancelled build is never
/// marked complete.
pub fn prepare_cyoa_manager_serve_folder_cancellable(
    project_json_path: &Path,
    viewers_dir: &Path,
    temp_root: &Path,
    fetcher: &dyn AssetFetcher,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<PathBuf, String> {
    let cancelled = || {
        if cancel.is_cancelled() {
            Err("Cancelled".to_owned())
        } else {
            Ok(())
        }
    };
    cancelled()?;
    // Python registers bundled viewers before choosing one.
    crate::viewer_registry::auto_register_bundled_viewers_default();
    let project = fs::canonicalize(project_json_path).map_err(|e| e.to_string())?;
    // Drop the verbatim prefix; `\\?\UNC\server\share` must become
    // `\\server\share`, not the relative `UNC\server\share`.
    let project = {
        let text = project.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            PathBuf::from(format!(r"\\{rest}"))
        } else if let Some(rest) = text.strip_prefix(r"\\?\") {
            PathBuf::from(rest)
        } else {
            project.clone()
        }
    };
    let suffix = project
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    if !project.is_file() || !matches!(suffix.as_str(), ".json" | ".txt") {
        return Err("CYOA Manager entry is not a project JSON file".into());
    }
    // read_text(encoding="utf-8-sig"): BOM dropped, universal newlines.
    let raw = fs::read(&project).map_err(|e| e.to_string())?;
    let text = String::from_utf8(raw).map_err(|e| e.to_string())?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let project_text = text.replace("\r\n", "\n").replace('\r', "\n");
    let data: Value = serde_json::from_str(&project_text).map_err(|e| e.to_string())?;
    if !data.get("rows").is_some_and(Value::is_array) {
        return Err("CYOA Manager project must contain ICC rows".into());
    }
    let parent = project.parent().unwrap_or(Path::new(".")).to_path_buf();
    if parent.join("index.html").is_file() {
        return Ok(parent);
    }
    let Some(viewer) = cyoa_integrations::offline_viewers::get_viewer_for_site(
        viewers_dir,
        "",
        "auto",
        &data,
        "auto",
    ) else {
        return Err("No compatible offline ICC viewer is registered for this project".into());
    };

    let asset_dirs: Vec<(String, PathBuf)> = ASSET_DIRS
        .iter()
        .map(|n| ((*n).to_owned(), parent.join(n)))
        .filter(|(_, p)| p.is_dir() && !is_link(p))
        .collect();
    let mut root_media: Vec<PathBuf> = fs::read_dir(&parent)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && !is_link(p)
                && p.extension().is_some_and(|e| {
                    MEDIA_SUFFIXES
                        .contains(&format!(".{}", e.to_string_lossy().to_lowercase()).as_str())
                })
        })
        .collect();
    root_media.sort_by_key(|p| path_key(p));

    let mut sig = Sha256::new();
    sig.update(project_text.as_bytes());
    sig.update(py_dumps_sorted(&Value::Object(viewer.clone())).as_bytes());
    let archive_name = cyoa_integrations::offline_viewers::safe_viewer_archive_name(
        viewer.get("zip_filename").unwrap_or(&Value::Null),
    );
    if !archive_name.is_empty() {
        let archive = viewers_dir.join(&archive_name);
        if archive.is_file() && !is_link(&archive) {
            if let Ok(m) = fs::metadata(&archive) {
                sig.update(format!("{}:{}", m.len(), mtime_ns(&m)).as_bytes());
            }
        }
    }
    let mut sorted_dirs = asset_dirs.clone();
    sorted_dirs.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, source) in &sorted_dirs {
        for asset in rglob(source) {
            if asset.is_file() && !is_link(&asset) {
                if let (Ok(m), Ok(rel)) = (fs::metadata(&asset), asset.strip_prefix(source)) {
                    sig.update(
                        format!("{name}/{}:{}:{}", rel.display(), m.len(), mtime_ns(&m)).as_bytes(),
                    );
                }
            }
        }
    }
    for asset in &root_media {
        if let Ok(m) = fs::metadata(asset) {
            let name = asset
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            sig.update(format!("{name}:{}:{}", m.len(), mtime_ns(&m)).as_bytes());
        }
    }
    cancelled()?;
    let cache_key = hex(&Sha256::digest(project.to_string_lossy().as_bytes()))[..16].to_owned();
    let project_cache = std::path::absolute(temp_root)
        .map_err(|e| e.to_string())?
        .join("cyoa-downloader-manager-preview")
        .join(cache_key);
    // All versions of one project share the source asset cache.
    let _lease = lock_preview(&project_cache, cancel)?;
    cancelled()?;
    let cache_root = project_cache.join(&hex(&sig.finalize())[..16]);
    if is_link(&project_cache) || is_link(&cache_root) {
        return Err("Manager preview cache must be a regular directory".into());
    }
    if let Some(index) = cached_entry(&cache_root) {
        let site = index
            .parent()
            .ok_or("Manager preview entry has no directory")?;
        let cached_json = site.join("project.json");
        if !cached_json.is_file() {
            cyoa_storage::atomic_io::atomic_write_text(&cached_json, &project_text)
                .map_err(|e| e.to_string())?;
        }
        return Ok(site.to_path_buf());
    }
    // An interrupted earlier build is rebuilt from scratch.
    if cache_root.exists() {
        fs::remove_dir_all(&cache_root).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&cache_root).map_err(|e| e.to_string())?;
    cancelled()?;
    let shared_assets = project_cache.join("shared-source-assets");
    let index = apply_offline_viewer(ApplyOptions {
        viewers_dir,
        output_dir: &cache_root,
        project_json_str: &project_text,
        viewer_meta: &viewer,
        file_name: "manager",
        asset_source_dirs: Some(&asset_dirs),
        source_html: "",
        source_url: "",
        preserved_asset_cache_dir: Some(&shared_assets),
        fetcher,
        allow_internal: false,
        cheat_panel: true,
    })
    .ok_or("Unable to build a local viewer for the CYOA Manager project")?;
    let site = index.parent().unwrap_or(&cache_root).to_path_buf();
    if site != cache_root.join("manager_offline") {
        for (name, source) in &asset_dirs {
            cancelled()?;
            cyoa_core::paths::copytree_merge_safe(source, &site.join(name), name);
        }
    }
    for asset in &root_media {
        cancelled()?;
        if let Some(name) = asset.file_name() {
            let target = site.join(name);
            if !target.exists() {
                fs::copy(asset, &target).map_err(|e| e.to_string())?;
            }
        }
    }
    cancelled()?;
    let localized = site.join("__source_assets__");
    if localized.is_dir() {
        let _ = cyoa_core::paths::copytree_merge_safe(&localized, &shared_assets, "shared");
    }
    // A build whose asset copy came up short is served but never marked
    // complete, so the next open rebuilds it instead of reusing a gap.
    let copied_all = asset_dirs.iter().all(|(name, source)| {
        rglob(source).iter().all(|asset| {
            !asset.is_file()
                || is_link(asset)
                || asset
                    .strip_prefix(source)
                    .is_ok_and(|rel| site.join(name).join(rel).is_file())
        })
    });
    cancelled()?;
    if copied_all {
        let entry = index
            .strip_prefix(&cache_root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        cyoa_storage::atomic_io::atomic_write_text(cache_root.join(COMPLETE_MARKER), &entry)
            .map_err(|e| e.to_string())?;
    } else {
        tracing::warn!("Manager preview build is missing copied assets; it will be rebuilt");
    }
    Ok(site)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use tokio_util::sync::CancellationToken;

    #[test]
    fn waiting_for_a_preview_build_can_be_cancelled() {
        let temp = tempfile::tempdir().unwrap();
        let preview = temp.path().join("project");
        let active = lock_preview(&preview, &CancellationToken::new()).unwrap();
        let cancel = CancellationToken::new();
        let (started, starting) = std::sync::mpsc::channel();
        let (done, result) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                started.send(()).unwrap();
                done.send(lock_preview(&preview, &cancel).err()).unwrap();
            });
            starting.recv().unwrap();
            let was_pending = result
                .recv_timeout(std::time::Duration::from_millis(75))
                .is_err();
            cancel.cancel();
            assert!(was_pending);
            assert_eq!(
                result
                    .recv_timeout(std::time::Duration::from_secs(2))
                    .unwrap()
                    .as_deref(),
                Some("Cancelled")
            );
        });
        drop(active);
        assert!(lock_preview(&preview, &CancellationToken::new()).is_ok());
    }
}
