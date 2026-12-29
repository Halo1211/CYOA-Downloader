//! Durable sibling-file writes, matching the Python atomic I/O helpers.
use serde::Serialize;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum AtomicWriteError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Exclusive cross-process lock on `<target>.lock`, held until the returned
/// file is dropped. Serializes read-merge-write cycles between app instances.
pub fn lock_sibling(target: &Path) -> io::Result<File> {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".lock");
    let path = target.with_file_name(name);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

fn temp_path(target: &Path) -> io::Result<(PathBuf, File)> {
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let base = target.file_name().unwrap_or_default().to_string_lossy();
    let prefix: String = base.chars().take(40).collect();
    for _ in 0..128 {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{prefix}.{}.{}.part", std::process::id(), id));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        // Python `tempfile.mkstemp` creates the file 0600; the rename keeps
        // that mode, so settings with plaintext secrets stay owner-only.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&candidate) {
            Ok(file) => return Ok((candidate, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate sibling temporary file",
    ))
}

/// Write bytes to a sibling `.part` file, sync it, then atomically replace the target.
pub fn atomic_write_bytes(
    path: impl AsRef<Path>,
    data: &[u8],
) -> Result<PathBuf, AtomicWriteError> {
    atomic_write_with(path.as_ref(), |file| file.write_all(data))
}

/// Stream `source` into a sibling `.part` file, sync it, then atomically replace the target.
pub fn atomic_copy_file(
    source: impl AsRef<Path>,
    path: impl AsRef<Path>,
) -> Result<PathBuf, AtomicWriteError> {
    atomic_write_with(path.as_ref(), |file| {
        io::copy(&mut File::open(source.as_ref())?, file)?;
        Ok(())
    })
}

/// Fill a sibling temporary file and replace the target only after a successful sync.
pub fn atomic_write_with(
    path: &Path,
    fill: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<PathBuf, AtomicWriteError> {
    let target = absolute(path)?;
    let (part, mut file) = temp_path(&target)?;
    let result = (|| -> io::Result<()> {
        fill(&mut file)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        fs::rename(&part, &target)
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&part);
        return Err(error.into());
    }
    Ok(target)
}

/// Write text as UTF-8. Rust strings cannot contain unpaired surrogates.
pub fn atomic_write_text(path: impl AsRef<Path>, text: &str) -> Result<PathBuf, AtomicWriteError> {
    atomic_write_bytes(path, text.as_bytes())
}

/// Write Python-compatible `json.dumps(value, indent=2, ensure_ascii=False)` bytes.
/// serde_json's pretty formatter uses the same two-space nesting and emits no final newline.
pub fn atomic_write_json<T: Serialize>(
    path: impl AsRef<Path>,
    value: &T,
) -> Result<PathBuf, AtomicWriteError> {
    let bytes = serde_json::to_vec_pretty(value)?;
    atomic_write_bytes(path, &bytes)
}

fn absolute(path: &Path) -> io::Result<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn failed_stream_preserves_existing_file_and_removes_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("queue.csv");
        fs::write(&target, "original").unwrap();
        let result = atomic_write_with(&target, |file| {
            file.write_all(b"partial new contents")?;
            Err(io::Error::other("simulated write failure"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), "original");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
