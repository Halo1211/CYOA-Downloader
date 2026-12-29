use serde_json::{Map, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use thiserror::Error;

use crate::atomic_io::{AtomicWriteError, atomic_write_json};

const HISTORY_FILE: &str = "download_history.json";
const HISTORY_CAP: usize = 1000;

#[derive(Debug, Error)]
pub enum HistoryError {
    #[error(transparent)]
    AtomicWrite(#[from] AtomicWriteError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub fn default_history_path() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(
        PathBuf::from(home)
            .join(".cyoa_downloader")
            .join(HISTORY_FILE),
    )
}

/// Port of `storage/history.py` load: non-object entries are dropped; corrupt files are empty.
pub fn load_history(path: impl AsRef<Path>) -> Map<String, Value> {
    try_load_history(path).unwrap_or_default()
}

/// Read a snapshot and report I/O or parsing errors to the caller.
pub fn try_load_history(path: impl AsRef<Path>) -> std::io::Result<Map<String, Value>> {
    let path = path.as_ref();
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(error),
    };
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let object = serde_json::from_slice::<Map<String, Value>>(bytes)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    Ok(object
        .into_iter()
        .filter(|(_, entry)| entry.is_object())
        .collect())
}

pub fn save_history(
    path: impl AsRef<Path>,
    history: &Map<String, Value>,
) -> Result<(), HistoryError> {
    if let Some(parent) = path.as_ref().parent() {
        fs::create_dir_all(parent)?;
    }
    atomic_write_json(path, history)?;
    Ok(())
}

fn lock_history(path: &Path) -> std::io::Result<fs::File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut lock_path = path.as_os_str().to_owned();
    lock_path.push(".lock");
    let mut file_lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(PathBuf::from(lock_path))?;
    // Python writes a byte to an empty sidecar before trying to lock it. Seed
    // it before our Windows lock covers that byte, including old empty sidecars.
    if file_lock.metadata()?.len() == 0
        && let Err(error) = file_lock.write_all(&[0])
        && file_lock.metadata()?.len() == 0
    {
        return Err(error);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        match file_lock.try_lock() {
            Ok(()) => return Ok(file_lock),
            Err(fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(fs::TryLockError::WouldBlock) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "download history is locked",
                ));
            }
            Err(fs::TryLockError::Error(error)) => return Err(error),
        }
    }
}

/// Successful entries are written immediately with pending comparison metadata.
pub fn record_history(
    path: impl AsRef<Path>,
    url: &str,
    file_name: &str,
    mode: &str,
    success: bool,
    clock: impl FnOnce() -> String,
    metadata_id: &str,
) -> Result<(), HistoryError> {
    let path = path.as_ref();
    let _lock = lock_history(path)?;
    let mut history = try_load_history(path)?;
    let mut entry = Map::new();
    entry.insert("last_downloaded".into(), Value::String(clock()));
    entry.insert("file_name".into(), Value::String(file_name.into()));
    entry.insert("filename".into(), Value::String(file_name.into()));
    entry.insert("mode".into(), Value::String(mode.into()));
    entry.insert("success".into(), Value::Bool(success));
    entry.insert("url".into(), Value::String(url.into()));
    entry.insert("_metadata_id".into(), Value::String(metadata_id.into()));
    if success {
        entry.insert("metadata_state".into(), Value::String("pending".into()));
    }
    history.insert(url.into(), Value::Object(entry));

    if history.len() > HISTORY_CAP {
        let mut oldest: Vec<(String, String)> = history
            .iter()
            .map(|(key, value)| {
                let stamp = value
                    .get("last_downloaded")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                (key.clone(), stamp)
            })
            .collect();
        oldest.sort_by(|a, b| a.1.cmp(&b.1));
        let excess = history.len() - HISTORY_CAP;
        for (key, _) in oldest.into_iter().take(excess) {
            history.shift_remove(&key);
        }
    }
    save_history(path, &history)
}

#[derive(Debug, Default)]
pub struct HistoryMetadata {
    pub etag: String,
    pub last_modified: String,
    pub content_length: Option<u64>,
}

pub enum HistoryProbe {
    Response(HistoryMetadata),
    Unavailable,
    Cancelled,
}

/// Apply a probe only to the download that started it. A newer download,
/// or an entry removed while the probe ran, takes precedence.
pub fn merge_history_metadata(
    path: &Path,
    url: &str,
    metadata_id: &str,
    probe: HistoryProbe,
) -> Result<(), HistoryError> {
    let _lock = lock_history(path)?;
    let mut history = try_load_history(path)?;
    let Some(entry) = history.get_mut(url).and_then(Value::as_object_mut) else {
        return Ok(());
    };
    if entry.get("_metadata_id").and_then(Value::as_str) != Some(metadata_id)
        || entry.get("success").and_then(Value::as_bool) != Some(true)
        || entry.get("metadata_state").and_then(Value::as_str) == Some("ready")
    {
        return Ok(());
    }
    let state = match probe {
        HistoryProbe::Response(metadata) => {
            let has_baseline = !metadata.etag.is_empty()
                || !metadata.last_modified.is_empty()
                || metadata.content_length.is_some();
            entry.insert("etag".into(), metadata.etag.into());
            entry.insert("last_modified".into(), metadata.last_modified.into());
            let length = metadata
                .content_length
                .map(|n| n.to_string())
                .unwrap_or_default();
            entry.insert("content_length".into(), length.into());
            if has_baseline { "ready" } else { "unavailable" }
        }
        HistoryProbe::Unavailable => "unavailable",
        HistoryProbe::Cancelled => "cancelled",
    };
    entry.insert("metadata_state".into(), state.into());
    save_history(path, &history)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn metadata_from_an_older_attempt_cannot_replace_the_current_baseline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(HISTORY_FILE);
        let url = "https://example.test/game";
        for id in ["previous", "current"] {
            record_history(
                &path,
                url,
                "game",
                "embed",
                true,
                || "2026-12-27T00:00:00".into(),
                id,
            )
            .unwrap();
        }
        merge_history_metadata(
            &path,
            url,
            "current",
            HistoryProbe::Response(HistoryMetadata {
                etag: "new".into(),
                content_length: Some(0),
                ..Default::default()
            }),
        )
        .unwrap();
        merge_history_metadata(&path, url, "previous", HistoryProbe::Cancelled).unwrap();
        merge_history_metadata(&path, url, "current", HistoryProbe::Unavailable).unwrap();
        let history = load_history(path);
        assert_eq!(history[url]["metadata_state"], "ready");
        assert_eq!(history[url]["etag"], "new");
        assert_eq!(history[url]["content_length"], "0");
    }

    #[test]
    fn recording_history_preserves_invalid_files_and_reads_a_utf8_bom() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(HISTORY_FILE);
        let record = || {
            record_history(
                &path,
                "https://new.test/",
                "new",
                "icc",
                true,
                || "2026-12-27T00:00:00".into(),
                "test",
            )
        };
        for invalid in [b"[\"old\"]".as_slice(), b"{\"old\": {"] {
            fs::write(&path, invalid).unwrap();
            assert!(load_history(&path).is_empty());
            assert!(matches!(record(), Err(HistoryError::Io(error))
                if error.kind() == std::io::ErrorKind::InvalidData));
            assert_eq!(fs::read(&path).unwrap(), invalid);
        }
        fs::write(&path, b"\xef\xbb\xbf{\"https://old.test/\":{}}").unwrap();
        record().unwrap();
        assert_eq!(load_history(path).len(), 2);
    }

    #[test]
    fn recording_history_propagates_a_read_error_before_updating() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(HISTORY_FILE);
        fs::create_dir(&path).unwrap();
        let result = record_history(
            &path,
            "https://example.test/",
            "game",
            "icc",
            true,
            || panic!("must read existing history before recording"),
            "test",
        );
        assert!(matches!(result, Err(HistoryError::Io(_))));
        assert!(path.is_dir());
    }

    #[test]
    fn history_lock_is_initialized_before_python_can_contend() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(HISTORY_FILE);
        let lock_path = home.path().join("download_history.json.lock");
        fs::File::create(&lock_path).unwrap();

        record_history(
            &path,
            "https://x.test/",
            "archive",
            "website",
            true,
            || {
                // Python writes a byte before trying to lock an empty sidecar.
                assert_eq!(fs::metadata(&lock_path).unwrap().len(), 1);
                "2026-11-26T00:00:00".into()
            },
            "first",
        )
        .unwrap();
    }

    #[test]
    fn first_history_write_holds_file_lock() {
        let home = tempfile::tempdir().unwrap();
        let parent = home.path().join(".cyoa_downloader");
        let path = parent.join(HISTORY_FILE);
        let lock_path = parent.join("download_history.json.lock");
        assert!(!parent.exists());

        record_history(
            &path,
            "https://x.test/",
            "archive",
            "website",
            true,
            || {
                let contender = fs::OpenOptions::new().write(true).open(&lock_path).unwrap();
                assert!(matches!(
                    contender.try_lock(),
                    Err(fs::TryLockError::WouldBlock)
                ));
                "2026-11-26T00:00:00".into()
            },
            "first",
        )
        .unwrap();
    }
}
