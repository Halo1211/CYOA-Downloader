//! Port of `storage/cache.py` (content-addressed image cache). Flushing is explicit;
//! the Python background coalescing writer becomes a caller-owned task (F-008).
use crate::atomic_io::{
    AtomicWriteError, atomic_write_bytes, atomic_write_text, atomic_write_with,
};
use cyoa_core::paths::is_link_or_junction;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use thiserror::Error;

const INDEX_FILE: &str = "index.json";
const USAGE_FILE: &str = "payload-size";
const RECOUNT_INTERVAL: u64 = 300;
#[cfg(test)]
thread_local! {
    static PAYLOAD_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
pub const DEFAULT_CACHE_MAX_MB: u64 = 2048;

#[derive(Debug, Error)]
pub enum ImageCacheError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    AtomicWrite(#[from] AtomicWriteError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("cache root is a symlink or junction")]
    LinkedRoot,
}

#[derive(Debug, Default)]
struct State {
    index: BTreeMap<String, String>,
    dirty: BTreeMap<String, String>,
    removed: BTreeMap<String, String>,
}

pub struct ImageCache {
    root: PathBuf,
    limit_bytes: u64,
    state: Mutex<State>,
    io_lock: Mutex<()>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageCacheStats {
    pub entries: usize,
    pub size_bytes: u64,
    pub limit_mb: u64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn payload_path(root: &Path, digest: &str) -> PathBuf {
    root.join(digest.get(..2).unwrap_or("00")).join(digest)
}

fn load_index(path: &Path) -> BTreeMap<String, String> {
    fs::read(path).map_or_else(|_| BTreeMap::new(), |bytes| parse_index(&bytes))
}

fn parse_index(bytes: &[u8]) -> BTreeMap<String, String> {
    let Ok(serde_json::Value::Object(object)) = serde_json::from_slice::<serde_json::Value>(bytes)
    else {
        return BTreeMap::new();
    };
    object
        .into_iter()
        .filter_map(|(url, value)| {
            let digest = value.as_str()?;
            valid_digest(digest).then(|| (url, digest.to_ascii_lowercase()))
        })
        .collect()
}

/// Python: `json.dumps(merged, ensure_ascii=False, sort_keys=True)` (", " / ": " separators).
fn write_index(mut output: impl Write, index: &BTreeMap<String, String>) -> io::Result<()> {
    output.write_all(b"{")?;
    for (i, (url, digest)) in index.iter().enumerate() {
        if i != 0 {
            output.write_all(b", ")?;
        }
        serde_json::to_writer(&mut output, url)?;
        output.write_all(b": ")?;
        serde_json::to_writer(&mut output, digest)?;
    }
    output.write_all(b"}")?;
    output.flush()
}

/// Largest cached payload read back (cached images are far smaller).
const MAX_PAYLOAD_BYTES: u64 = 512 << 20;

/// Stream the payload, hashing as it is read; return bytes only if the digest matches.
/// Windows denies access to a file while another writer renames it into
/// place; wait briefly for that writer instead of failing the cache write.
fn settle<T>(mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut tries = 0;
    loop {
        match op() {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            other => return other,
        }
    }
}

/// Write a content-addressed payload. On Windows a rename fails while
/// another thread holds the same target open (hashing or renaming the same
/// bytes); that is success once the target verifies, otherwise retry.
fn place<E>(
    mut write: impl FnMut() -> Result<(), E>,
    verified: impl Fn() -> bool,
) -> Result<(), E> {
    let mut tries = 0;
    loop {
        match write() {
            Ok(()) => return Ok(()),
            Err(_) if verified() => return Ok(()),
            Err(_) if tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(30 * tries));
            }
            Err(error) => return Err(error),
        }
    }
}

fn read_verified(path: &Path, expected: &str) -> io::Result<Option<Vec<u8>>> {
    if is_link_or_junction(path) || path.parent().is_some_and(is_link_or_junction) {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    Ok(hash_payload(path, &mut bytes, MAX_PAYLOAD_BYTES)?
        .is_some_and(|digest| digest == expected)
        .then_some(bytes))
}

/// Hash at most one cacheable payload, optionally streaming it to a writer.
fn hash_payload(path: &Path, output: &mut impl Write, max: u64) -> io::Result<Option<String>> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() || !(64..=max).contains(&metadata.len()) {
        return Ok(None);
    }
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut chunk = [0_u8; 64 * 1024];
    let mut size = 0_u64;
    loop {
        let count = file.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        size += count as u64;
        if size > max {
            return Ok(None);
        }
        hash.update(&chunk[..count]);
        output.write_all(&chunk[..count])?;
    }
    Ok((size >= 64).then(|| hex(&hash.finalize())))
}

fn copy_verified_payload(
    source: &Path,
    target: &Path,
    expected: &str,
    max: u64,
) -> Result<PathBuf, AtomicWriteError> {
    atomic_write_with(target, |file| {
        if hash_payload(source, file, max)?.is_some_and(|found| found == expected) {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "cache source changed during the copy",
            ))
        }
    })
}

fn cached_payload_exists(root: &Path, digest: &str) -> io::Result<bool> {
    let path = payload_path(root, digest);
    if is_link_or_junction(&path) || path.parent().is_some_and(is_link_or_junction) {
        return Ok(false);
    }
    match fs::symlink_metadata(&path) {
        Ok(m) => Ok(m.is_file() && (64..=MAX_PAYLOAD_BYTES).contains(&m.len())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn usage_clock() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn payload_size(path: &Path) -> io::Result<u64> {
    if is_link_or_junction(path) {
        return Ok(0);
    }
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(if meta.is_file() { meta.len() } else { 0 }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error),
    }
}

impl ImageCache {
    fn usage_path(&self) -> PathBuf {
        self.root.join(USAGE_FILE)
    }

    fn read_usage(&self) -> Option<(u64, u64)> {
        let mut text = String::new();
        File::open(self.usage_path())
            .ok()?
            .take(64)
            .read_to_string(&mut text)
            .ok()?;
        let (total, counted_at) = text.split_once(' ')?;
        let counted_at: u64 = counted_at.parse().ok()?;
        (usage_clock().checked_sub(counted_at)? < RECOUNT_INTERVAL)
            .then(|| total.parse().ok().map(|total| (total, counted_at)))
            .flatten()
    }

    fn write_usage(&self, total: u64, counted_at: u64) -> Result<(), ImageCacheError> {
        atomic_write_text(self.usage_path(), &format!("{total} {counted_at}"))?;
        Ok(())
    }

    // Remove the total before changing files. After an interrupted write,
    // the next process must count the payloads from disk again.
    fn invalidate_usage(&self) -> io::Result<()> {
        match fs::remove_file(self.usage_path()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    fn store_payload(
        &self,
        url: &str,
        target: &Path,
        digest: String,
        write: impl FnMut() -> Result<(), AtomicWriteError>,
    ) -> Result<bool, ImageCacheError> {
        let mut usage = self.read_usage();
        let mut written_size = None;
        if !settle(|| self.verify_payload(target, &digest))? {
            let old = payload_size(target)?;
            self.invalidate_usage()?;
            place(write, || {
                self.verify_payload(target, &digest)
                    .is_ok_and(|valid| valid)
            })?;
            let size = payload_size(target)?;
            written_size = Some(size);
            if let Some((total, counted_at)) = usage {
                let total = total.saturating_sub(old).saturating_add(size);
                usage = Some((total, counted_at));
            }
        }
        self.record(url, digest);
        self.evict_to_limit(usage, written_size)?;
        Ok(true)
    }

    fn payload_limit(&self) -> u64 {
        self.limit_bytes.min(MAX_PAYLOAD_BYTES)
    }

    /// Serialize disk mutations with eviction, clearing and index writes.
    fn lock_disk(&self) -> Result<File, ImageCacheError> {
        if is_link_or_junction(&self.root) {
            return Err(ImageCacheError::LinkedRoot);
        }
        Ok(crate::atomic_io::lock_sibling(&self.root.join(INDEX_FILE))?)
    }

    /// `root` is the `image_cache` directory (default `~/.cyoa_downloader/image_cache`).
    pub fn open(root: impl AsRef<Path>, limit_mb: u64) -> Result<Self, ImageCacheError> {
        let root = root.as_ref().to_path_buf();
        if is_link_or_junction(&root) {
            return Err(ImageCacheError::LinkedRoot);
        }
        fs::create_dir_all(&root)?;
        let index = load_index(&root.join(INDEX_FILE));
        // Python clamps the configured limit to 1..=1 TiB (in MB).
        let limit_mb = limit_mb.clamp(1, 1024 * 1024);
        Ok(Self {
            root,
            limit_bytes: limit_mb * 1024 * 1024,
            state: Mutex::new(State {
                index,
                ..State::default()
            }),
            io_lock: Mutex::new(()),
        })
    }

    pub fn default_root() -> Option<PathBuf> {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
        Some(
            PathBuf::from(home)
                .join(".cyoa_downloader")
                .join("image_cache"),
        )
    }

    /// Store payloads of at least 64 bytes, indexed by their original URL.
    pub fn put(&self, url: &str, bytes: &[u8]) -> Result<bool, ImageCacheError> {
        if !(64..=self.payload_limit()).contains(&(bytes.len() as u64)) {
            return Ok(false);
        }
        let digest = hex(&Sha256::digest(bytes));
        let _disk = self.lock_disk()?;
        let target = payload_path(&self.root, &digest);
        if let Some(folder) = target.parent() {
            if is_link_or_junction(folder) {
                return Err(ImageCacheError::LinkedRoot);
            }
            fs::create_dir_all(folder)?;
        }
        self.store_payload(url, &target, digest, || {
            atomic_write_bytes(&target, bytes).map(|_| ())
        })
    }

    /// Like [`put`](Self::put) for a payload already on disk; hashes and copies
    /// in bounded chunks so the body is never fully loaded into memory.
    pub fn put_file(&self, url: &str, source: &Path) -> Result<bool, ImageCacheError> {
        let max = self.payload_limit();
        let Some(digest) = settle(|| hash_payload(source, &mut io::sink(), max))? else {
            return Ok(false);
        };
        let _disk = self.lock_disk()?;
        let target = payload_path(&self.root, &digest);
        if let Some(folder) = target.parent() {
            if is_link_or_junction(folder) {
                return Err(ImageCacheError::LinkedRoot);
            }
            fs::create_dir_all(folder)?;
        }
        self.store_payload(url, &target, digest.clone(), || {
            copy_verified_payload(source, &target, &digest, max).map(|_| ())
        })
    }

    fn verify_payload(&self, path: &Path, expected: &str) -> io::Result<bool> {
        if is_link_or_junction(path) {
            return Ok(false);
        }
        match hash_payload(path, &mut io::sink(), MAX_PAYLOAD_BYTES) {
            Ok(found) => Ok(found.is_some_and(|digest| digest == expected)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn record(&self, url: &str, digest: String) {
        let mut state = lock(&self.state);
        state.index.insert(url.to_owned(), digest.clone());
        state.dirty.insert(url.to_owned(), digest);
        state.removed.remove(url);
    }

    /// Return a hit only when the streamed SHA-256 matches; otherwise drop that entry.
    pub fn get(&self, url: &str) -> Result<Option<Vec<u8>>, ImageCacheError> {
        let Some(digest) = lock(&self.state).index.get(url).cloned() else {
            return Ok(None);
        };
        let path = payload_path(&self.root, &digest);
        match read_verified(&path, &digest) {
            Ok(Some(bytes)) => {
                // Python `fpath.touch()`: eviction is LRU, not FIFO.
                if let Ok(file) = fs::OpenOptions::new().write(true).open(&path) {
                    let _ = file.set_modified(std::time::SystemTime::now());
                }
                Ok(Some(bytes))
            }
            Ok(None) => {
                self.invalidate(url, &digest);
                Ok(None)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.invalidate(url, &digest);
                Ok(None)
            }
            Err(error) => Err(error.into()),
        }
    }

    fn invalidate(&self, url: &str, digest: &str) {
        let mut state = lock(&self.state);
        if state
            .index
            .get(url)
            .is_some_and(|current| current == digest)
        {
            state.index.remove(url);
            state.dirty.remove(url);
            state.removed.insert(url.to_owned(), digest.to_owned());
        }
    }

    /// Persist only changed URLs (merged into the on-disk index); unchanged flush does no I/O.
    pub fn flush(&self) -> Result<(), ImageCacheError> {
        let _io = lock(&self.io_lock);
        {
            let state = lock(&self.state);
            if state.dirty.is_empty() && state.removed.is_empty() {
                return Ok(());
            }
        }
        let _file_lock = self.lock_disk()?;
        let mut state = lock(&self.state);
        // Another app instance may flush the same index: merge and write
        // under a cross-process lock so neither drops the other's entries.
        let index_path = self.root.join(INDEX_FILE);
        // A transient read failure (sharing violation, permissions) must not
        // look like an empty index: replacing it would erase every other
        // instance's mappings. Try again on the next flush instead.
        let mut merged = match fs::read(&index_path) {
            Ok(bytes) => parse_index(&bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e.into()),
        };
        let mut present = BTreeMap::new();
        for (url, digest) in &state.dirty {
            let exists = match present.entry(digest) {
                std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    *entry.insert(cached_payload_exists(&self.root, digest)?)
                }
            };
            // A clear or eviction can remove a payload before this instance
            // flushes. Never reintroduce that mapping or erase a newer one.
            if exists {
                merged.insert(url.clone(), digest.clone());
            } else if merged.get(url) == Some(digest) {
                merged.remove(url);
            }
        }
        for (url, digest) in &state.removed {
            if merged.get(url) == Some(digest) {
                let restored = cached_payload_exists(&self.root, digest)?
                    && self.verify_payload(&payload_path(&self.root, digest), digest)?;
                if !restored {
                    merged.remove(url);
                }
            }
        }
        atomic_write_with(&index_path, |file| {
            write_index(io::BufWriter::new(file), &merged)
        })?;
        state.index = merged;
        state.dirty.clear();
        state.removed.clear();
        Ok(())
    }

    /// Enforce the configured limit against payloads already in the cache and
    /// persist the updated index. Opening a cache with a smaller limit alone
    /// does not evict existing payloads.
    pub fn enforce_limit(&self) -> Result<(), ImageCacheError> {
        {
            let _disk = self.lock_disk()?;
            self.evict_to_limit(None, None)?;
        }
        self.flush()
    }

    /// Entry count and combined size of unique payloads (cache panel).
    pub fn stats(&self) -> ImageCacheStats {
        let state = lock(&self.state);
        let digests: BTreeSet<&str> = state.index.values().map(String::as_str).collect();
        let size_bytes = digests
            .iter()
            .filter_map(|digest| fs::metadata(payload_path(&self.root, digest)).ok())
            .map(|metadata| metadata.len())
            .sum();
        ImageCacheStats {
            entries: state.index.len(),
            size_bytes,
            limit_mb: self.limit_bytes / (1024 * 1024),
        }
    }

    fn payload_files(&self) -> Result<Vec<(std::time::SystemTime, PathBuf, u64)>, ImageCacheError> {
        #[cfg(test)]
        PAYLOAD_SCANS.set(PAYLOAD_SCANS.get() + 1);
        let mut files = Vec::new();
        if !self.root.exists() {
            return Ok(files);
        }
        for bucket in fs::read_dir(&self.root)? {
            let bucket = bucket?;
            let name = bucket.file_name();
            let bucket_name = name.to_string_lossy().to_ascii_lowercase();
            if bucket_name.len() != 2
                || !bucket_name.bytes().all(|b| b.is_ascii_hexdigit())
                || !bucket.file_type()?.is_dir()
                || is_link_or_junction(&bucket.path())
            {
                continue;
            }
            for entry in fs::read_dir(bucket.path())? {
                let entry = entry?;
                if !entry.file_type()?.is_file() || is_link_or_junction(&entry.path()) {
                    continue;
                }
                // Notes, `.part` files and anything else a user or another
                // tool left here are not payloads: never evict or clear them.
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if !valid_digest(&name) || !name.starts_with(&bucket_name) {
                    continue;
                }
                let metadata = entry.metadata()?;
                let modified = metadata.modified().unwrap_or(std::time::UNIX_EPOCH);
                files.push((modified, entry.path(), metadata.len()));
            }
        }
        Ok(files)
    }

    /// Delete cache payloads and reset the index.
    pub fn clear(&self) -> Result<usize, ImageCacheError> {
        let _io = lock(&self.io_lock);
        let _file_lock = self.lock_disk()?;
        self.invalidate_usage()?;
        let mut count = 0;
        let mut evicted = BTreeSet::new();
        for (_, path, _) in self.payload_files()? {
            match fs::remove_file(&path) {
                Ok(()) => count += 1,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    self.drop_evicted(&evicted);
                    return Err(error.into());
                }
            }
            if let Some(digest) = path.file_name().and_then(|name| name.to_str()) {
                evicted.insert(digest.to_owned());
            }
            if let Some(parent) = path.parent() {
                let _ = fs::remove_dir(parent);
            }
        }
        self.drop_evicted(&evicted);
        atomic_write_text(self.root.join(INDEX_FILE), "{}")?;
        *lock(&self.state) = State::default();
        self.write_usage(0, usage_clock())?;
        Ok(count)
    }

    /// Evict oldest payloads (by mtime, then path) until total size fits the limit.
    fn evict_to_limit(
        &self,
        usage: Option<(u64, u64)>,
        written_size: Option<u64>,
    ) -> Result<(), ImageCacheError> {
        if let Some((total, counted_at)) = usage.filter(|(total, _)| *total <= self.limit_bytes) {
            if self.read_usage() != usage {
                self.write_usage(total, counted_at)?;
            }
            return Ok(());
        }
        self.invalidate_usage()?;
        let mut files = self.payload_files()?;
        let mut total: u64 = files.iter().map(|f| f.2).sum();
        if total <= self.limit_bytes {
            return self.write_usage(total, usage_clock());
        }
        // Leave room for nearby writes so a full cache does not need a scan
        // after every small insertion. A single large payload may still fill
        // the entire configured quota.
        let target = written_size.map_or(self.limit_bytes, |size| {
            (self.limit_bytes - self.limit_bytes / 20).max(size)
        });
        files.sort_by(|left, right| (left.0, &left.1).cmp(&(right.0, &right.1)));
        let mut evicted = BTreeSet::new();
        for (_, path, size) in files {
            if total <= target {
                break;
            }
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    self.drop_evicted(&evicted);
                    return Err(error.into());
                }
            }
            total = total.saturating_sub(size);
            if let Some(digest) = path.file_name().and_then(|name| name.to_str()) {
                evicted.insert(digest.to_owned());
            }
        }
        self.drop_evicted(&evicted);
        self.write_usage(total, usage_clock())
    }

    fn drop_evicted(&self, evicted: &BTreeSet<String>) {
        let mut state = lock(&self.state);
        let entries: Vec<(String, String)> = state
            .index
            .iter()
            .filter(|(_, digest)| evicted.contains(*digest))
            .map(|(url, digest)| (url.clone(), digest.clone()))
            .collect();
        for (url, digest) in entries {
            state.index.remove(&url);
            state.dirty.remove(&url);
            state.removed.insert(url, digest);
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn clear_leaves_digest_named_files_outside_cache_buckets_alone() {
        let temp = tempfile::tempdir().unwrap();
        let cache = ImageCache::open(temp.path(), DEFAULT_CACHE_MAX_MB).unwrap();
        let digest = "a".repeat(64);
        for bucket in ["a", "aaaa", "bb"] {
            let parent = temp.path().join(bucket);
            fs::create_dir(&parent).unwrap();
            fs::write(parent.join(&digest), [4; 64]).unwrap();
        }
        assert!(cache.put("cached", &[8; 64]).unwrap());
        assert_eq!(cache.clear().unwrap(), 1);
        for bucket in ["a", "aaaa", "bb"] {
            assert!(temp.path().join(bucket).join(&digest).is_file());
        }
    }

    #[test]
    fn flush_cannot_reintroduce_a_payload_removed_by_another_instance() {
        let temp = tempfile::tempdir().unwrap();
        let cache = ImageCache::open(temp.path(), DEFAULT_CACHE_MAX_MB).unwrap();
        let other = ImageCache::open(temp.path(), DEFAULT_CACHE_MAX_MB).unwrap();
        assert!(cache.put("unflushed", &[1; 128]).unwrap());
        assert_eq!(other.clear().unwrap(), 1);
        cache.flush().unwrap();
        assert!(load_index(&temp.path().join(INDEX_FILE)).is_empty());
        assert_eq!(cache.stats().entries, 0);
    }

    #[test]
    fn oversized_payloads_leave_existing_cache_entries_in_place() {
        let temp = tempfile::tempdir().unwrap();
        let cache = ImageCache::open(temp.path().join("cache"), 1).unwrap();
        let small = vec![7; 128];
        assert!(cache.put("small", &small).unwrap());
        let large = vec![9; 1024 * 1024 + 1];
        let source = temp.path().join("large.bin");
        fs::write(&source, &large).unwrap();
        assert!(!cache.put("large", &large).unwrap());
        assert!(!cache.put_file("large", &source).unwrap());
        assert_eq!(cache.get("small").unwrap(), Some(small));
        assert_eq!(cache.stats().entries, 1);
    }

    #[test]
    fn writes_share_byte_accounting_and_rebuild_after_interrupted_mutation() {
        let temp = tempfile::tempdir().unwrap();
        let a = ImageCache::open(temp.path(), 1).unwrap();
        let b = ImageCache::open(temp.path(), 1).unwrap();
        let before = PAYLOAD_SCANS.get();
        assert!(a.put("one", &[1; 128]).unwrap());
        assert!(b.put("two", &[2; 256]).unwrap());
        assert!(a.put("alias", &[2; 256]).unwrap());
        assert_eq!(PAYLOAD_SCANS.get() - before, 1);
        assert_eq!(b.read_usage().unwrap().0, 384);

        a.invalidate_usage().unwrap();
        let third = [3; 512];
        let path = payload_path(temp.path(), &hex(&Sha256::digest(third)));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, third).unwrap();
        assert!(a.put("four", &[4; 64]).unwrap());
        assert_eq!(PAYLOAD_SCANS.get() - before, 2);
        assert_eq!(b.read_usage().unwrap().0, 960);
    }

    #[test]
    fn eviction_leaves_headroom_for_the_next_write() {
        let temp = tempfile::tempdir().unwrap();
        let cache = ImageCache::open(temp.path(), 1).unwrap();
        let before = PAYLOAD_SCANS.get();
        for value in 0..22_u8 {
            let data = vec![value; 50 * 1024];
            assert!(cache.put(&value.to_string(), &data).unwrap());
        }
        assert_eq!(PAYLOAD_SCANS.get() - before, 2);
        assert!(cache.read_usage().unwrap().0 <= 1024 * 1024);
    }

    #[test]
    fn flush_after_failed_clear_keeps_other_instances_new_entries() {
        let temp = tempfile::tempdir().unwrap();
        let index = temp.path().join(INDEX_FILE);
        let cache = ImageCache::open(temp.path(), 1).unwrap();
        cache.put("old", &[1; 128]).unwrap();
        // Make replacing the index fail after the payload has been removed.
        fs::create_dir(&index).unwrap();
        assert!(cache.clear().is_err());
        fs::remove_dir(index).unwrap();
        let writer = ImageCache::open(temp.path(), 1).unwrap();
        writer.put("new", &[2; 128]).unwrap();
        writer.flush().unwrap();
        cache.flush().unwrap();
        assert_eq!(cache.get("new").unwrap(), Some(vec![2; 128]));
        assert_eq!(cache.get("old").unwrap(), None);
    }

    #[test]
    fn a_stale_miss_cannot_erase_a_restored_payload_with_the_same_digest() {
        let temp = tempfile::tempdir().unwrap();
        let writer = ImageCache::open(temp.path(), DEFAULT_CACHE_MAX_MB).unwrap();
        let data = vec![1; 128];
        writer.put("image", &data).unwrap();
        writer.flush().unwrap();
        let reader = ImageCache::open(temp.path(), DEFAULT_CACHE_MAX_MB).unwrap();
        fs::remove_file(payload_path(temp.path(), &hex(&Sha256::digest(&data)))).unwrap();
        assert_eq!(reader.get("image").unwrap(), None);
        writer.put("image", &data).unwrap();
        writer.flush().unwrap();
        reader.flush().unwrap();
        assert_eq!(reader.get("image").unwrap(), Some(data));
    }

    #[test]
    fn copying_changed_bytes_cannot_publish_a_mismatched_cache_payload() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let target = temp.path().join("target");
        let expected = hex(&Sha256::digest([1; 128]));
        fs::write(&source, [2; 128]).unwrap();
        assert!(copy_verified_payload(&source, &target, &expected, MAX_PAYLOAD_BYTES).is_err());
        assert!(!target.exists());
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }

    fn root() -> PathBuf {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("cyoa-image-cache-{}-{id}", std::process::id()))
    }

    #[test]
    fn flushing_a_stale_miss_keeps_the_newer_payload() {
        let temp = tempfile::tempdir().unwrap();
        let url = "https://example.test/image";
        let writer = ImageCache::open(temp.path(), DEFAULT_CACHE_MAX_MB).unwrap();
        let old = vec![1; 128];
        let new = vec![2; 128];
        writer.put(url, &old).unwrap();
        writer.flush().unwrap();
        let reader = ImageCache::open(temp.path(), DEFAULT_CACHE_MAX_MB).unwrap();

        writer.put(url, &new).unwrap();
        writer.flush().unwrap();
        let old_digest = hex(&Sha256::digest(&old));
        fs::remove_file(payload_path(temp.path(), &old_digest)).unwrap();
        assert_eq!(reader.get(url).unwrap(), None);
        reader.flush().unwrap();
        assert_eq!(reader.get(url).unwrap(), Some(new.clone()));
        let reopened = ImageCache::open(temp.path(), DEFAULT_CACHE_MAX_MB).unwrap();
        assert_eq!(reopened.get(url).unwrap(), Some(new));
    }

    #[test]
    fn put_get_flush_reopen_and_stats() {
        let root = root();
        let cache = ImageCache::open(&root, DEFAULT_CACHE_MAX_MB).expect("open");
        let data = vec![7; 128];
        assert!(!cache.put("small", &[1; 10]).expect("small put"));
        assert!(cache.put("https://example.test/a", &data).expect("put"));
        cache.flush().expect("flush");
        let reopened = ImageCache::open(&root, DEFAULT_CACHE_MAX_MB).expect("reopen");
        assert_eq!(
            reopened.get("https://example.test/a").expect("get"),
            Some(data)
        );
        assert_eq!(reopened.stats().entries, 1);
        assert_eq!(reopened.stats().size_bytes, 128);
        fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    fn concurrent_identical_payloads_never_fail() {
        let root = root();
        let cache =
            std::sync::Arc::new(ImageCache::open(&root, DEFAULT_CACHE_MAX_MB).expect("open"));
        let data = vec![9u8; 512 * 1024];
        let src = root.join("src.bin");
        fs::write(&src, &data).expect("src");
        let handles: Vec<_> = (0..16)
            .map(|i| {
                let cache = cache.clone();
                let data = data.clone();
                let src = src.clone();
                std::thread::spawn(move || {
                    let mut errors = Vec::new();
                    for round in 0..20 {
                        let url = format!("https://example.test/{i}/{round}");
                        let r = if (i + round) % 2 == 0 {
                            cache.put(&url, &data).map(|_| ())
                        } else {
                            cache.put_file(&url, &src).map(|_| ())
                        };
                        if let Err(e) = r {
                            errors.push(e.to_string());
                        }
                        let _ = cache.get(&url);
                    }
                    errors
                })
            })
            .collect();
        let errors: Vec<String> = handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn put_file_matches_put_and_skips_small_files() {
        let root_a = root();
        let root_b = root();
        let a = ImageCache::open(&root_a, DEFAULT_CACHE_MAX_MB).expect("open a");
        let b = ImageCache::open(&root_b, DEFAULT_CACHE_MAX_MB).expect("open b");
        let data: Vec<u8> = (0..150_000u32).map(|i| (i % 7) as u8).collect();
        let src = root_b.join("src.bin");
        fs::write(&src, &data).expect("write src");
        let small = root_b.join("small.bin");
        fs::write(&small, [1u8; 10]).expect("write small");
        assert!(a.put("u", &data).expect("put"));
        assert!(b.put_file("u", &src).expect("put_file"));
        assert!(b.put_file("u", &src).expect("put_file existing"));
        assert!(!b.put_file("s", &small).expect("small put_file"));
        assert_eq!(b.get("u").expect("get"), Some(data));
        assert_eq!(lock(&a.state).index, lock(&b.state).index);
        fs::remove_dir_all(root_a).expect("cleanup a");
        fs::remove_dir_all(root_b).expect("cleanup b");
    }

    #[test]
    fn tampered_payload_is_a_miss_and_dropped() {
        let root = root();
        let cache = ImageCache::open(&root, DEFAULT_CACHE_MAX_MB).expect("open");
        let data = vec![9; 100];
        cache.put("u", &data).expect("put");
        let digest = hex(&Sha256::digest(&data));
        fs::write(payload_path(&root, &digest), b"tampered").expect("tamper");
        assert_eq!(cache.get("u").expect("get"), None);
        assert_eq!(cache.stats().entries, 0);
        fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    fn corrupt_index_loads_as_empty() {
        let root = root();
        fs::create_dir_all(&root).expect("dir");
        fs::write(root.join(INDEX_FILE), "{").expect("corrupt");
        let cache = ImageCache::open(&root, DEFAULT_CACHE_MAX_MB).expect("open");
        assert_eq!(cache.stats().entries, 0);
        fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    fn clear_removes_payloads_and_writes_empty_index() {
        let root = root();
        let cache = ImageCache::open(&root, DEFAULT_CACHE_MAX_MB).expect("open");
        cache.put("a", &[1; 70]).expect("put a");
        cache.put("b", &[2; 70]).expect("put b");
        assert_eq!(cache.clear().expect("clear"), 2);
        assert_eq!(
            fs::read_to_string(root.join(INDEX_FILE)).expect("index"),
            "{}"
        );
        cache.flush().expect("flush after clear");
        assert_eq!(
            fs::read_to_string(root.join(INDEX_FILE)).expect("index"),
            "{}"
        );
        fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    fn reopening_with_lower_limit_evicts_existing_payloads() {
        let root = root();
        let cache = ImageCache::open(&root, 2).expect("open at 2 MB");
        cache.put("a", &vec![1; 700 * 1024]).expect("put a");
        cache.put("b", &vec![2; 700 * 1024]).expect("put b");
        cache.flush().expect("flush initial cache");
        assert!(cache.stats().size_bytes > 1024 * 1024);

        let smaller = ImageCache::open(&root, 1).expect("reopen at 1 MB");
        smaller.enforce_limit().expect("enforce smaller limit");

        assert!(smaller.stats().size_bytes <= 1024 * 1024);
        assert_eq!(load_index(&root.join(INDEX_FILE)).len(), 1);
        fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    fn cache_hits_refresh_lru_order() {
        let root = root();
        let cache = ImageCache::open(&root, 1).expect("open 1 MB");
        let (a, b, c) = (
            vec![1u8; 400 * 1024],
            vec![2u8; 400 * 1024],
            vec![3u8; 400 * 1024],
        );
        cache.put("a", &a).expect("put a");
        cache.put("b", &b).expect("put b");
        // Age both payloads so eviction order is deterministic, then use `a`.
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        for data in [&a, &b] {
            let path = payload_path(&root, &hex(&Sha256::digest(data)));
            let file = fs::OpenOptions::new()
                .write(true)
                .open(path)
                .expect("open payload");
            file.set_modified(old).expect("age payload");
        }
        assert!(cache.get("a").expect("get a").is_some());
        cache.put("c", &c).expect("put c");
        assert!(
            cache.get("a").expect("get a again").is_some(),
            "recently used entry was evicted"
        );
        assert!(
            cache.get("b").expect("get b").is_none(),
            "least recently used entry should be evicted"
        );
        fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    fn unchanged_flush_does_not_rewrite_index() {
        let root = root();
        let cache = ImageCache::open(&root, DEFAULT_CACHE_MAX_MB).expect("open");
        cache.put("url", &[3; 64]).expect("put");
        cache.flush().expect("first flush");
        let before = fs::metadata(root.join(INDEX_FILE))
            .expect("meta")
            .modified()
            .expect("mtime");
        std::thread::sleep(std::time::Duration::from_millis(20));
        cache.flush().expect("unchanged flush");
        let after = fs::metadata(root.join(INDEX_FILE))
            .expect("meta")
            .modified()
            .expect("mtime");
        assert_eq!(before, after);
        fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    fn index_format_matches_python_sort_keys_compact() {
        let mut index = BTreeMap::new();
        index.insert("b\u{e9}".to_owned(), "a".repeat(64));
        index.insert("a\"".to_owned(), "b".repeat(64));
        // json.dumps({...}, ensure_ascii=False, sort_keys=True)
        let expected = format!(
            "{{\"a\\\"\": \"{}\", \"b\u{e9}\": \"{}\"}}",
            "b".repeat(64),
            "a".repeat(64)
        );
        let mut bytes = Vec::new();
        write_index(&mut bytes, &index).expect("write");
        assert_eq!(bytes, expected.as_bytes());
    }
}
