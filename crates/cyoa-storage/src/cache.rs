//! Port of `storage/cache.py` (content-addressed image cache). Flushing is explicit;
//! the Python background coalescing writer becomes a caller-owned task (F-008).
use crate::atomic_io::{AtomicWriteError, atomic_copy_file, atomic_write_bytes, atomic_write_text};
use cyoa_core::paths::is_link_or_junction;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use thiserror::Error;

const INDEX_FILE: &str = "index.json";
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
    #[error("image cache generation overflow")]
    GenerationOverflow,
}

#[derive(Debug, Default)]
struct State {
    index: BTreeMap<String, String>,
    dirty: BTreeMap<String, String>,
    removed: BTreeSet<String>,
    generation: u64,
    flushed_generation: u64,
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
    let Ok(text) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let Ok(serde_json::Value::Object(object)) = serde_json::from_str::<serde_json::Value>(&text)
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
fn index_text(index: &BTreeMap<String, String>) -> Result<String, serde_json::Error> {
    let mut fields = Vec::with_capacity(index.len());
    for (url, digest) in index {
        fields.push(format!(
            "{}: {}",
            serde_json::to_string(url)?,
            serde_json::to_string(digest)?
        ));
    }
    Ok(format!("{{{}}}", fields.join(", ")))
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
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        hash.update(&chunk[..count]);
        bytes.extend_from_slice(&chunk[..count]);
        if bytes.len() as u64 > MAX_PAYLOAD_BYTES {
            // A replaced/corrupt payload cannot match; stop before it
            // exhausts memory.
            return Ok(None);
        }
    }
    Ok((hex(&hash.finalize()) == expected).then_some(bytes))
}

/// Streamed SHA-256 hex digest of a file.
fn hash_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut chunk = [0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        hash.update(&chunk[..count]);
    }
    Ok(hex(&hash.finalize()))
}

impl ImageCache {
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
        if bytes.len() < 64 || bytes.len() as u64 > MAX_PAYLOAD_BYTES {
            return Ok(false);
        }
        let digest = hex(&Sha256::digest(bytes));
        let target = payload_path(&self.root, &digest);
        if let Some(folder) = target.parent() {
            if is_link_or_junction(folder) {
                return Err(ImageCacheError::LinkedRoot);
            }
            fs::create_dir_all(folder)?;
        }
        let existing = match settle(|| read_verified(&target, &digest)) {
            Ok(value) => value.is_some(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.into()),
        };
        if !existing
            && let Err(error) = place(
                || atomic_write_bytes(&target, bytes).map(|_| ()),
                || matches!(read_verified(&target, &digest), Ok(Some(_))),
            )
        {
            // Two identical payloads (different URLs) can race to the same
            // content-addressed file; on Windows the losing rename fails.
            // That is success when the winner already wrote the same bytes.
            return Err(error.into());
        }
        self.record(url, digest)?;
        Ok(true)
    }

    /// Like [`put`](Self::put) for a payload already on disk; hashes and copies
    /// in bounded chunks so the body is never fully loaded into memory.
    pub fn put_file(&self, url: &str, source: &Path) -> Result<bool, ImageCacheError> {
        let size = fs::metadata(source)?.len();
        if !(64..=MAX_PAYLOAD_BYTES).contains(&size) {
            return Ok(false);
        }
        let digest = settle(|| hash_file(source))?;
        let target = payload_path(&self.root, &digest);
        if let Some(folder) = target.parent() {
            if is_link_or_junction(folder) {
                return Err(ImageCacheError::LinkedRoot);
            }
            fs::create_dir_all(folder)?;
        }
        let existing = !is_link_or_junction(&target)
            && match settle(|| hash_file(&target)) {
                Ok(found) => found == digest,
                Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                Err(error) => return Err(error.into()),
            };
        if !existing
            && let Err(error) = place(
                || atomic_copy_file(source, &target).map(|_| ()),
                || hash_file(&target).is_ok_and(|found| found == digest),
            )
        {
            return Err(error.into());
        }
        self.record(url, digest)?;
        Ok(true)
    }

    fn record(&self, url: &str, digest: String) -> Result<(), ImageCacheError> {
        {
            let mut state = lock(&self.state);
            state.index.insert(url.to_owned(), digest.clone());
            state.dirty.insert(url.to_owned(), digest);
            state.removed.remove(url);
        }
        self.evict_to_limit()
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
            state.removed.insert(url.to_owned());
        }
    }

    /// Persist only changed URLs (merged into the on-disk index); unchanged flush does no I/O.
    pub fn flush(&self) -> Result<(), ImageCacheError> {
        let _io = lock(&self.io_lock);
        let mut state = lock(&self.state);
        let generation = state.generation;
        let force_replace = generation > state.flushed_generation;
        if state.dirty.is_empty() && state.removed.is_empty() && !force_replace {
            return Ok(());
        }
        // Another app instance may flush the same index: merge and write
        // under a cross-process lock so neither drops the other's entries.
        let _file_lock = crate::atomic_io::lock_sibling(&self.root.join(INDEX_FILE))?;
        let index_path = self.root.join(INDEX_FILE);
        // A transient read failure (sharing violation, permissions) must not
        // look like an empty index: replacing it would erase every other
        // instance's mappings. Try again on the next flush instead.
        if !force_replace
            && let Err(e) = fs::read(&index_path)
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e.into());
        }
        let mut merged = if force_replace {
            state.index.clone()
        } else {
            load_index(&index_path)
        };
        if !force_replace {
            merged.extend(state.dirty.iter().map(|(k, v)| (k.clone(), v.clone())));
            for url in &state.removed {
                merged.remove(url);
            }
        }
        atomic_write_text(self.root.join(INDEX_FILE), &index_text(&merged)?)?;
        let flushed: Vec<String> = state
            .dirty
            .iter()
            .filter(|(url, digest)| state.index.get(*url) == Some(*digest))
            .map(|(url, _)| url.clone())
            .collect();
        for url in flushed {
            state.dirty.remove(&url);
        }
        let State { index, removed, .. } = &mut *state;
        removed.retain(|url| index.contains_key(url));
        state.flushed_generation = state.flushed_generation.max(generation);
        Ok(())
    }

    /// Enforce the configured limit against payloads already in the cache and
    /// persist the updated index. Opening a cache with a smaller limit alone
    /// does not evict existing payloads.
    pub fn enforce_limit(&self) -> Result<(), ImageCacheError> {
        self.evict_to_limit()?;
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
        let mut files = Vec::new();
        if !self.root.exists() {
            return Ok(files);
        }
        for bucket in fs::read_dir(&self.root)? {
            let bucket = bucket?;
            if !bucket.file_type()?.is_dir() || is_link_or_junction(&bucket.path()) {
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
                if !valid_digest(&name)
                    || !name
                        .starts_with(&*bucket.file_name().to_string_lossy().to_ascii_lowercase())
                {
                    continue;
                }
                let metadata = entry.metadata()?;
                let modified = metadata.modified().unwrap_or(std::time::UNIX_EPOCH);
                files.push((modified, entry.path(), metadata.len()));
            }
        }
        Ok(files)
    }

    /// Delete cache payloads and reset the index (bumps the generation fence).
    pub fn clear(&self) -> Result<usize, ImageCacheError> {
        if is_link_or_junction(&self.root) {
            return Err(ImageCacheError::LinkedRoot);
        }
        let _io = lock(&self.io_lock);
        let mut count = 0;
        for (_, path, _) in self.payload_files()? {
            match fs::remove_file(&path) {
                Ok(()) => count += 1,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            if let Some(parent) = path.parent() {
                let _ = fs::remove_dir(parent);
            }
        }
        let mut state = lock(&self.state);
        state.index.clear();
        state.dirty.clear();
        state.removed.clear();
        state.generation = state
            .generation
            .checked_add(1)
            .ok_or(ImageCacheError::GenerationOverflow)?;
        atomic_write_text(self.root.join(INDEX_FILE), "{}")?;
        state.flushed_generation = state.generation;
        Ok(count)
    }

    /// Evict oldest payloads (by mtime, then path) until total size fits the limit.
    fn evict_to_limit(&self) -> Result<(), ImageCacheError> {
        let mut files = self.payload_files()?;
        let mut total: u64 = files.iter().map(|f| f.2).sum();
        if total <= self.limit_bytes {
            return Ok(());
        }
        files.sort_by(|left, right| (left.0, &left.1).cmp(&(right.0, &right.1)));
        let mut evicted = BTreeSet::new();
        for (_, path, size) in files {
            if total <= self.limit_bytes {
                break;
            }
            match fs::remove_file(&path) {
                Ok(()) => {
                    total = total.saturating_sub(size);
                    if let Some(digest) = path.file_name().and_then(|name| name.to_str()) {
                        evicted.insert(digest.to_owned());
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        let mut state = lock(&self.state);
        let urls: Vec<String> = state
            .index
            .iter()
            .filter(|(_, digest)| evicted.contains(*digest))
            .map(|(url, _)| url.clone())
            .collect();
        for url in urls {
            state.index.remove(&url);
            state.dirty.remove(&url);
            state.removed.insert(url);
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    fn root() -> PathBuf {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("cyoa-image-cache-{}-{id}", std::process::id()))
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
        assert_eq!(index_text(&index).expect("text"), expected);
    }
}
