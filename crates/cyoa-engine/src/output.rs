use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use thiserror::Error;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
const DENSE_EXTENSIONS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".jxl", ".mp3", ".aac", ".m4a", ".ogg",
    ".opus", ".flac", ".mp4", ".webm", ".woff", ".woff2",
];

#[derive(Debug, Error)]
pub enum OutputError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("atomic write error: {0}")]
    Atomic(#[from] cyoa_storage::atomic_io::AtomicWriteError),
    #[error("ZIP error: {0}")]
    Zip(#[from] zip::result::ZipError),
}

pub use crate::localize::clean_url_path_component;

/// `tldextract.extract(url).subdomain` (default: ICANN suffixes only), first label.
pub fn get_first_subdomain(raw_url: &str) -> String {
    let parsed = crate::localize::py_urlparse(raw_url);
    let host = crate::localize::py_hostname(parsed.netloc);
    let host = host.trim_end_matches('.');
    if host.is_empty() || host.parse::<std::net::IpAddr>().is_ok() {
        return String::new();
    }
    let labels: Vec<&str> = host.split('.').collect();
    // Number of labels in the ICANN public suffix (0 when unknown, like tldextract).
    let mut suffix_labels = 0;
    let mut probe = host.to_owned();
    while let Some(sfx) = psl::suffix(probe.as_bytes()) {
        let text = String::from_utf8_lossy(sfx.as_bytes()).into_owned();
        match sfx.typ() {
            Some(psl::Type::Icann) => {
                suffix_labels = text.split('.').count();
                break;
            }
            Some(psl::Type::Private) => match text.split_once('.') {
                Some((_, rest)) => probe = rest.to_owned(),
                None => break,
            },
            None => break,
        }
    }
    // tldextract: registrable domain is one label left of the suffix.
    let domain_and_suffix = suffix_labels + 1;
    if labels.len() <= domain_and_suffix {
        return String::new();
    }
    labels[0].to_owned()
}

/// Port of `_build_output_name`.
pub fn build_output_name(raw_url: &str) -> String {
    const GENERIC: &[&str] = &[
        "cyoa", "assets", "asset", "images", "files", "pages", "index", "www", "web", "site",
        "game", "viewer", "view", "public", "static", "v1", "v2", "v3", "v4", "v5", "beta", "test",
        "demo", "page", "cyoas",
    ];
    // Python urlsplit removes \t\r\n anywhere and lstrips C0 controls/space.
    let cleaned: String = raw_url
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let raw_url = cleaned.trim_start_matches(|c: char| c <= '\u{20}');
    let parsed = crate::localize::py_urlparse(raw_url);
    let parts: Vec<&str> = parsed
        .path
        .trim_matches('/')
        .split('/')
        .filter(|p| !p.is_empty())
        .collect();
    // The page file is not part of the game's name: `cyoa/index.html` is
    // `cyoa` and `World.html` is `World`, so outputs are not called
    // `..._index.html.json`.
    let mut parts = parts;
    if let Some(last) = parts.last().copied() {
        let lower = last.to_ascii_lowercase();
        if matches!(lower.as_str(), "index.html" | "index.htm" | "index.php") {
            parts.pop();
        } else if let Some(stem) = [".html", ".htm"]
            .iter()
            .find_map(|ext| {
                lower
                    .ends_with(ext)
                    .then(|| &last[..last.len() - ext.len()])
            })
            .filter(|stem| !stem.is_empty())
        {
            *parts.last_mut().unwrap_or(&mut "") = stem;
        }
    }
    let sub = get_first_subdomain(raw_url);
    let sub_ok = !sub.is_empty() && !matches!(sub.to_lowercase().as_str(), "www" | "neocities");
    if !parts.is_empty() {
        let full = parts
            .iter()
            .take(3)
            .map(|p| clean_url_path_component(p))
            .collect::<Vec<_>>()
            .join("_");
        // Leave room for the archive suffix and its lock file even when the
        // URL contains several long, multibyte path segments.
        let char_end = full.char_indices().nth(150).map_or(full.len(), |(i, _)| i);
        let bounded = truncate_bytes(&full[..char_end], MAX_NAME_BYTES);
        let full = if bounded.len() < full.len() {
            bounded.trim_end_matches(['.', ' ', '_'])
        } else {
            bounded
        };
        if !GENERIC.contains(&full.to_lowercase().trim_matches('_')) && full.chars().count() > 1 {
            return full.to_owned();
        }
        if sub_ok {
            return if full.is_empty() {
                clean_url_path_component(&sub)
            } else {
                format!("{}_{full}", clean_url_path_component(&sub))
            };
        }
    }
    if sub_ok {
        return clean_url_path_component(&sub);
    }
    let host = crate::localize::py_hostname(parsed.netloc);
    match host.split('.').next() {
        Some(d) if !d.is_empty() => clean_url_path_component(d),
        _ => "downloaded_cyoa".to_owned(),
    }
}

/// Longest final filename component we publish (bytes); most filesystems cap at 255.
const MAX_NAME_BYTES: usize = 200;

fn truncate_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Candidate names in `_available_output_path` order: `name`, `stem_1.ext`, `stem_2.ext`, …
/// Only over-long names are shortened (Python has no limit; normal names are identical).
fn output_candidates(filename: &str) -> impl Iterator<Item = String> {
    let safe: String = filename
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let safe = safe.trim_end_matches(['.', ' ']);
    let safe = if safe.is_empty() {
        "download".to_owned()
    } else if cyoa_core::paths::is_windows_reserved_basename(safe) {
        format!("_{safe}")
    } else {
        safe.to_owned()
    };
    let (stem, ext) = match safe.rfind('.') {
        Some(i) if i > 0 && safe.len() - i <= 32 => (safe[..i].to_owned(), safe[i..].to_owned()),
        _ => (safe.clone(), String::new()),
    };
    (0u64..).map(move |n| {
        let tail = if n == 0 {
            ext.clone()
        } else {
            format!("_{n}{ext}")
        };
        let budget = MAX_NAME_BYTES.saturating_sub(tail.len());
        let prefix = truncate_bytes(&stem, budget).trim_end_matches(['.', ' ']);
        format!("{prefix}{tail}")
    })
}

/// Port of `_available_output_path` (first free candidate). Advisory only: use
/// [`publish_no_clobber`] to actually create the file without a TOCTOU race.
pub fn available_output_path(filename: &str, directory: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(directory)?;
    Ok(output_candidates(filename)
        .map(|n| directory.join(n))
        .find(|p| !p.exists())
        .unwrap_or_else(|| directory.join(filename)))
}

/// A temp file this process created; removed on drop unless published.
struct OwnedTemp(PathBuf);

impl Drop for OwnedTemp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn create_owned_temp(directory: &Path) -> io::Result<(OwnedTemp, File)> {
    loop {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!(".cyoa-out.{}.{id}.part", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((OwnedTemp(path), file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

fn check_cancelled(cancelled: &dyn Fn() -> bool) -> io::Result<()> {
    if cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Output cancelled",
        ));
    }
    Ok(())
}

pub(crate) fn copy_cancellable(
    source: &mut impl Read,
    target: &mut impl Write,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<u64> {
    let mut buffer = [0; 64 * 1024];
    let mut written = 0;
    loop {
        check_cancelled(cancelled)?;
        let n = source.read(&mut buffer)?;
        if n == 0 {
            return Ok(written);
        }
        target.write_all(&buffer[..n])?;
        written += n as u64;
    }
}

fn no_free_output_name() -> io::Error {
    io::Error::new(io::ErrorKind::AlreadyExists, "no free output file name")
}

fn publish_copy(
    source: &Path,
    directory: &Path,
    targets: impl Iterator<Item = PathBuf>,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<PathBuf> {
    let (temp, mut out) = create_owned_temp(directory)?;
    copy_cancellable(&mut File::open(source)?, &mut out, cancelled)?;
    out.sync_all()?;
    drop(out);
    for target in targets {
        check_cancelled(cancelled)?;
        // Reserve the name only after the copy is complete. Rename replaces the
        // empty reservation we own, while concurrent publishers skip it.
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(reservation) => drop(reservation),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
        let published = check_cancelled(cancelled).and_then(|()| fs::rename(&temp.0, &target));
        if let Err(e) = published {
            let _ = fs::remove_file(&target);
            return Err(e);
        }
        return Ok(target);
    }
    Err(no_free_output_name())
}

/// Write via `fill` into an owned temp file, then publish it under the first free
/// candidate name without replacing existing output. Concurrent writers each
/// get a distinct name.
pub fn publish_no_clobber(
    filename: &str,
    directory: &Path,
    fill: impl FnOnce(File) -> io::Result<File>,
) -> io::Result<PathBuf> {
    publish_no_clobber_cancellable(filename, directory, fill, &|| false)
}

fn publish_no_clobber_cancellable(
    filename: &str,
    directory: &Path,
    fill: impl FnOnce(File) -> io::Result<File>,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<PathBuf> {
    fs::create_dir_all(directory)?;
    let (temp, file) = create_owned_temp(directory)?;
    let file = fill(file)?;
    file.sync_all()?;
    drop(file);
    let mut targets = output_candidates(filename)
        .take(100_000)
        .map(|name| directory.join(name));
    while let Some(target) = targets.next() {
        check_cancelled(cancelled)?;
        match fs::hard_link(&temp.0, &target) {
            Ok(()) => return Ok(target),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                return publish_copy(
                    &temp.0,
                    directory,
                    std::iter::once(target).chain(targets),
                    cancelled,
                );
            }
        }
    }
    Err(no_free_output_name())
}

pub fn save_embedded_json(
    content: &str,
    filename: &str,
    directory: &Path,
) -> Result<PathBuf, OutputError> {
    Ok(publish_no_clobber(filename, directory, |mut f| {
        f.write_all(content.as_bytes())?;
        Ok(f)
    })?)
}

/// Publish a copy of an existing file (streamed) without clobbering.
pub fn save_file_no_clobber(
    source: &Path,
    filename: &str,
    directory: &Path,
) -> Result<PathBuf, OutputError> {
    Ok(publish_no_clobber(filename, directory, |mut f| {
        io::copy(&mut File::open(source)?, &mut f)?;
        Ok(f)
    })?)
}

/// Reject ZIP entry names that could escape an extraction directory.
fn safe_entry_name(name: &str) -> bool {
    // Produce archives that the strict extraction path can safely reopen.
    !name.contains('\\') && cyoa_core::paths::safe_archive_rel_path(name, false).is_ok()
}

fn files_sorted(root: &Path, cancelled: &dyn Fn() -> bool) -> io::Result<Vec<PathBuf>> {
    let mut pending = vec![root.to_path_buf()];
    let mut files = Vec::new();
    while let Some(path) = pending.pop() {
        check_cancelled(cancelled)?;
        let kind = fs::symlink_metadata(&path)?.file_type();
        if kind.is_symlink() || (kind.is_dir() && cyoa_core::paths::is_link_or_junction(&path)) {
            continue;
        }
        if kind.is_dir() {
            if path != root && is_site_lock_directory(&path) {
                continue;
            }
            let mut children = Vec::new();
            for entry in fs::read_dir(&path)? {
                check_cancelled(cancelled)?;
                children.push(entry?.path());
            }
            children.sort_unstable();
            pending.extend(children.into_iter().rev());
        } else if kind.is_file() {
            files.push(path);
        }
    }
    Ok(files)
}

fn zip_method(path: &Path) -> CompressionMethod {
    let dense = path
        .extension()
        .map(|v| format!(".{}", v.to_string_lossy().to_ascii_lowercase()));
    if !dense
        .as_deref()
        .is_some_and(|ext| DENSE_EXTENSIONS.contains(&ext))
    {
        return CompressionMethod::Deflated;
    }
    let Ok(meta) = fs::metadata(path) else {
        return CompressionMethod::Deflated;
    };
    if meta.len() < 128 * 1024 {
        return CompressionMethod::Deflated;
    }
    let Ok(mut file) = File::open(path) else {
        return CompressionMethod::Deflated;
    };
    let mut head = vec![0; 64 * 1024];
    if file.read_exact(&mut head).is_err() {
        return CompressionMethod::Deflated;
    }
    if file.seek(io::SeekFrom::End(-64 * 1024)).is_err() {
        return CompressionMethod::Deflated;
    }
    let mut tail = vec![0; 64 * 1024];
    if file.read_exact(&mut tail).is_err() {
        return CompressionMethod::Deflated;
    }
    let compressed_len = |sample: &[u8]| {
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        if encoder.write_all(sample).is_err() {
            return sample.len();
        }
        encoder
            .finish()
            .map(|bytes| bytes.len())
            .unwrap_or(sample.len())
    };
    let sampled = head.len() + tail.len();
    let compressed = compressed_len(&head) + compressed_len(&tail);
    if sampled > 0 && compressed as f64 >= sampled as f64 * 0.98 {
        CompressionMethod::Stored
    } else {
        CompressionMethod::Deflated
    }
}

/// Create a ZIP with sorted, validated relative names, published without clobbering.
pub fn zip_package(
    folder: &Path,
    filename: &str,
    directory: &Path,
) -> Result<PathBuf, OutputError> {
    zip_package_cancellable(folder, filename, directory, &|| false)
}

/// `zip_package` that stops between entries once `cancelled()` is true; the
/// partial temp file is discarded and nothing is published.
pub fn zip_package_cancellable(
    folder: &Path,
    filename: &str,
    directory: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<PathBuf, OutputError> {
    zip_package_inner(folder, filename, directory, cancelled, false)
}

fn zip_package_inner(
    folder: &Path,
    filename: &str,
    directory: &Path,
    cancelled: &dyn Fn() -> bool,
    skip_incomplete_marker: bool,
) -> Result<PathBuf, OutputError> {
    check_cancelled(cancelled)?;
    if !folder.is_dir() || cyoa_core::paths::is_link_or_junction(folder) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Not a directory: {}", folder.display()),
        )
        .into());
    }
    let paths = files_sorted(folder, cancelled)?;
    let mut entries = Vec::with_capacity(paths.len());
    let marker = folder.join(INCOMPLETE_MARKER);
    for path in paths {
        if skip_incomplete_marker && path == marker {
            continue;
        }
        let relative = path
            .strip_prefix(folder)
            .map_err(|_| io::Error::other("entry outside package folder"))?
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if !safe_entry_name(&relative) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unsafe ZIP entry name: {relative}"),
            )
            .into());
        }
        entries.push((relative, path));
    }
    let mut zip_err = None;
    let fill_zip = |file| {
        let mut archive = ZipWriter::new(file);
        let res = (|| -> Result<(), OutputError> {
            let mut buf = vec![0u8; 1 << 20];
            for (relative, path) in &entries {
                if cancelled() {
                    return Err(io::Error::new(io::ErrorKind::Interrupted, "ZIP cancelled").into());
                }
                // ZIP64 near 4 GiB (the writer refuses otherwise); the margin covers
                // DEFLATE growing an incompressible member past the limit.
                let large =
                    fs::metadata(path).is_ok_and(|m| m.len() >= u64::from(u32::MAX) - (64 << 20));
                let options = SimpleFileOptions::default()
                    .compression_method(zip_method(path))
                    .large_file(large);
                archive.start_file(relative.as_str(), options)?;
                // Check for cancel between chunks, not only between members.
                let mut src = File::open(path)?;
                loop {
                    let n = io::Read::read(&mut src, &mut buf)?;
                    if n == 0 {
                        break;
                    }
                    if cancelled() {
                        return Err(
                            io::Error::new(io::ErrorKind::Interrupted, "ZIP cancelled").into()
                        );
                    }
                    io::Write::write_all(&mut archive, &buf[..n])?;
                }
            }
            // A cancel during the last (large) entry must still stop publication.
            if cancelled() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "ZIP cancelled").into());
            }
            Ok(())
        })();
        if let Err(e) = res {
            let msg = e.to_string();
            zip_err = Some(e);
            return Err(io::Error::other(msg));
        }
        // sync_all needs a writable handle on Windows (FlushFileBuffers); the
        // publisher syncs the returned writer handle.
        archive.finish().map_err(io::Error::other)
    };
    let published = publish_no_clobber_cancellable(filename, directory, fill_zip, cancelled);
    match (published, zip_err) {
        (Ok(p), _) => Ok(p),
        (Err(_), Some(e)) => Err(e),
        (Err(e), None) => Err(e.into()),
    }
}

/// Written into a website folder while it downloads and removed when the
/// download finishes; a folder that still has it was interrupted.
pub const INCOMPLETE_MARKER: &str = ".cyoa_download_incomplete";
const INCOMPLETE_MESSAGE: &str =
    "This download did not finish. Download it again to complete it.\n";
const SITE_LOCK_DIR: &str = ".cyoa-site-locks";

pub(crate) fn is_site_lock_directory(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(SITE_LOCK_DIR))
}

/// The lock lives outside the archive so restarting or zipping can leave its
/// inode intact. The OS releases it if the process exits, including on a crash.
#[derive(Clone)]
pub(crate) struct SiteFolder {
    path: PathBuf,
    _lock: Arc<File>,
    pub(crate) checkpoint: Option<Arc<cyoa_storage::archive_checkpoint::ArchiveCheckpoint>>,
    pub(crate) resume_assets: Arc<BTreeMap<String, ResumeAsset>>,
}

#[derive(Clone, Debug)]
pub(crate) struct ResumeAsset {
    pub local: String,
    pub kind: String,
    pub effective_url: String,
    pub size: u64,
}

impl SiteFolder {
    pub(crate) fn claim(base: &Path, url: &str, mode: &str) -> io::Result<Self> {
        Self::claim_with_checkpoint(base, url, mode, None)
    }

    pub(crate) fn claim_with_checkpoint(
        base: &Path,
        url: &str,
        mode: &str,
        checkpoint: Option<(&Path, &str)>,
    ) -> io::Result<Self> {
        let base = std::path::absolute(base)?;
        let parent = base
            .parent()
            .ok_or_else(|| io::Error::other("Missing output parent"))?;
        let name = base
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| io::Error::other("Invalid site folder name"))?;
        let url = url::Url::parse(url).map_or_else(|_| url.to_owned(), |url| url.to_string());
        let identity = cyoa_storage::resume::resume_job_key(&url, "", mode);
        let marker = format!("{INCOMPLETE_MESSAGE}{identity}\n");
        fs::create_dir_all(parent)?;

        // A suffix can remain after the unsuffixed archive was zipped or moved.
        // Look for interrupted copies before claiming any vacant slot.
        let mut incomplete = Vec::new();
        for entry in fs::read_dir(parent)? {
            let entry = entry?;
            if let Some(suffix) = entry
                .file_name()
                .to_str()
                .and_then(|candidate| site_suffix(name, candidate))
                && is_incomplete(&entry.path())
            {
                incomplete.push((suffix, entry.path()));
            }
        }
        incomplete.sort_unstable();
        for (_, path) in incomplete {
            if let Some(mut site) = Self::try_lock(path)?
                && restartable_site(site.path(), &marker)?
            {
                tracing::info!(
                    "Restarting an interrupted download in {}",
                    site.path().display()
                );
                // Upgrade legacy markers before resetting the folder so a
                // crash mid-cleanup still leaves an identified archive.
                site.write_marker(&marker)?;
                site.open_checkpoint(checkpoint, &url, true);
                let keep = site
                    .resume_assets
                    .values()
                    .map(|asset| site.path.join(&asset.local))
                    .collect::<BTreeSet<_>>();
                clean_interrupted_site(site.path(), &keep)?;
                return Ok(site);
            }
        }
        for path in folder_candidates(&base).take(100_000) {
            let Some(mut site) = Self::try_lock(path)? else {
                continue;
            };
            match fs::create_dir(site.path()) {
                Ok(()) => {
                    if let Err(error) = site.write_marker(&marker) {
                        let _ = fs::remove_dir(site.path());
                        return Err(error);
                    }
                    site.open_checkpoint(checkpoint, &url, false);
                    return Ok(site);
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(no_free_output_name())
    }

    fn open_checkpoint(&mut self, config: Option<(&Path, &str)>, url: &str, resume: bool) {
        use cyoa_storage::archive_checkpoint::ArchiveCheckpoint;

        let Some((root, context)) = config else {
            return;
        };
        match ArchiveCheckpoint::open(&self.path, root, context, resume, url) {
            Ok(checkpoint) => {
                if checkpoint.compatible {
                    let assets = checkpoint.urls("asset").unwrap_or_else(|error| {
                        tracing::warn!("Could not list checkpointed assets: {error}");
                        Vec::new()
                    });
                    self.resume_assets = Arc::new(
                        assets
                            .into_iter()
                            .filter_map(|url| {
                                let record = checkpoint.get("asset", &url).ok()??;
                                if record.get("reusable")?.as_bool() != Some(true) {
                                    return None;
                                }
                                let local = record.get("local")?.as_str()?.to_owned();
                                let kind = record.get("kind")?.as_str()?;
                                if !matches!(kind, "images" | "media" | "fonts") {
                                    return None;
                                }
                                let effective_url =
                                    record.get("effective_url")?.as_str()?.to_owned();
                                let size = record.get("size")?.as_u64()?;
                                Some((
                                    url,
                                    ResumeAsset {
                                        local,
                                        kind: kind.to_owned(),
                                        effective_url,
                                        size,
                                    },
                                ))
                            })
                            .collect(),
                    );
                }
                self.checkpoint = Some(Arc::new(checkpoint));
            }
            Err(error) => tracing::warn!("Website checkpoint unavailable: {error}"),
        }
    }

    pub(crate) fn try_lock(path: PathBuf) -> io::Result<Option<Self>> {
        let path = std::path::absolute(path)?;
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("Missing output parent"))?;
        let mut name = path
            .file_name()
            .ok_or_else(|| io::Error::other("Missing site folder name"))?
            .to_os_string();
        name.push(".lock");
        let lock_dir = parent.join(SITE_LOCK_DIR);
        fs::create_dir_all(&lock_dir)?;
        let lock_path = lock_dir.join(name);
        if [&lock_dir, &lock_path]
            .into_iter()
            .any(|path| cyoa_core::paths::is_link_or_junction(path))
        {
            return Err(io::Error::other(
                "Site lock path must not be a symlink or junction",
            ));
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lock_path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self {
                path,
                _lock: Arc::new(file),
                checkpoint: None,
                resume_assets: Arc::default(),
            })),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(error)) => Err(error),
        }
    }

    pub(crate) fn lock_cancellable(
        path: &Path,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> io::Result<Self> {
        loop {
            check_cancelled(&|| cancel.is_cancelled())?;
            if let Some(lease) = Self::try_lock(path.to_path_buf())? {
                check_cancelled(&|| cancel.is_cancelled())?;
                return Ok(lease);
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }

    fn write_marker(&self, marker: &str) -> io::Result<()> {
        cyoa_storage::atomic_io::atomic_write_text(self.path.join(INCOMPLETE_MARKER), marker)
            .map(|_| ())
            .map_err(io::Error::other)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn finish_checkpoint(&self) {
        if let Some(checkpoint) = &self.checkpoint
            && let Err(error) = checkpoint.finish()
        {
            tracing::warn!("Could not retire website checkpoint: {error}");
        }
    }

    /// A blocking stage can outlive its waiter. Hold a clone until it exits.
    pub(crate) fn spawn_blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Path) -> T + Send + 'static,
    ) -> tokio::task::JoinHandle<T> {
        let site = self.clone();
        tokio::task::spawn_blocking(move || work(site.path()))
    }
}

fn clean_interrupted_site(root: &Path, keep: &BTreeSet<PathBuf>) -> io::Result<()> {
    let marker = root.join(INCOMPLETE_MARKER);
    let mut directories = vec![root.to_path_buf()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            if path == marker || keep.contains(&path) {
                continue;
            }
            if entry.file_type()?.is_dir() && !cyoa_core::paths::is_link_or_junction(&path) {
                if keep
                    .range(path.clone()..)
                    .next()
                    .is_some_and(|asset| asset.starts_with(&path))
                {
                    directories.push(path);
                } else {
                    fs::remove_dir_all(path)?;
                }
            } else if entry.file_type()?.is_symlink() && path.is_dir() && cfg!(windows) {
                fs::remove_dir(path)?;
            } else {
                fs::remove_file(path)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn spawn_site_blocking<T: Send + 'static>(
    site: Option<&SiteFolder>,
    work: impl FnOnce() -> T + Send + 'static,
) -> tokio::task::JoinHandle<T> {
    match site {
        Some(site) => site.spawn_blocking(move |_| work()),
        None => tokio::task::spawn_blocking(work),
    }
}

fn site_suffix(base: &str, candidate: &str) -> Option<u32> {
    #[cfg(windows)]
    let (base, candidate) = (&base.to_lowercase()[..], &candidate.to_lowercase()[..]);
    if base == candidate {
        return Some(0);
    }
    let suffix = candidate.strip_prefix(base)?.strip_prefix('_')?;
    let number: u32 = suffix.parse().ok()?;
    (number > 0 && number.to_string() == suffix).then_some(number)
}

fn restartable_site(path: &Path, expected: &str) -> io::Result<bool> {
    if !is_incomplete(path) {
        return Ok(false);
    }
    let marker = path.join(INCOMPLETE_MARKER);
    if cyoa_core::paths::is_link_or_junction(&marker) {
        return Ok(false);
    }
    // The marker is a short application-owned text file. Limit reads even if
    // an unrelated folder happens to contain a file with the same name.
    let file = match File::open(marker) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    let mut contents = Vec::new();
    file.take(expected.len() as u64 + 1)
        .read_to_end(&mut contents)?;
    Ok(contents == expected.as_bytes() || contents == INCOMPLETE_MESSAGE.as_bytes())
}

/// Whether `folder` holds an interrupted download (see [`INCOMPLETE_MARKER`]).
pub fn is_incomplete(folder: &Path) -> bool {
    !cyoa_core::paths::is_link_or_junction(folder) && folder.join(INCOMPLETE_MARKER).is_file()
}

/// `iccplus._unique_folder`: `base`, else `base_1`, `base_2`, ...
/// An interrupted download of the same name is reused instead of leaving a
/// half-finished copy next to a new `_N` folder.
pub fn unique_folder(base: &Path) -> PathBuf {
    if fs::symlink_metadata(base).is_err() {
        return base.to_path_buf();
    }
    if is_incomplete(base) {
        tracing::info!("Restarting an interrupted download in {}", base.display());
        return base.to_path_buf();
    }
    let mut counter = 1u32;
    loop {
        let mut name = base.as_os_str().to_owned();
        name.push(format!("_{counter}"));
        let candidate = PathBuf::from(name);
        if fs::symlink_metadata(&candidate).is_err() {
            tracing::info!(
                "Output folder collision: {:?} exists → using {:?}",
                base.display().to_string(),
                candidate.display().to_string()
            );
            return candidate;
        }
        counter += 1;
    }
}

/// Atomically claim a fresh folder, keeping existing output untouched.
pub(crate) fn create_unique_folder(base: &Path) -> io::Result<PathBuf> {
    if let Some(parent) = base.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    for candidate in folder_candidates(base).take(100_000) {
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(no_free_output_name())
}

pub(crate) fn folder_candidates(base: &Path) -> impl Iterator<Item = PathBuf> {
    std::iter::once(base.to_path_buf()).chain((1..).map(|suffix| {
        let mut name = base.as_os_str().to_owned();
        name.push(format!("_{suffix}"));
        PathBuf::from(name)
    }))
}

/// `core.output.prepare_clean_output_folder`: never delete existing data; a
/// non-empty folder is moved aside as `<folder>.pre_v46_<timestamp>[_N]`.
pub fn prepare_clean_output_folder(folder: &Path) -> io::Result<()> {
    let target = std::path::absolute(folder)?;
    if fs::symlink_metadata(&target).is_ok() && cyoa_core::paths::is_link_or_junction(&target) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "Output folder must not be a symlink or junction: {}",
                target.display()
            ),
        ));
    }
    if target.is_dir() && is_incomplete(&target) {
        // Our own half-finished output: start it over instead of keeping a
        // backup of something that never worked.
        fs::remove_dir_all(&target)?;
    }
    if target.is_dir() && fs::read_dir(&target)?.next().is_some() {
        let stamp = crate::reports::local_timestamp()
            .replace(['-', ':'], "")
            .replace(' ', "_");
        let mut backup = PathBuf::from(format!("{}.pre_v46_{stamp}", target.display()));
        let mut suffix = 1;
        while fs::symlink_metadata(&backup).is_ok() {
            backup = PathBuf::from(format!("{}.pre_v46_{stamp}_{suffix}", target.display()));
            suffix += 1;
        }
        fs::rename(&target, &backup)?;
        tracing::warn!("Existing output folder preserved as: {}", backup.display());
    } else if target.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Output path is a file: {}", target.display()),
        ));
    }
    fs::create_dir_all(&target)?;
    fs::write(target.join(INCOMPLETE_MARKER), INCOMPLETE_MESSAGE)
}

/// `package._finalize_site_folder`: in ZIP mode write `<file_name>_site.zip`
/// into `directory` (no-clobber, unlike Python's overwrite) and delete the
/// folder; otherwise keep the folder. Returns the ZIP path when created.
pub fn finalize_site_folder(
    site_folder: &Path,
    file_name: &str,
    zip_output: bool,
    directory: &Path,
) -> Result<Option<PathBuf>, OutputError> {
    finalize_site_folder_cancellable(site_folder, file_name, zip_output, directory, &|| false)
}

/// `finalize_site_folder` that aborts the ZIP (keeping the folder) on cancel.
pub fn finalize_site_folder_cancellable(
    site_folder: &Path,
    file_name: &str,
    zip_output: bool,
    directory: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<PathBuf>, OutputError> {
    finalize_site_archive_cancellable(
        site_folder,
        &format!("{file_name}_site.zip"),
        zip_output,
        directory,
        cancelled,
    )
}

pub(crate) fn finalize_site_archive_cancellable(
    site_folder: &Path,
    zip_name: &str,
    zip_output: bool,
    directory: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<PathBuf>, OutputError> {
    check_cancelled(cancelled)?;
    if !zip_output {
        remove_incomplete_marker(site_folder)?;
        tracing::info!("ICC folder kept: {}", site_folder.display());
        return Ok(None);
    }
    // The ZIP must not live inside the folder we are about to delete.
    // Canonicalize the deepest existing ancestor and re-append the missing tail, so a
    // not-yet-created destination like `site/zips` is still compared canonically.
    let norm = |p: &Path| {
        let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        let mut base = abs.as_path();
        let mut tail: Vec<std::ffi::OsString> = Vec::new();
        loop {
            if let Ok(c) = fs::canonicalize(base) {
                // Apply the missing tail lexically: `gap/../zips` is `zips`.
                let mut out = c;
                for s in tail.iter().rev() {
                    match s.to_str() {
                        Some("..") => {
                            out.pop();
                        }
                        Some(".") => {}
                        _ => out.push(s),
                    }
                }
                return out;
            }
            match (base.parent(), base.components().next_back()) {
                (Some(parent), Some(name)) => {
                    tail.push(name.as_os_str().to_os_string());
                    base = parent;
                }
                _ => return abs.clone(),
            }
        }
    };
    if norm(directory).starts_with(norm(site_folder)) {
        return Err(OutputError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "ZIP destination {} is inside the site folder {}",
                directory.display(),
                site_folder.display()
            ),
        )));
    }
    tracing::info!("Zipping → {zip_name}");
    let zip = zip_package_inner(site_folder, zip_name, directory, cancelled, true)?;
    // The ZIP is already published. Clear the marker before cleanup so a
    // retained folder is not mistaken for a download that needs restarting.
    if let Err(e) =
        remove_incomplete_marker(site_folder).and_then(|()| fs::remove_dir_all(site_folder))
    {
        tracing::warn!(
            "Could not clean up {} after zipping: {e}",
            site_folder.display()
        );
    } else {
        tracing::info!("Folder {} deleted after zipping.", site_folder.display());
    }
    Ok(Some(zip))
}

fn remove_incomplete_marker(site_folder: &Path) -> io::Result<()> {
    match fs::remove_file(site_folder.join(INCOMPLETE_MARKER)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn zip_does_not_follow_linked_directories_and_manifest_reports_them() {
        let tmp = tempfile::tempdir().unwrap();
        let site = tmp.path().join("site");
        let outside = tmp.path().join("outside");
        fs::create_dir(&site).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(site.join("index.html"), "site").unwrap();
        fs::write(outside.join("unrelated.txt"), "outside").unwrap();
        let link = site.join("linked");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let result = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&outside)
                .creation_flags(0x08000000)
                .output()
                .unwrap();
            assert!(result.status.success(), "{:?}", result);
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).unwrap();

        let result = zip_package(&site, "site.zip", tmp.path()).unwrap();
        let mut archive = zip::ZipArchive::new(File::open(result).unwrap()).unwrap();
        assert_eq!(archive.len(), 1);
        assert!(archive.by_name("index.html").is_ok());
        assert!(!crate::verify::write_package_manifest(&site).0);
        assert!(!site.join(crate::verify::MANIFEST_NAME).exists());
    }

    #[test]
    fn cancellation_during_zip_enumeration_leaves_no_output() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("site");
        fs::create_dir(&source).unwrap();
        for i in 0..20 {
            fs::write(source.join(format!("{i}.txt")), "content").unwrap();
        }
        let target = tmp.path().join("out");
        let checks = std::cell::Cell::new(0);
        let result = zip_package_cancellable(&source, "site.zip", &target, &|| {
            checks.set(checks.get() + 1);
            checks.get() >= 8
        });
        assert!(
            matches!(result, Err(OutputError::Io(error)) if error.kind() == io::ErrorKind::Interrupted)
        );
        assert!(!target.exists());
    }

    #[test]
    fn coordination_files_are_not_archived_or_checksummed() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("site");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("index.html"), "<html></html>").unwrap();
        let lease = SiteFolder::try_lock(root.join("nested")).unwrap().unwrap();
        assert!(root.join(SITE_LOCK_DIR).join("nested.lock").is_file());

        let zip = zip_package(&root, "site.zip", temp.path()).unwrap();
        let mut archive = zip::ZipArchive::new(File::open(zip).unwrap()).unwrap();
        assert_eq!(archive.len(), 1);
        assert!(archive.by_name("index.html").is_ok());
        assert!(crate::verify::write_package_manifest(&root).0);
        let manifest = fs::read_to_string(root.join(crate::verify::MANIFEST_NAME)).unwrap();
        assert!(!manifest.contains(SITE_LOCK_DIR));
        let (ok, report) = crate::verify::verify_output_package(&root);
        assert!(ok, "{report}");
        drop(lease);
    }

    #[test]
    fn interrupted_suffix_is_reused_and_other_jobs_are_preserved() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("game");
        let url = "https://example.test/game/";
        let original = SiteFolder::claim(&base, url, "icc").unwrap();
        let suffix = SiteFolder::claim(&base, url, "icc").unwrap();
        assert_eq!(suffix.path(), tmp.path().join("game_1"));
        let partial = suffix.path().join("partial.txt");
        fs::write(&partial, "incomplete").unwrap();
        let suffix_path = suffix.path().to_path_buf();
        drop(suffix);

        let other_site = SiteFolder::claim(&base, "https://example.test/other/", "icc").unwrap();
        let other_mode = SiteFolder::claim(&base, url, "pure").unwrap();
        assert_ne!(other_site.path(), suffix_path);
        assert_ne!(other_mode.path(), suffix_path);
        assert_eq!(fs::read_to_string(&partial).unwrap(), "incomplete");

        finalize_site_folder(original.path(), "game", true, tmp.path()).unwrap();
        drop(original);
        assert!(!base.exists());
        let restarted = SiteFolder::claim(&base, url, "icc").unwrap();
        assert_eq!(restarted.path(), suffix_path);
        assert!(is_incomplete(restarted.path()));
        assert!(!partial.exists());
    }

    #[tokio::test]
    async fn blocking_work_keeps_the_folder_reserved_after_its_waiter_is_aborted() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("game");
        let site = SiteFolder::claim(&base, "https://example.test/", "icc").unwrap();
        let (started, ready) = tokio::sync::oneshot::channel();
        let (release, until_released) = std::sync::mpsc::channel();
        let worker = site.spawn_blocking(move |_| {
            let _ = started.send(());
            until_released.recv().unwrap();
        });
        ready.await.unwrap();
        worker.abort();
        drop(site);
        assert!(SiteFolder::try_lock(base.clone()).unwrap().is_none());
        release.send(()).unwrap();
        worker.await.unwrap();
        assert!(SiteFolder::try_lock(base).unwrap().is_some());
    }

    #[test]
    fn derived_site_name_leaves_room_for_suffixes_with_multibyte_urls() {
        let segment = "界".repeat(45);
        let stem = build_output_name(&format!(
            "https://example.test/{segment}/{segment}/{segment}/"
        ));
        assert!(stem.starts_with('界'));
        assert!(stem.len() <= MAX_NAME_BYTES);
        let tmp = tempfile::tempdir().unwrap();
        assert!(SiteFolder::claim(&tmp.path().join(stem), "https://example.test/", "icc").is_ok());
    }

    #[test]
    fn cancelled_zip_publishes_nothing_and_keeps_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let site = tmp.path().join("site");
        prepare_clean_output_folder(&site).unwrap();
        fs::write(site.join("index.html"), "x").unwrap();
        let out = tmp.path().join("out");
        fs::create_dir(&out).unwrap();
        assert!(finalize_site_folder_cancellable(&site, "game", true, &out, &|| true).is_err());
        assert!(is_incomplete(&site));
        assert!(finalize_site_folder_cancellable(&site, "game", false, &out, &|| true).is_err());
        assert!(is_incomplete(&site));
        assert!(finalize_site_folder(&site, "game", true, &site).is_err());
        assert!(is_incomplete(&site));
        assert!(site.join("index.html").is_file());
        assert!(fs::read_dir(&out).unwrap().next().is_none());
    }

    #[test]
    fn parallel_folder_creators_claim_distinct_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("game_offline");
        fs::write(&base, "existing file").unwrap();
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let claim = || {
                start.wait();
                create_unique_folder(&base).unwrap()
            };
            let first = scope.spawn(claim);
            let second = scope.spawn(claim);
            let mut folders = [first.join().unwrap(), second.join().unwrap()];
            folders.sort();
            assert_eq!(
                folders,
                [
                    tmp.path().join("game_offline_1"),
                    tmp.path().join("game_offline_2")
                ]
            );
        });
        assert_eq!(fs::read_to_string(&base).unwrap(), "existing file");
    }

    #[test]
    fn copy_fallback_cancels_without_exposing_partial_output() {
        use std::cell::Cell;

        let tmp = tempfile::tempdir().unwrap();
        let directory = tmp.path();
        let source = directory.join("source.zip");
        let target = directory.join("game.zip");
        fs::write(&source, vec![0; 2 << 20]).unwrap();

        let checks = Cell::new(0);
        let error = publish_copy(&source, directory, std::iter::once(target.clone()), &|| {
            assert!(!target.exists());
            checks.set(checks.get() + 1);
            checks.get() == 2
        })
        .unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert_eq!(fs::read_dir(directory).unwrap().count(), 1);
    }

    #[test]
    fn copy_fallback_cancels_before_renaming_and_preserves_existing_output() {
        let tmp = tempfile::tempdir().unwrap();
        let directory = tmp.path();
        let source = directory.join("source.zip");
        let existing = directory.join("game.zip");
        let target = directory.join("game_1.zip");
        fs::write(&source, b"new").unwrap();
        fs::write(&existing, b"existing").unwrap();

        let error = publish_copy(
            &source,
            directory,
            [existing.clone(), target.clone()].into_iter(),
            &|| target.exists(),
        )
        .unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert_eq!(fs::read(&existing).unwrap(), b"existing");
        assert_eq!(fs::read_dir(directory).unwrap().count(), 2);

        let published = publish_copy(
            &source,
            directory,
            [existing.clone(), target.clone()].into_iter(),
            &|| false,
        )
        .unwrap();
        assert_eq!(published, target);
        assert_eq!(fs::read(published).unwrap(), b"new");
        assert_eq!(fs::read(existing).unwrap(), b"existing");
        assert_eq!(fs::read_dir(directory).unwrap().count(), 3);
    }

    #[test]
    fn zip_destination_inside_site_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let site = tmp.path().join("site");
        fs::create_dir(&site).unwrap();
        fs::write(site.join("index.html"), "x").unwrap();
        assert!(finalize_site_folder(&site, "game", true, &site).is_err());
        assert!(site.join("index.html").is_file());
    }

    #[test]
    fn dotdot_through_missing_dir_inside_site_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let site = tmp.path().join("site");
        fs::create_dir(&site).unwrap();
        fs::write(site.join("index.html"), "x").unwrap();
        let dest = site.join("gap").join("..").join("zips");
        assert!(finalize_site_folder(&site, "game", true, &dest).is_err());
        assert!(site.join("index.html").is_file());
    }

    #[test]
    fn missing_zip_destination_inside_site_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let site = tmp.path().join("site");
        fs::create_dir(&site).unwrap();
        fs::write(site.join("index.html"), "x").unwrap();
        let dest = site.join("zips").join("deeper");
        assert!(finalize_site_folder(&site, "game", true, &dest).is_err());
        assert!(site.join("index.html").is_file());
    }

    #[test]
    fn site_folder_helpers() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("game");
        assert_eq!(unique_folder(&base), base);
        fs::create_dir(&base).unwrap();
        fs::create_dir(tmp.path().join("game_1")).unwrap();
        assert_eq!(unique_folder(&base), tmp.path().join("game_2"));

        // Non-empty folder is preserved aside, never deleted.
        fs::write(base.join("keep.txt"), "x").unwrap();
        prepare_clean_output_folder(&base).unwrap();
        // A fresh folder holds only the in-progress marker.
        let names: Vec<_> = fs::read_dir(&base)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [INCOMPLETE_MARKER]);
        let moved: Vec<_> = fs::read_dir(tmp.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("game.pre_v46_"))
            .collect();
        assert_eq!(moved.len(), 1);
        assert!(moved[0].path().join("keep.txt").is_file());
        // A file in the way is an error.
        let file = tmp.path().join("afile");
        fs::write(&file, "x").unwrap();
        assert!(prepare_clean_output_folder(&file).is_err());

        // Folder mode keeps it; ZIP mode zips then deletes.
        fs::write(base.join("index.html"), "<p>").unwrap();
        assert_eq!(
            finalize_site_folder(&base, "game", false, tmp.path()).unwrap(),
            None
        );
        assert!(base.is_dir());
        // Finishing clears the in-progress marker.
        assert!(!is_incomplete(&base));
        fs::write(base.join(INCOMPLETE_MARKER), "x").unwrap();
        let zip = finalize_site_folder(&base, "game", true, tmp.path())
            .unwrap()
            .unwrap();
        assert_eq!(zip, tmp.path().join("game_site.zip"));
        assert!(!base.exists());
        let mut archive = zip::ZipArchive::new(File::open(&zip).unwrap()).unwrap();
        assert!(archive.by_name("index.html").is_ok());
        assert!(archive.by_name(INCOMPLETE_MARKER).is_err());
    }

    #[test]
    fn interrupted_download_is_reused_and_restarted() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("game");
        prepare_clean_output_folder(&base).unwrap();
        fs::write(base.join("half.png"), "x").unwrap();
        // Interrupted: the same folder is chosen again, not game_1 ...
        assert!(is_incomplete(&base));
        assert_eq!(unique_folder(&base), base);
        // ... and restarted clean, without a pre_v46 backup of the debris.
        prepare_clean_output_folder(&base).unwrap();
        assert!(!base.join("half.png").exists());
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
        // A finished folder is never reused.
        finalize_site_folder(&base, "game", false, tmp.path()).unwrap();
        assert_eq!(unique_folder(&base), tmp.path().join("game_1"));
    }

    fn fixture() -> serde_json::Value {
        serde_json::from_str(include_str!("../../../fixtures/output/names.json")).unwrap()
    }

    #[test]
    fn page_file_is_not_part_of_the_name() {
        assert_eq!(
            build_output_name("https://a.neocities.org/CYOAs/BranchingHeart/index.html"),
            "CYOAs_BranchingHeart"
        );
        assert_eq!(
            build_output_name("https://y.neocities.org/cyoas/World-MetaCyoa.html/"),
            "cyoas_World-MetaCyoa"
        );
        assert_eq!(build_output_name("https://bar.github.io/index.html"), "bar");
        // Only a page extension is dropped, never a whole name.
        assert_eq!(
            build_output_name("https://x.example/my.html.game/"),
            "my.html.game"
        );
    }

    #[test]
    fn build_output_name_matches_python_fixture() {
        let mut bad = Vec::new();
        for case in fixture()["names"].as_array().unwrap() {
            let (url, want) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
            // Deliberate change: the page file is no longer in the name.
            let want = if url == "https://bar.github.io/my-cyoa/index.html" {
                "my-cyoa"
            } else {
                want
            };
            let got = build_output_name(url);
            if got != want {
                bad.push(format!("{url:?}: rust={got:?} python={want:?}"));
            }
        }
        assert!(
            bad.is_empty(),
            "{}",
            bad.join(
                "
"
            )
        );
    }

    #[test]
    fn clean_component_matches_python_fixture() {
        let mut bad = Vec::new();
        for case in fixture()["components"].as_array().unwrap() {
            let (c, want) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
            let got = clean_url_path_component(c);
            if got != want {
                bad.push(format!("{c:?}: rust={got:?} python={want:?}"));
            }
        }
        assert!(
            bad.is_empty(),
            "{}",
            bad.join(
                "
"
            )
        );
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "cyoa-out-test-{tag}-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn publish_never_replaces_and_follows_python_suffixes() {
        let d = scratch("noclobber");
        let a = save_embedded_json("A", "p.json", &d).unwrap();
        let b = save_embedded_json("B", "p.json", &d).unwrap();
        assert_eq!(a.file_name().unwrap(), "p.json");
        assert_eq!(b.file_name().unwrap(), "p_1.json");
        assert_eq!(fs::read_to_string(&a).unwrap(), "A");
        assert_eq!(fs::read_to_string(&b).unwrap(), "B");
        let leftovers = fs::read_dir(&d)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
            .count();
        assert_eq!(leftovers, 0);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn concurrent_publishers_all_survive() {
        let d = scratch("race");
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let d = d.clone();
                std::thread::spawn(move || {
                    save_embedded_json(&i.to_string(), "r.json", &d).unwrap()
                })
            })
            .collect();
        let mut contents: Vec<String> = handles
            .into_iter()
            .map(|h| fs::read_to_string(h.join().unwrap()).unwrap())
            .collect();
        contents.sort();
        assert_eq!(contents, (0..8).map(|i| i.to_string()).collect::<Vec<_>>());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn preexisting_part_file_is_untouched() {
        let d = scratch("part");
        let sentinel = d.join(format!(".cyoa-out.{}.0.part", std::process::id()));
        fs::write(&sentinel, "keep").unwrap();
        save_embedded_json("x", "s.json", &d).unwrap();
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), "keep");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn long_names_are_bounded_at_char_boundaries() {
        let seg = "\u{00e9}".repeat(70); // 140 bytes
        let name = format!("{seg}_{seg}_{seg}.json");
        let d = scratch("long");
        let a = save_embedded_json("1", &name, &d).unwrap();
        let b = save_embedded_json("2", &name, &d).unwrap();
        for p in [&a, &b] {
            let n = p.file_name().unwrap().to_string_lossy().into_owned();
            assert!(n.len() <= MAX_NAME_BYTES, "{}", n.len());
            assert!(n.ends_with(".json"));
        }
        assert!(
            b.file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with("_1.json")
        );
        // Normal names are never shortened (Python parity).
        assert_eq!(output_candidates("abc.json").next().unwrap(), "abc.json");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn output_names_are_valid_on_windows_and_bounded() {
        assert_eq!(output_candidates("CON.json").next().unwrap(), "_CON.json");
        assert_eq!(output_candidates("... ").next().unwrap(), "download");
        assert_eq!(output_candidates("bad\0name. ").next().unwrap(), "bad_name");
        let huge_extension = format!("name.{}", "é".repeat(300));
        let candidate = output_candidates(&huge_extension).nth(1).unwrap();
        assert!(candidate.len() <= MAX_NAME_BYTES);
        assert!(candidate.ends_with("_1"));
    }

    #[test]
    fn unsafe_zip_entry_names_rejected() {
        for bad in [
            "../x",
            "/abs",
            "C:/x",
            "a/../b",
            "a\\b",
            "",
            "a//b",
            "./a",
            "CON.txt",
            "a./b",
            "a/ bad",
            "a/\u{7f}b",
        ] {
            assert!(!safe_entry_name(bad), "{bad}");
        }
        for ok in ["project.json", "images/a.png", "audio/x y.mp3"] {
            assert!(safe_entry_name(ok), "{ok}");
        }
    }

    #[test]
    fn zip_package_is_deterministic_and_complete() {
        let src = scratch("zipsrc");
        fs::create_dir_all(src.join("images")).unwrap();
        fs::write(src.join("project.json"), "{}").unwrap();
        fs::write(src.join("images/b.png"), [1u8; 10]).unwrap();
        fs::write(src.join("images/a.png"), [2u8; 10]).unwrap();
        let out = scratch("zipout");
        let z = zip_package(&src, "p.zip", &out).unwrap();
        let mut archive = zip::ZipArchive::new(File::open(&z).unwrap()).unwrap();
        let names: Vec<_> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().unwrap().into_owned())
            .collect();
        assert_eq!(names, ["images/a.png", "images/b.png", "project.json"]);
        fs::remove_dir_all(src).unwrap();
        fs::remove_dir_all(out).unwrap();
    }
}
