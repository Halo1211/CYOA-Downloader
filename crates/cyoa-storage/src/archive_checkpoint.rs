//! Port of `storage/archive_checkpoint.py`: SQLite metadata for interrupted archive
//! recovery. Same directory, DB naming (sha256 of Python's normcase(realpath(folder))),
//! schema and JSON payloads, so Python and Rust can read each other's checkpoints.
//!
//! Deliberate difference: Python caches per-record verification keyed by
//! (size, mtime, NTFS ChangeTime, inode). Reading ChangeTime needs Win32 FFI
//! (`unsafe`, forbidden here), so `get` re-hashes every time instead — never weaker.
use cyoa_core::paths::safe_archive_join;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use thiserror::Error;

const MANIFEST: &str = "archive_manifest.json";
const BUSY: Duration = Duration::from_millis(50);

#[derive(Debug, Error)]
pub enum CheckpointError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsafe archive path: {0}")]
    UnsafePath(String),
    #[error("home directory is unavailable")]
    NoHome,
}

/// `~/.cyoa_downloader/archive-checkpoints`.
pub fn default_root() -> Result<PathBuf, CheckpointError> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .ok_or(CheckpointError::NoHome)?;
    Ok(PathBuf::from(home)
        .join(".cyoa_downloader")
        .join("archive-checkpoints"))
}

/// Python `os.path.realpath(os.path.abspath(p))`: resolve the existing prefix,
/// keep the missing suffix, and drop the `\\?\` verbatim prefix Rust adds on Windows.
pub fn py_realpath(path: &Path) -> Result<PathBuf, CheckpointError> {
    #[cfg(windows)]
    if path.to_str().is_none() {
        return Err(CheckpointError::UnsafePath(path.display().to_string()));
    }
    let absolute = if path.is_absolute() {
        platform_normpath(path)
    } else {
        platform_normpath(&std::env::current_dir()?.join(path))
    };
    let mut prefix = absolute.as_path();
    let mut suffix = Vec::new();
    while fs::symlink_metadata(prefix).is_err() {
        let (Some(name), Some(parent)) = (prefix.file_name(), prefix.parent()) else {
            break;
        };
        suffix.push(name.to_os_string());
        prefix = parent;
    }
    let mut result = match prefix.canonicalize() {
        Ok(resolved) => strip_verbatim(&resolved),
        Err(_) => prefix.to_path_buf(),
    };
    for part in suffix.iter().rev() {
        result.push(part);
    }
    Ok(result)
}

/// `abspath` normalization for the host platform: `ntpath.normpath` on
/// Windows, `posixpath.normpath` elsewhere. Windows-style normalization on a
/// Unix host turns `/a/b` into the single component `\a\b`, which never
/// matches the real path.
fn platform_normpath(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        py_normpath(path)
    }
    #[cfg(not(windows))]
    {
        posix_normpath(path)
    }
}

/// `posixpath.normpath`: collapse separators, `.` and `..` lexically.
#[cfg(not(windows))]
fn posix_normpath(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() && !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `ntpath.normpath`: collapse separators, `.` and `..` lexically, keeping a
/// drive or UNC prefix (Python's `abspath` does this before `realpath`).
#[cfg(windows)]
fn py_normpath(path: &Path) -> PathBuf {
    let path = strip_verbatim(path);
    let text = path.to_string_lossy().replace('/', "\\");
    let unc_path = text.starts_with("\\\\");
    let (prefix, rest) = if let Some(unc) = text.strip_prefix("\\\\") {
        let mut it = unc.splitn(3, '\\');
        let server = it.next().unwrap_or("");
        let share = it.next().unwrap_or("");
        let rest = it.next().unwrap_or("");
        (format!("\\\\{server}\\{share}"), rest.to_owned())
    } else if text.len() >= 2 && text.as_bytes()[1] == b':' {
        (text[..2].to_owned(), text[2..].to_owned())
    } else {
        (String::new(), text.clone())
    };
    // Splitting off a UNC server and share consumes the separator before
    // the remaining path. The suffix is still rooted at the share.
    let rooted = unc_path || rest.starts_with('\\');
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    let mut out = prefix;
    if (rooted && (!unc_path || !parts.is_empty())) || out.is_empty() {
        out.push('\\');
    }
    out.push_str(&parts.join("\\"));
    // Win32 GetFullPathName (what `abspath` uses) drops trailing spaces/dots.
    while out.ends_with([' ', '.']) {
        out.pop();
    }
    if out.is_empty() {
        PathBuf::from(".")
    } else {
        PathBuf::from(out)
    }
}

fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// Python `os.path.normcase`: lower-case and backslashes on Windows; identity elsewhere.
fn normcase(text: &str) -> String {
    if cfg!(windows) {
        text.replace('/', "\\").to_lowercase()
    } else {
        text.to_owned()
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Python `ArchiveCheckpoint.path_for` under an injectable checkpoint root.
pub fn path_for(folder: &Path, root: &Path) -> Result<PathBuf, CheckpointError> {
    let folder = py_realpath(folder)?;
    let canonical = normcase(
        folder
            .to_str()
            .ok_or_else(|| CheckpointError::UnsafePath(folder.display().to_string()))?,
    );
    Ok(root.join(format!(
        "{}.sqlite3",
        hex(&Sha256::digest(canonical.as_bytes()))
    )))
}

fn legacy_path(folder: &Path) -> Option<PathBuf> {
    safe_archive_join(
        &folder.to_string_lossy(),
        "_audit/archive-checkpoints.sqlite3",
        false,
    )
    .ok()
}

/// Python `ArchiveCheckpoint.exists`.
pub fn exists(folder: &Path, root: &Path) -> Result<bool, CheckpointError> {
    Ok(path_for(folder, root)?.is_file() || legacy_path(folder).is_some_and(|p| p.is_file()))
}

fn open_read_only(path: &Path) -> Result<Connection, rusqlite::Error> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(BUSY)?;
    Ok(db)
}

/// Move `src` to `dst` without replacing an existing `dst` (callers hold the
/// migration lock). Hard links make this atomic; filesystems without them
/// (FAT/exFAT, some shares) fall back to a checked rename.
fn move_no_clobber(src: &Path, dst: &Path) -> std::io::Result<()> {
    match fs::hard_link(src, dst) {
        Ok(()) => {
            if let Err(e) = fs::remove_file(src) {
                let _ = fs::remove_file(dst);
                return Err(e);
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists || dst.exists() => Err(e),
        Err(_) => fs::rename(src, dst),
    }
}

fn lock_migration(path: &Path) -> std::io::Result<fs::File> {
    let file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("migration.lock"))?;
    file.lock()?;
    Ok(file)
}

/// Import a legacy in-folder DB once; unrelated/corrupt files are left untouched.
fn migrate_legacy(folder: &Path, destination: &Path) {
    let Some(legacy) = legacy_path(folder) else {
        return;
    };
    if !legacy.is_file() || destination.exists() {
        return;
    }
    let valid = open_read_only(&legacy).is_ok_and(|db| {
        db.query_row(
            "SELECT generation, context FROM owner WHERE id=1",
            [],
            |_| Ok(()),
        )
        .optional()
        .is_ok()
            && db
                .query_row(
                    "SELECT kind, url, data FROM records LIMIT 1",
                    [],
                    |_| Ok(()),
                )
                .optional()
                .is_ok()
    });
    if !valid {
        return;
    }
    let temporary = destination.with_extension(format!("{}.tmp", unique_token()));
    // `VACUUM INTO` goes through SQLite, so committed records still in the
    // legacy `-wal` file are included (a raw file copy would drop them).
    let snapshot = rusqlite::Connection::open(&legacy).is_ok_and(|db| {
        db.execute("VACUUM INTO ?1", [temporary.to_string_lossy().as_ref()])
            .is_ok()
    });
    // A concurrent database creation can win even while the migration lock is held.
    if snapshot && move_no_clobber(&temporary, destination).is_ok() {
        let _ = fs::remove_file(&legacy);
        for suffix in ["-wal", "-shm"] {
            let mut side = legacy.as_os_str().to_owned();
            side.push(suffix);
            let _ = fs::remove_file(std::path::PathBuf::from(side));
        }
        if let Some(parent) = legacy.parent() {
            let _ = fs::remove_dir(parent);
        }
    }
    let _ = fs::remove_file(&temporary);
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// 32-hex token like Python `uuid.uuid4().hex` (unique, not cryptographic).
fn unique_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seed = format!(
        "{nanos}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    hex(&Sha256::digest(seed.as_bytes())[..16])
}

/// Python `repr(float)` (shortest round-trip digits, fixed for
/// `-4 < decpt <= 16`, otherwise scientific with a signed 2-digit exponent).
fn py_float_repr(f: f64) -> String {
    if f.is_nan() {
        return "NaN".to_owned();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    let shortest = serde_json::Number::from_f64(f)
        .map(|n| n.to_string())
        .unwrap_or_else(|| f.to_string());
    let (sign, shortest) = match shortest.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", shortest.as_str()),
    };
    let (mantissa, exp) = shortest.split_once(['e', 'E']).unwrap_or((shortest, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let (int_part, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut digits = format!("{int_part}{frac}");
    let mut decpt = int_part.len() as i32 + exp;
    let lead = digits.chars().take_while(|c| *c == '0').count();
    digits.drain(..lead);
    decpt -= lead as i32;
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    if digits.is_empty() {
        digits.push('0');
        decpt = 1;
    }
    let body = if decpt <= -4 || decpt > 16 {
        let mut o = String::new();
        o.push(digits.chars().next().unwrap_or('0'));
        if digits.len() > 1 {
            o.push('.');
            o.push_str(&digits[1..]);
        }
        let e = decpt - 1;
        o.push('e');
        o.push(if e < 0 { '-' } else { '+' });
        o.push_str(&format!("{:02}", e.abs()));
        o
    } else if decpt <= 0 {
        format!("0.{}{}", "0".repeat((-decpt) as usize), digits)
    } else if decpt as usize >= digits.len() {
        format!("{}{}.0", digits, "0".repeat(decpt as usize - digits.len()))
    } else {
        format!(
            "{}.{}",
            &digits[..decpt as usize],
            &digits[decpt as usize..]
        )
    };
    format!("{sign}{body}")
}

/// Python `json.dumps(obj)` defaults: ensure_ascii=True, ", " and ": " separators.
pub fn python_json(value: &Value) -> String {
    fn quote(s: &str, out: &mut String) {
        out.push('"');
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                '\u{08}' => out.push_str("\\b"),
                '\u{0c}' => out.push_str("\\f"),
                c if c.is_ascii() && (' '..'\u{7f}').contains(&c) => out.push(c),
                c => {
                    let mut units = [0_u16; 2];
                    for unit in c.encode_utf16(&mut units) {
                        out.push_str(&format!("\\u{unit:04x}"));
                    }
                }
            }
        }
        out.push('"');
    }
    fn render(value: &Value, out: &mut String) {
        match value {
            Value::Null => out.push_str("null"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Number(n) if n.is_f64() => {
                out.push_str(&py_float_repr(n.as_f64().unwrap_or(0.0)))
            }
            Value::Number(n) => out.push_str(&n.to_string()),
            Value::String(s) => quote(s, out),
            Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    render(item, out);
                }
                out.push(']');
            }
            Value::Object(items) => {
                out.push('{');
                for (i, (key, item)) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    quote(key, out);
                    out.push_str(": ");
                    render(item, out);
                }
                out.push('}');
            }
        }
    }
    let mut out = String::new();
    render(value, &mut out);
    out
}

fn digest_file(path: &Path) -> Result<String, CheckpointError> {
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut block = [0_u8; 64 * 1024];
    loop {
        let n = file.read(&mut block)?;
        if n == 0 {
            break;
        }
        hash.update(&block[..n]);
    }
    Ok(hex(&hash.finalize()))
}

fn identity(path: &Path) -> Result<(u64, Option<SystemTime>), CheckpointError> {
    let meta = fs::metadata(path)?;
    Ok((meta.len(), meta.modified().ok()))
}

pub struct ArchiveCheckpoint {
    folder: PathBuf,
    path: PathBuf,
    generation: String,
    pub compatible: bool,
}

impl ArchiveCheckpoint {
    /// Python `ArchiveCheckpoint(folder, context, resume=..., source_url=...)`.
    pub fn open(
        folder: &Path,
        root: &Path,
        context: &str,
        resume: bool,
        source_url: &str,
    ) -> Result<Self, CheckpointError> {
        let folder = py_realpath(folder)?;
        let path = path_for(&folder, root)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let _migration_lock = if !path.exists() && legacy_path(&folder).is_some_and(|p| p.is_file())
        {
            let lock = lock_migration(&path)?;
            migrate_legacy(&folder, &path);
            Some(lock)
        } else {
            None
        };
        let mut db = Connection::open(&path)?;
        let generation = unique_token();
        db.busy_timeout(BUSY)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Deferred)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS owner (id INTEGER PRIMARY KEY, generation TEXT, context TEXT);
             CREATE TABLE IF NOT EXISTS records (kind TEXT, url TEXT, data TEXT, PRIMARY KEY(kind,url));
             CREATE TABLE IF NOT EXISTS archive (id INTEGER PRIMARY KEY, source TEXT, folder TEXT);",
        )?;
        let has_folder = {
            let mut stmt = tx.prepare("PRAGMA table_info(archive)")?;
            let names = stmt.query_map([], |row| row.get::<_, String>(1))?;
            names
                .collect::<Result<Vec<_>, _>>()?
                .iter()
                .any(|n| n == "folder")
        };
        if !has_folder {
            tx.execute("ALTER TABLE archive ADD COLUMN folder TEXT", [])?;
        }
        let previous: Option<Option<String>> = tx
            .query_row("SELECT context FROM owner WHERE id=1", [], |r| r.get(0))
            .optional()?;
        let compatible = resume && previous.flatten().as_deref() == Some(context);
        if !compatible {
            tx.execute("DELETE FROM records", [])?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO owner VALUES (1,?,?)",
            params![generation, context],
        )?;
        let mut source = source_url.to_owned();
        if source.is_empty() && compatible {
            source = tx
                .query_row("SELECT source FROM archive WHERE id=1", [], |r| {
                    r.get::<_, Option<String>>(0)
                })
                .optional()?
                .flatten()
                .unwrap_or_default();
        }
        tx.execute(
            "INSERT OR REPLACE INTO archive VALUES (1,?,?)",
            params![source, folder.to_string_lossy()],
        )?;
        tx.commit()?;
        Ok(Self {
            folder,
            path,
            generation,
            compatible,
        })
    }

    pub fn db_path(&self) -> &Path {
        &self.path
    }

    /// Retire an archive only after its output has been published.
    pub fn finish(&self) -> Result<(), CheckpointError> {
        let Some(mut db) = self.connect(OpenFlags::SQLITE_OPEN_READ_WRITE)? else {
            return Ok(());
        };
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.execute(
            "DELETE FROM owner WHERE id=1 AND generation=?",
            [&self.generation],
        )? != 0
        {
            tx.execute("DELETE FROM records", [])?;
            tx.execute("DELETE FROM archive WHERE id=1", [])?;
        }
        tx.commit()?;
        Ok(())
    }

    fn connect(&self, flags: OpenFlags) -> Result<Option<Connection>, CheckpointError> {
        let db = match Connection::open_with_flags(&self.path, flags) {
            Ok(db) => db,
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == rusqlite::ErrorCode::CannotOpen
                    && fs::symlink_metadata(&self.path)
                        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        };
        db.busy_timeout(BUSY)?;
        Ok(Some(db))
    }

    fn relative(&self, file: &Path) -> Result<String, CheckpointError> {
        let real = py_realpath(file)?;
        let rel = real
            .strip_prefix(&self.folder)
            .map_err(|_| CheckpointError::UnsafePath(file.display().to_string()))?;
        let rel = rel
            .to_str()
            .filter(|name| cfg!(windows) || !name.contains('\\'))
            .ok_or_else(|| CheckpointError::UnsafePath(file.display().to_string()))?;
        Ok(rel.replace('\\', "/"))
    }

    /// Record a verified file; returns false if the file changed while hashing
    /// or another generation now owns the checkpoint.
    pub fn put(
        &self,
        category: &str,
        url: &str,
        file: &Path,
        metadata: Map<String, Value>,
    ) -> Result<bool, CheckpointError> {
        let relative = self.relative(file)?;
        let safe = safe_archive_join(&self.folder.to_string_lossy(), &relative, false)
            .map_err(|_| CheckpointError::UnsafePath(relative.clone()))?;
        // Only regular files: opening a FIFO/device to hash it can block forever.
        if !std::fs::metadata(&safe).is_ok_and(|m| m.is_file()) {
            return Err(CheckpointError::UnsafePath(relative));
        }
        let before = identity(&safe)?;
        let digest = digest_file(&safe)?;
        if identity(&safe)? != before {
            return Ok(false);
        }
        // Python: dict(metadata, local=..., size=..., sha256=...) — overrides keep position.
        let mut data = metadata;
        data.insert("local".into(), Value::String(relative));
        data.insert("size".into(), Value::from(before.0));
        data.insert("sha256".into(), Value::String(digest));
        let payload = python_json(&Value::Object(data));
        let Some(mut db) = self.connect(OpenFlags::SQLITE_OPEN_READ_WRITE)? else {
            return Ok(false);
        };
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let owner: Option<Option<String>> = tx
            .query_row("SELECT generation FROM owner WHERE id=1", [], |r| r.get(0))
            .optional()?;
        if owner.flatten().as_deref() != Some(self.generation.as_str()) {
            return Ok(false);
        }
        tx.execute(
            "INSERT OR REPLACE INTO records VALUES (?,?,?)",
            params![category, url, payload],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Return the record (plus `path`) only if the local file still matches size and hash.
    pub fn get(
        &self,
        kind: &str,
        url: &str,
    ) -> Result<Option<Map<String, Value>>, CheckpointError> {
        let Some(mut db) = self.connect(OpenFlags::SQLITE_OPEN_READ_ONLY)? else {
            return Ok(None);
        };
        let tx = db.transaction()?;
        let owner: Option<Option<String>> = tx
            .query_row("SELECT generation FROM owner WHERE id=1", [], |r| r.get(0))
            .optional()?;
        if owner.flatten().as_deref() != Some(self.generation.as_str()) {
            return Ok(None);
        }
        #[cfg(test)]
        if let Some(before_record_read) = tests::BEFORE_RECORD_READ.take() {
            before_record_read();
        }
        let row: Option<Option<String>> = tx
            .query_row(
                "SELECT data FROM records WHERE kind=? AND url=?",
                params![kind, url],
                |r| r.get(0),
            )
            .optional()?;
        tx.commit()?;
        let Some(Some(text)) = row else {
            return Ok(None);
        };
        let Ok(Value::Object(mut data)) = serde_json::from_str::<Value>(&text) else {
            return Ok(None);
        };
        let (Some(local), Some(size), Some(expected)) = (
            data.get("local").and_then(Value::as_str),
            data.get("size").and_then(Value::as_u64),
            data.get("sha256")
                .and_then(Value::as_str)
                .map(str::to_owned),
        ) else {
            return Ok(None);
        };
        let Ok(path) = safe_archive_join(&self.folder.to_string_lossy(), local, false) else {
            return Ok(None);
        };
        let Ok(before) = identity(&path) else {
            return Ok(None);
        };
        if before.0 != size || !path.is_file() {
            return Ok(None);
        }
        let Ok(actual) = digest_file(&path) else {
            return Ok(None);
        };
        if actual != expected || identity(&path).ok() != Some(before) {
            return Ok(None);
        }
        data.insert(
            "path".into(),
            Value::String(path.to_string_lossy().into_owned()),
        );
        Ok(Some(data))
    }

    pub fn urls(&self, kind: &str) -> Result<Vec<String>, CheckpointError> {
        let Some(db) = self.connect(OpenFlags::SQLITE_OPEN_READ_ONLY)? else {
            return Ok(Vec::new());
        };
        let mut stmt = db.prepare(
            "SELECT records.url FROM records JOIN owner ON owner.id=1
             WHERE records.kind=? AND owner.generation=?",
        )?;
        let rows = stmt.query_map(params![kind, self.generation], |row| row.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }
}

/// Python `ArchiveCheckpoint.source`: HTTP(S) provenance or "" (read-only, never creates).
pub fn source(db_path: &Path) -> String {
    let Ok(db) = open_read_only(db_path) else {
        return String::new();
    };
    let row: Result<Option<Option<String>>, _> = db
        .query_row("SELECT source FROM archive WHERE id=1", [], |r| r.get(0))
        .optional();
    match row {
        Ok(Some(Some(s))) if s.starts_with("http://") || s.starts_with("https://") => s,
        _ => String::new(),
    }
}

/// Python `ArchiveCheckpoint.relocate`: follow a completed staging move.
pub fn relocate(source_folder: &Path, destination: &Path, root: &Path) -> bool {
    let (Ok(old), Ok(new)) = (path_for(source_folder, root), path_for(destination, root)) else {
        return false;
    };
    if old == new {
        return false;
    }
    // A consistent order prevents opposing relocations from deadlocking.
    let (first, second) = if old < new {
        (&old, &new)
    } else {
        (&new, &old)
    };
    let Ok(_first_lock) = lock_migration(first) else {
        return false;
    };
    let Ok(_second_lock) = lock_migration(second) else {
        return false;
    };
    if !old.is_file() || new.exists() {
        return false;
    }
    let Ok(real) = py_realpath(destination) else {
        return false;
    };
    let Ok(previous) = py_realpath(source_folder) else {
        return false;
    };
    // Switching to rollback journaling folds committed WAL pages into the
    // main file and fails if an active connection prevents the switch.
    // A busy WAL checkpoint can otherwise return a successful query with
    // status 1, leaving data in a sidecar that would be lost during the move.
    let standalone = Connection::open_with_flags(&old, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .and_then(|db| {
            db.busy_timeout(BUSY)?;
            db.query_row("PRAGMA journal_mode=DELETE", [], |row| {
                row.get::<_, String>(0)
            })
        })
        .is_ok_and(|mode| mode.eq_ignore_ascii_case("delete"));
    if !standalone {
        return false;
    }
    let set_folder = |db_path: &Path, folder: &Path| {
        Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_WRITE).and_then(|db| {
            db.busy_timeout(BUSY)?;
            db.execute(
                "UPDATE archive SET folder=? WHERE id=1",
                params![folder.to_string_lossy()],
            )
        })
    };
    if set_folder(&old, &real).is_err() {
        return false;
    }
    if move_no_clobber(&old, &new).is_err() {
        let _ = set_folder(&old, &previous);
        return false;
    }
    for suffix in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{suffix}", old.display()));
        let _ = std::fs::remove_file(side);
    }
    true
}

/// Python `ArchiveCheckpoint.interrupted`: unfinished archives under `output_root`.
pub fn interrupted(output_root: &Path, root: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    let Ok(output_root) = py_realpath(output_root) else {
        return found;
    };
    let Ok(entries) = fs::read_dir(root) else {
        return found;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "sqlite3"))
        .collect();
    paths.sort();
    for path in paths {
        let Ok(db) = open_read_only(&path) else {
            continue;
        };
        let row: Result<Option<(Option<String>, Option<String>)>, _> = db
            .query_row("SELECT folder, source FROM archive WHERE id=1", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional();
        drop(db);
        let Ok(Some((Some(folder), Some(source)))) = row else {
            continue;
        };
        if folder.is_empty() || source.is_empty() {
            continue;
        }
        let Ok(folder) = py_realpath(Path::new(&folder)) else {
            continue;
        };
        let owned = path_for(&folder, root).is_ok_and(|p| p == path);
        if folder.starts_with(&output_root)
            && folder.is_dir()
            && owned
            && (source.starts_with("http://") || source.starts_with("https://"))
            && !folder.join(MANIFEST).exists()
        {
            found.push((folder, source));
        }
    }
    found
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn canonical_windows_paths_keep_verbatim_and_unc_components_separate() {
        let temp = tempfile::tempdir().unwrap();
        let archive = temp.path().join("archive");
        fs::create_dir(&archive).unwrap();
        assert_eq!(
            py_realpath(&archive).unwrap(),
            py_realpath(&archive.canonicalize().unwrap()).unwrap()
        );
        for raw in [
            r"\\server\share\folder\..\site",
            r"\\?\UNC\server\share\folder\..\site",
        ] {
            assert_eq!(
                py_normpath(Path::new(raw)),
                Path::new(r"\\server\share\site")
            );
        }
    }

    thread_local! {
        pub(super) static BEFORE_RECORD_READ: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::RefCell::new(None) };
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cyoa-ckpt-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn put_get_generation_fence_and_interrupted() {
        let base = temp("main");
        let root = base.join("ckpt");
        let out = base.join("out");
        let site = out.join("site");
        fs::create_dir_all(&site).unwrap();
        let file = site.join("a.png");
        fs::write(&file, b"payload").unwrap();

        let first = ArchiveCheckpoint::open(&site, &root, "ctx", false, "https://x.test/").unwrap();
        let mut meta = Map::new();
        meta.insert("mime".into(), Value::String("image/png".into()));
        assert!(
            first
                .put("asset", "https://x.test/a.png", &file, meta.clone())
                .unwrap()
        );
        let got = first.get("asset", "https://x.test/a.png").unwrap().unwrap();
        assert_eq!(got["local"], "a.png");
        assert_eq!(got["size"], 7);
        assert_eq!(first.urls("asset").unwrap(), ["https://x.test/a.png"]);

        // Resume with the same context keeps records; a new owner fences the old one.
        let second = ArchiveCheckpoint::open(&site, &root, "ctx", true, "").unwrap();
        assert!(second.compatible);
        assert!(!first.put("asset", "u2", &file, Map::new()).unwrap());
        assert!(
            first
                .get("asset", "https://x.test/a.png")
                .unwrap()
                .is_none()
        );
        assert!(
            second
                .get("asset", "https://x.test/a.png")
                .unwrap()
                .is_some()
        );
        assert_eq!(source(second.db_path()), "https://x.test/");

        // Edited file content invalidates the record.
        fs::write(&file, b"PAYLOAD").unwrap();
        assert!(
            second
                .get("asset", "https://x.test/a.png")
                .unwrap()
                .is_none()
        );

        assert_eq!(interrupted(&out, &root).len(), 1);
        fs::write(site.join(MANIFEST), b"{}").unwrap();
        assert!(interrupted(&out, &root).is_empty());

        // Incompatible context clears records.
        let third = ArchiveCheckpoint::open(&site, &root, "other", true, "").unwrap();
        assert!(!third.compatible);
        assert!(third.urls("asset").unwrap().is_empty());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn legacy_migration_keeps_records_still_in_wal() {
        let base = temp("wal");
        let site = base.join("site");
        fs::create_dir_all(site.join("_audit")).unwrap();
        let legacy = legacy_path(&site).unwrap();
        let writer = Connection::open(&legacy).unwrap();
        writer
            .execute_batch(
                "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
                 CREATE TABLE owner(id INTEGER PRIMARY KEY, generation TEXT, context TEXT);
                 CREATE TABLE records(kind TEXT, url TEXT, data TEXT, PRIMARY KEY(kind, url));",
            )
            .unwrap();
        // Checkpoint the schema into the main file; the record stays in the WAL.
        writer
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        writer
            .execute(
                "INSERT INTO records VALUES ('asset', 'https://x.test/a', '{}')",
                [],
            )
            .unwrap();
        let destination = base.join("migrated.sqlite3");
        migrate_legacy(&site, &destination);
        drop(writer);
        let db = Connection::open(&destination).unwrap();
        let n: i64 = db
            .query_row("SELECT COUNT(*) FROM records", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        drop(db);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn concurrent_legacy_migration_preserves_new_records() {
        let base = tempfile::tempdir().unwrap();
        let site = base.path().join("site");
        fs::create_dir_all(site.join("_audit")).unwrap();
        let legacy = legacy_path(&site).unwrap();
        Connection::open(legacy)
            .unwrap()
            .execute_batch(
                "CREATE TABLE owner(id INTEGER PRIMARY KEY, generation TEXT, context TEXT);
                 INSERT INTO owner VALUES (1, 'legacy', 'ctx');
                 CREATE TABLE records(kind TEXT, url TEXT, data TEXT, PRIMARY KEY(kind, url));
                 INSERT INTO records VALUES ('asset', 'legacy', '{}');",
            )
            .unwrap();
        let root = base.path();
        let destination = path_for(&site, root).unwrap();
        let (opened, result) = std::sync::mpsc::channel();

        std::thread::scope(|scope| {
            let migration_lock = lock_migration(&destination).unwrap();
            let site = &site;
            scope.spawn(move || {
                opened
                    .send(ArchiveCheckpoint::open(site, root, "ctx", true, ""))
                    .unwrap();
            });
            assert!(matches!(
                result.recv_timeout(Duration::from_millis(500)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ));
            // Install the winning snapshot and commit a new record before releasing the lock.
            migrate_legacy(site, &destination);
            Connection::open(&destination)
                .unwrap()
                .execute("INSERT INTO records VALUES ('asset', 'new', '{}')", [])
                .unwrap();
            drop(migration_lock);
            let checkpoint = result.recv().unwrap().unwrap();
            let mut urls = checkpoint.urls("asset").unwrap();
            urls.sort();
            assert_eq!(urls, ["legacy", "new"]);
        });
    }

    #[test]
    fn relocate_preserves_existing_destination() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("ckpt");
        let old = base.path().join("staging");
        let new = base.path().join("archive");
        let from =
            ArchiveCheckpoint::open(&old, &root, "ctx", false, "https://x.test/old").unwrap();
        let to = ArchiveCheckpoint::open(&new, &root, "ctx", false, "https://x.test/new").unwrap();

        assert!(!relocate(&old, &new, &root));
        assert_eq!(source(from.db_path()), "https://x.test/old");
        assert_eq!(source(to.db_path()), "https://x.test/new");
    }

    #[test]
    fn relocate_waits_for_wal_reader_and_keeps_committed_records() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("ckpt");
        let old = base.path().join("staging");
        let new = base.path().join("archive");
        fs::create_dir(&old).unwrap();
        let asset = old.join("asset.png");
        fs::write(&asset, b"saved payload").unwrap();
        let checkpoint = ArchiveCheckpoint::open(&old, &root, "ctx", false, "").unwrap();
        let reader = Connection::open(checkpoint.db_path()).unwrap();
        reader.pragma_update(None, "journal_mode", "WAL").unwrap();
        reader.execute_batch("BEGIN").unwrap();
        assert_eq!(
            reader
                .query_row("SELECT count(*) FROM records", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert!(
            checkpoint
                .put("asset", "saved", &asset, Map::new())
                .unwrap()
        );
        assert!(!relocate(&old, &new, &root));
        assert!(!path_for(&new, &root).unwrap().exists());
        assert!(checkpoint.get("asset", "saved").unwrap().is_some());
        drop(reader);
        fs::rename(&old, &new).unwrap();
        assert!(relocate(&old, &new, &root));
        assert!(checkpoint.get("asset", "saved").unwrap().is_none());
        assert!(checkpoint.urls("asset").unwrap().is_empty());
        fs::create_dir(&old).unwrap();
        fs::write(&asset, b"other payload").unwrap();
        assert!(!checkpoint.put("asset", "late", &asset, Map::new()).unwrap());
        assert!(!checkpoint.db_path().exists());
        let reopened = ArchiveCheckpoint::open(&new, &root, "ctx", true, "").unwrap();
        assert!(reopened.get("asset", "saved").unwrap().is_some());
    }

    #[cfg(unix)]
    #[test]
    fn checkpoint_rejects_unrepresentable_unix_names() {
        use std::os::unix::ffi::OsStrExt;

        let base = tempfile::tempdir().unwrap();
        let site = base.path().join("archive");
        let root = base.path().join("ckpt");
        fs::create_dir(&site).unwrap();
        let checkpoint = ArchiveCheckpoint::open(&site, &root, "ctx", false, "").unwrap();
        for name in [b"bad\xff.png".as_slice(), b"literal\\name.png"] {
            let path = site.join(std::ffi::OsStr::from_bytes(name));
            fs::write(&path, b"saved").unwrap();
            assert!(matches!(
                checkpoint.put("asset", "url", &path, Map::new()),
                Err(CheckpointError::UnsafePath(_))
            ));
        }
        let invalid_folder = site.join(std::ffi::OsStr::from_bytes(b"bad\xff"));
        assert!(matches!(
            path_for(&invalid_folder, &root),
            Err(CheckpointError::UnsafePath(_))
        ));
    }

    #[test]
    fn relocate_waits_for_destination_migration() {
        let base = tempfile::tempdir().unwrap();
        let root = &base.path().join("ckpt");
        let old = &base.path().join("staging");
        let new = &base.path().join("archive");
        let checkpoint =
            ArchiveCheckpoint::open(old, root, "ctx", false, "https://x.test/").unwrap();
        let destination = path_for(new, root).unwrap();
        let (started, ready) = std::sync::mpsc::channel();
        let (finished, result) = std::sync::mpsc::channel();

        std::thread::scope(|scope| {
            let migration_lock = lock_migration(&destination).unwrap();
            scope.spawn(move || {
                started.send(()).unwrap();
                finished.send(relocate(old, new, root)).unwrap();
            });
            ready.recv().unwrap();
            let while_locked = result.recv_timeout(Duration::from_millis(500));
            drop(migration_lock);

            assert_eq!(
                while_locked,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            );
            assert!(result.recv().unwrap());
        });
        assert!(!checkpoint.db_path().exists());
        assert_eq!(source(&destination), "https://x.test/");
    }

    #[test]
    fn new_checkpoint_without_legacy_skips_migration_lock() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("ckpt");
        let site = base.path().join("archive");

        ArchiveCheckpoint::open(&site, &root, "ctx", false, "").unwrap();

        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    }

    #[test]
    fn realpath_strips_under_its_folder_on_every_platform() {
        let base = tempfile::tempdir().unwrap();
        let site = base.path().join("site");
        fs::create_dir_all(&site).unwrap();
        let file = site.join("a.png");
        fs::write(&file, b"payload").unwrap();
        let folder = py_realpath(&site).unwrap();
        let real = py_realpath(&file).unwrap();
        assert_eq!(real.strip_prefix(&folder).unwrap(), Path::new("a.png"));
    }

    #[test]
    fn stale_reader_cannot_read_new_generation_record() {
        let base = tempfile::tempdir().unwrap();
        let site = base.path().join("site");
        let root = base.path().join("ckpt");
        fs::create_dir_all(&site).unwrap();
        let file = site.join("a.png");
        fs::write(&file, b"payload").unwrap();
        let first = ArchiveCheckpoint::open(&site, &root, "old", false, "").unwrap();
        // WAL lets the new owner commit while the old reader holds its snapshot.
        Connection::open(first.db_path())
            .unwrap()
            .pragma_update(None, "journal_mode", "WAL")
            .unwrap();

        let url = "https://x.test/a.png";
        BEFORE_RECORD_READ.set(Some(Box::new(move || {
            let second = ArchiveCheckpoint::open(&site, &root, "new", false, "").unwrap();
            assert!(second.put("asset", url, &file, Map::new()).unwrap());
        })));
        assert!(first.get("asset", url).unwrap().is_none());
    }

    #[test]
    fn python_json_matches_json_dumps_defaults() {
        assert_eq!(python_json(&Value::String("\u{7f}".into())), r#""\u007f""#);
        let v: Value =
            serde_json::from_str(r#"{"a": "é\n\"", "b": [1, true, null], "😀": {}}"#).unwrap();
        assert_eq!(
            python_json(&v),
            r#"{"a": "\u00e9\n\"", "b": [1, true, null], "\ud83d\ude00": {}}"#
        );
    }

    #[test]
    fn corrupt_db_is_skipped_by_readers() {
        let base = temp("corrupt");
        let root = base.join("ckpt");
        fs::create_dir_all(&root).unwrap();
        let bad = root.join("deadbeef.sqlite3");
        fs::write(&bad, b"not a database").unwrap();
        assert_eq!(source(&bad), "");
        assert!(interrupted(&base, &root).is_empty());
        fs::remove_dir_all(base).unwrap();
    }
}
