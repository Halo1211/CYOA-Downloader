//! F-041 + F-037: reusable offline folders from itch.io HTML5 ZIPs.
//!
//! Port of Python `integrations/itch_offline.py`
//! (`materialize_itch_html5_archive`); asset localization is the shared
//! `offline_viewer::localize_preserved_index_assets`.
use crate::offline_viewer::{AssetFetcher, localize_preserved_index_assets_counted, py_json};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Seek},
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

/// `(name, is_dir, encrypted, unix_mode)` of one ZIP member.
type Member = (String, bool, bool, Option<u32>);

pub const HTML5_MARKER_FILENAME: &str = ".cyoa_itch_archive.json";

#[derive(Debug, thiserror::Error)]
pub enum Html5Error {
    /// Python `EncryptedHtml5ArchiveError`: the ZIP needs a password.
    #[error("ZIP is password-protected")]
    Encrypted,
    #[error("{0}")]
    Other(String),
}

impl From<std::io::Error> for Html5Error {
    fn from(e: std::io::Error) -> Self {
        Self::Other(e.to_string())
    }
}

fn other(e: impl std::fmt::Display) -> Html5Error {
    Html5Error::Other(e.to_string())
}

fn check_cancelled(cancel: &CancellationToken) -> Result<(), Html5Error> {
    if cancel.is_cancelled() {
        return Err(
            io::Error::new(io::ErrorKind::Interrupted, "HTML5 preparation cancelled").into(),
        );
    }
    Ok(())
}

fn fingerprint(f: &mut fs::File, cancel: &CancellationToken) -> Result<String, Html5Error> {
    let mut h = Sha256::new();
    let mut buf = vec![0_u8; 1024 * 1024];
    loop {
        check_cancelled(cancel)?;
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    f.rewind()?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn limits() -> cyoa_storage::archive::ArchiveLimits {
    cyoa_storage::archive::ArchiveLimits {
        max_members: 20_000,
        max_member_size: 1024 * 1024 * 1024,
        max_total_size: 2 * 1024 * 1024 * 1024,
        ..Default::default()
    }
}

/// `(name, is_dir, encrypted, unix_mode)` of every member, in order.
fn members(z: &mut zip::ZipArchive<fs::File>) -> Result<Vec<Member>, Html5Error> {
    let mut out = Vec::with_capacity(z.len());
    for i in 0..z.len() {
        let f = z.by_index_raw(i).map_err(other)?;
        let name = f.name().map_err(other)?.into_owned();
        out.push((name, f.is_dir(), f.encrypted(), f.unix_mode()));
    }
    Ok(out)
}

/// `_html_entry`: the shallowest, then shortest `index.html`.
fn html_entry(list: &[Member]) -> Result<Option<String>, Html5Error> {
    let mut best: Option<String> = None;
    for (name, is_dir, _, _) in list {
        if *is_dir {
            continue;
        }
        let rel = cyoa_core::paths::safe_archive_rel_path(name, false).map_err(other)?;
        let lower = rel.to_lowercase();
        if lower.ends_with("/index.html") || lower == "index.html" {
            let key = (rel.matches('/').count(), rel.chars().count());
            let better = best
                .as_ref()
                .is_none_or(|b| key < (b.matches('/').count(), b.chars().count()));
            if better {
                best = Some(rel);
            }
        }
    }
    Ok(best)
}

struct ValidatedArchive {
    zip: zip::ZipArchive<fs::File>,
    members: Vec<Member>,
    entry: Option<String>,
}

fn validated_archive(
    file: fs::File,
    cancel: &CancellationToken,
) -> Result<ValidatedArchive, Html5Error> {
    check_cancelled(cancel)?;
    let mut zip = cyoa_storage::archive::open_validated_zip(file, limits()).map_err(other)?;
    let list = members(&mut zip)?;
    if list.iter().any(|m| m.2) {
        return Err(Html5Error::Encrypted);
    }
    let entry = html_entry(&list)?;
    let mut seen = HashSet::new();
    for (name, is_dir, _, mode) in &list {
        check_cancelled(cancel)?;
        let raw = if *is_dir {
            name.trim_end_matches(['/', '\\'])
        } else {
            name
        };
        let rel = cyoa_core::paths::safe_archive_rel_path(raw, false).map_err(other)?;
        if !seen.insert(casefold(&rel)) {
            return Err(other("HTML5 archive contains duplicate paths"));
        }
        if mode.is_some_and(|m| m & 0o170000 == 0o120000) {
            return Err(other("HTML5 archive contains a symbolic link"));
        }
    }
    Ok(ValidatedArchive {
        zip,
        members: list,
        entry,
    })
}

/// Extract an HTML5 ZIP after validating its members.
fn extract_validated(
    archive: ValidatedArchive,
    destination: &Path,
    cancel: &CancellationToken,
) -> Result<Option<String>, Html5Error> {
    let ValidatedArchive {
        mut zip,
        members,
        entry,
    } = archive;
    let Some(entry) = entry else { return Ok(None) };
    let dest = destination.to_string_lossy();
    let mut total = 0_u64;
    for (i, (name, is_dir, _, _)) in members.iter().enumerate() {
        check_cancelled(cancel)?;
        let raw = if *is_dir {
            name.trim_end_matches(['/', '\\'])
        } else {
            name.as_str()
        };
        let target = cyoa_core::paths::safe_archive_join(&dest, raw, false).map_err(other)?;
        if *is_dir {
            fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        // Byte-bounded even when a header under-declares its size (the
        // validator only sees declared sizes).
        let reader = zip.by_index(i).map_err(other)?;
        let mut writer = fs::File::create(&target)?;
        let written = crate::output::copy_cancellable(
            &mut reader.take(MEMBER_MAX + 1),
            &mut writer,
            &|| cancel.is_cancelled(),
        )?;
        if written > MEMBER_MAX {
            return Err(other("HTML5 archive member exceeds 1 GiB"));
        }
        total += written;
        if total > TOTAL_MAX {
            return Err(other("HTML5 archive exceeds 2 GiB"));
        }
    }
    Ok(Some(entry))
}

const MEMBER_MAX: u64 = 1024 * 1024 * 1024;
const TOTAL_MAX: u64 = 2 * 1024 * 1024 * 1024;

/// Python `str.casefold()` for path identities: full lowercase plus the
/// folds `to_lowercase` lacks (ß→ss, ſ→s, final sigma, ligatures, …).
fn casefold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'ß' | 'ẞ' => out.push_str("ss"),
            'ſ' => out.push('s'),
            'ς' => out.push('σ'),
            'ﬀ' => out.push_str("ff"),
            'ﬁ' => out.push_str("fi"),
            'ﬂ' => out.push_str("fl"),
            'ﬃ' => out.push_str("ffi"),
            'ﬄ' => out.push_str("ffl"),
            'ﬅ' | 'ﬆ' => out.push_str("st"),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

fn marker_json(digest: &str, entry: &str, complete: bool) -> String {
    let mut m = Map::new();
    m.insert("sha256".into(), Value::String(digest.into()));
    m.insert("entry".into(), Value::String(entry.into()));
    m.insert("complete".into(), Value::Bool(complete));
    py_json(&Value::Object(m), false)
}

fn read_marker(path: &Path) -> Option<Map<String, Value>> {
    let text = fs::read_to_string(path).ok()?;
    match serde_json::from_str::<Value>(&text).ok()? {
        Value::Object(m) => Some(m),
        _ => Some(Map::new()),
    }
}

fn staging_dir(parent: &Path) -> Result<PathBuf, Html5Error> {
    for n in 0..10_000_u32 {
        let p = parent.join(format!("itch-html5-{}-{n}", std::process::id()));
        match fs::create_dir(&p) {
            Ok(()) => return Ok(p),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(other("could not create an HTML5 staging folder"))
}

/// `materialize_itch_html5_archive`: `(offline entry, reused, fully localized)`.
/// A non-HTML5 or non-ZIP archive gives `(None, false, true)`.
pub fn materialize_itch_html5_archive(
    archive_path: &Path,
    source_url: &str,
    fetcher: &dyn AssetFetcher,
) -> Result<(Option<PathBuf>, bool, bool), Html5Error> {
    materialize_itch_html5_archive_cancellable(
        archive_path,
        source_url,
        fetcher,
        &CancellationToken::new(),
    )
}

pub(crate) fn materialize_itch_html5_archive_cancellable(
    archive_path: &Path,
    source_url: &str,
    fetcher: &dyn AssetFetcher,
    cancel: &CancellationToken,
) -> Result<(Option<PathBuf>, bool, bool), Html5Error> {
    check_cancelled(cancel)?;
    if cyoa_core::paths::is_link_or_junction(archive_path) {
        return Err(other("HTML5 archive path must not be a symbolic link"));
    }
    if !archive_path.is_file() {
        return Err(other(format!("No such file: {}", archive_path.display())));
    }
    let archive = std::path::absolute(archive_path)?;
    let is_zip = archive
        .extension()
        .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("zip"));
    if !is_zip {
        return Ok((None, false, true));
    }
    // Hash and read the same open archive, even if another app replaces the
    // pathname while this operation is in progress.
    let mut file = fs::File::open(&archive)?;
    let digest = fingerprint(&mut file, cancel)?;
    let stem = archive
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parent = archive.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut destination = parent.join(format!("{stem}_offline"));
    // Serialize selection of the plain and fingerprinted destinations, including
    // retries that update an existing incomplete localization.
    let _lease = crate::output::SiteFolder::lock_cancellable(&destination, cancel)?;
    let mut marker_path = destination.join(HTML5_MARKER_FILENAME);
    if destination.exists() {
        let marker = read_marker(&marker_path).unwrap_or_default();
        if marker.get("sha256").and_then(Value::as_str) != Some(digest.as_str()) {
            destination = parent.join(format!("{stem}_offline_{}", &digest[..12]));
            marker_path = destination.join(HTML5_MARKER_FILENAME);
        }
    }
    if cyoa_core::paths::is_link_or_junction(&destination)
        || (destination.exists() && !destination.is_dir())
    {
        return Err(other(
            "HTML5 offline destination is not a regular directory",
        ));
    }
    let dest_str = destination.to_string_lossy().into_owned();
    if destination.exists() {
        let text = fs::read_to_string(&marker_path)
            .map_err(|_| other("HTML5 offline manifest is unreadable"))?;
        let Ok(Value::Object(marker)) = serde_json::from_str::<Value>(&text) else {
            return Err(other("HTML5 offline manifest is unreadable"));
        };
        if marker.get("sha256").and_then(Value::as_str) != Some(digest.as_str()) {
            return Err(other(
                "HTML5 offline destination belongs to another archive",
            ));
        }
        let Some(entry) = marker
            .get("entry")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            return Err(other("HTML5 offline manifest has no entry point"));
        };
        let validated = validated_archive(file, cancel)?;
        if validated.entry.as_deref() != Some(entry.as_str()) {
            return Err(other(
                "HTML5 offline entry point does not match the archive",
            ));
        }
        let index = cyoa_core::paths::safe_archive_join(&dest_str, &entry, false).map_err(other)?;
        if !index.is_file() {
            return Err(other("HTML5 offline entry point is missing"));
        }
        if marker
            .get("complete")
            .is_some_and(crate::offline_viewer::py_truthy)
        {
            return Ok((Some(index), true, true));
        }
        let site = index.parent().unwrap_or(&destination);
        let report = site.join("failed_assets.txt");
        let bundled_report = has_bundled_report(&validated.members, &entry);
        let complete = localize_index(&index, site, bundled_report, source_url, fetcher, cancel)?;
        if complete && !bundled_report {
            let _ = fs::remove_file(report);
        }
        check_cancelled(cancel)?;
        cyoa_storage::atomic_io::atomic_write_text(
            &marker_path,
            &marker_json(&digest, &entry, complete),
        )
        .map_err(other)?;
        return Ok((Some(index), false, complete));
    }

    let staging = staging_dir(&parent)?;
    let result = (|| {
        let Some(entry) = extract_validated(validated_archive(file, cancel)?, &staging, cancel)?
        else {
            return Ok((None, false, true));
        };
        let index = cyoa_core::paths::safe_archive_join(&dest_str, &entry, false).map_err(other)?;
        let staged_index =
            cyoa_core::paths::safe_archive_join(&staging.to_string_lossy(), &entry, false)
                .map_err(other)?;
        let site = staged_index.parent().unwrap_or(&staging);
        let complete = localize_index(
            &staged_index,
            site,
            site.join("failed_assets.txt").is_file(),
            source_url,
            fetcher,
            cancel,
        )?;
        cyoa_storage::atomic_io::atomic_write_text(
            staging.join(HTML5_MARKER_FILENAME),
            &marker_json(&digest, &entry, complete),
        )
        .map_err(other)?;
        check_cancelled(cancel)?;
        fs::rename(&staging, &destination)?;
        Ok((Some(index), false, complete))
    })();
    if !matches!(result, Ok((Some(_), _, _))) {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn has_bundled_report(members: &[Member], entry: &str) -> bool {
    let report = match entry.rsplit_once('/') {
        Some((directory, _)) => format!("{directory}/failed_assets.txt"),
        None => "failed_assets.txt".to_owned(),
    };
    members.iter().any(|(name, is_dir, _, _)| {
        let path = name.replace('\\', "/");
        !is_dir && (path == report || (cfg!(windows) && casefold(&path) == casefold(&report)))
    })
}

fn mirror_for_localization(
    source: &Path,
    target: &Path,
    cancel: &CancellationToken,
) -> Result<(), Html5Error> {
    for entry in fs::read_dir(source)? {
        check_cancelled(cancel)?;
        let entry = entry?;
        let path = entry.path();
        let dest = target.join(entry.file_name());
        if cyoa_core::paths::is_link_or_junction(&path) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            fs::create_dir(&dest)?;
            mirror_for_localization(&path, &dest, cancel)?;
        } else if kind.is_file() {
            // The localizer appends to backup_report.txt / failed_assets.txt
            // in place. All its other file writes replace the hard link with
            // a new file.
            let name = entry.file_name();
            if name.eq_ignore_ascii_case("backup_report.txt")
                || name.eq_ignore_ascii_case("failed_assets.txt")
                || fs::hard_link(&path, &dest).is_err()
            {
                crate::output::copy_cancellable(
                    &mut fs::File::open(&path)?,
                    &mut fs::File::create(&dest)?,
                    &|| cancel.is_cancelled(),
                )?;
            }
        }
    }
    Ok(())
}

fn apply_localized_files(
    source: &Path,
    target: &Path,
    skip_reports: bool,
    cancel: &CancellationToken,
) -> Result<(), Html5Error> {
    for entry in fs::read_dir(source)? {
        check_cancelled(cancel)?;
        let entry = entry?;
        let name = entry.file_name();
        if skip_reports
            && [
                "failed_assets.txt",
                "backup_report.txt",
                "broken_assets_report.html",
            ]
            .iter()
            .any(|report| name.eq_ignore_ascii_case(report))
        {
            continue;
        }
        let dest = target.join(&name);
        if entry.file_type()?.is_dir() && dest.is_dir() {
            if cyoa_core::paths::is_link_or_junction(&dest) {
                return Err(other("HTML5 asset directory must not be a symbolic link"));
            }
            apply_localized_files(&entry.path(), &dest, false, cancel)?;
        } else {
            fs::rename(entry.path(), &dest)?;
        }
    }
    Ok(())
}

fn localize_index(
    index: &Path,
    site: &Path,
    bundled_report: bool,
    source_url: &str,
    fetcher: &dyn AssetFetcher,
    cancel: &CancellationToken,
) -> Result<bool, Html5Error> {
    check_cancelled(cancel)?;
    // Python `read_text(encoding="utf-8-sig")`: strict UTF-8, BOM dropped,
    // universal newlines.
    let raw = fs::read(index)?;
    let text = String::from_utf8(raw).map_err(other)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let original = text.replace("\r\n", "\n").replace('\r', "\n");
    let (localized, failures) = if bundled_report {
        // The shared localizer writes its report alongside the index. Run it
        // in a sibling directory when that name belongs to the game.
        let shadow = staging_dir(site.parent().unwrap_or(site))?;
        let result = (|| -> Result<_, Html5Error> {
            mirror_for_localization(site, &shadow, cancel)?;
            let result = localize_preserved_index_assets_counted(
                &original, source_url, &shadow, fetcher, false,
            );
            apply_localized_files(&shadow, site, true, cancel)?;
            Ok(result)
        })();
        let _ = fs::remove_dir_all(&shadow);
        result?
    } else {
        localize_preserved_index_assets_counted(&original, source_url, site, fetcher, false)
    };
    check_cancelled(cancel)?;
    cyoa_storage::atomic_io::atomic_write_text(index, &localized).map_err(other)?;
    Ok(failures == 0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn html5_materialization_respects_a_destination_lease() {
        use crate::offline_viewer::NoNetwork;
        let temp = tempfile::tempdir().unwrap();
        let archive = temp.path().join("game.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        zip.start_file("index.html", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"<p>game</p>").unwrap();
        drop(zip.finish().unwrap());
        let path = temp.path().join("game_offline");
        let lease = crate::output::SiteFolder::try_lock(path.clone())
            .unwrap()
            .unwrap();
        let other = archive.clone();
        let worker = std::thread::spawn(move || {
            let cancel = CancellationToken::new();
            let trigger = cancel.clone();
            let timer = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(100));
                trigger.cancel();
            });
            let result = materialize_itch_html5_archive_cancellable(
                &other,
                "https://dev.itch.io/game",
                &NoNetwork,
                &cancel,
            );
            timer.join().unwrap();
            result
        });
        assert!(worker.join().unwrap().is_err());
        assert!(!path.exists());
        drop(lease);
        assert_eq!(
            materialize_itch_html5_archive(&archive, "https://dev.itch.io/game", &NoNetwork)
                .unwrap(),
            (Some(path.join("index.html")), false, true),
        );
    }

    #[test]
    fn matching_cache_marker_cannot_reuse_a_corrupt_zip() {
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("game.zip");
        let offline = dir.path().join("game_offline");
        fs::create_dir(&offline).unwrap();
        fs::write(&zip, b"broken zip").unwrap();
        fs::write(offline.join("index.html"), "<p>old</p>").unwrap();
        let digest = fingerprint(
            &mut fs::File::open(&zip).unwrap(),
            &CancellationToken::new(),
        )
        .unwrap();
        fs::write(
            offline.join(HTML5_MARKER_FILENAME),
            marker_json(&digest, "index.html", true),
        )
        .unwrap();
        assert!(
            materialize_itch_html5_archive(
                &zip,
                "https://example.test/game",
                &crate::offline_viewer::NoNetwork,
            )
            .is_err()
        );
    }

    #[test]
    fn validated_html5_archive_reads_the_same_file_that_was_fingerprinted() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("game.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        zip.start_file("index.html", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"<p>original</p>").unwrap();
        drop(zip.finish().unwrap());
        let mut file = fs::File::open(&path).unwrap();
        let cancel = CancellationToken::new();
        let digest = fingerprint(&mut file, &cancel).unwrap();
        fs::rename(&path, temp.path().join("old.zip")).unwrap();
        fs::write(&path, b"replacement").unwrap();
        assert_ne!(
            digest,
            fingerprint(&mut fs::File::open(path).unwrap(), &cancel).unwrap()
        );
        let validated = validated_archive(file, &cancel).unwrap();
        let output = temp.path().join("output");
        fs::create_dir(&output).unwrap();
        assert_eq!(
            extract_validated(validated, &output, &cancel)
                .unwrap()
                .as_deref(),
            Some("index.html")
        );
        assert_eq!(
            fs::read_to_string(output.join("index.html")).unwrap(),
            "<p>original</p>"
        );
    }

    #[test]
    fn bundled_failure_report_survives_localization_and_retry() {
        use crate::offline_viewer::{FetchedAsset, NoNetwork};

        struct GameScript;
        impl AssetFetcher for GameScript {
            fn fetch(&self, _url: &str) -> Option<FetchedAsset> {
                Some(FetchedAsset {
                    status: 200,
                    content_type: "text/javascript".into(),
                    body: b"const game = true;".to_vec(),
                    too_large: false,
                })
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let archive = tmp.path().join("game.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        for (name, bytes) in [
            (
                "game/index.html",
                br#"<script src="https://example.com/game.js"></script>"#.as_slice(),
            ),
            ("game/failed_assets.txt", b"Bundled game data"),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        drop(zip.finish().unwrap());

        let source = "https://dev.itch.io/game";
        let (index, reused, complete) =
            materialize_itch_html5_archive(&archive, source, &NoNetwork).unwrap();
        let index = index.unwrap();
        let bundled = index.with_file_name("failed_assets.txt");
        assert!(!reused && !complete);
        assert_eq!(fs::read(&bundled).unwrap(), b"Bundled game data");

        assert_eq!(
            materialize_itch_html5_archive(&archive, source, &GameScript).unwrap(),
            (Some(index.clone()), false, true),
        );
        assert_eq!(fs::read(&bundled).unwrap(), b"Bundled game data");
        assert_eq!(
            materialize_itch_html5_archive(&archive, source, &NoNetwork).unwrap(),
            (Some(index), true, true),
        );
    }

    #[test]
    fn casefold_matches_python_on_path_cases() {
        // Expected values from Python 3.12 str.casefold().
        for (s, want) in [
            ("Straße/ẞ.css", "strasse/ss.css"),
            ("ſ.css", "s.css"),
            ("ΣΑΣ/ς.js", "σασ/σ.js"),
            ("ﬁle.TXT", "file.txt"),
            ("İ", "i\u{307}"),
            ("A.txt", "a.txt"),
        ] {
            assert_eq!(super::casefold(s), want, "{s}");
        }
    }
}
