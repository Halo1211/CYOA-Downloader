//! ZIP archive validation with limits matching the Python implementation.
use std::{
    collections::HashSet,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};
use thiserror::Error;
use zip::ZipArchive;
const EOCD: &[u8; 4] = b"PK\x05\x06";
const ZIP64: &[u8; 4] = b"PK\x06\x06";
const SEARCH: usize = 22 + 0xFFFF;
const DEFAULT_CD: u64 = 32 * 1024 * 1024;
#[derive(Debug, Error)]
pub enum ArchiveError {
    #[error("{0}")]
    Validation(String),
    #[error("archive I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid ZIP archive: {0}")]
    Zip(#[from] zip::result::ZipError),
}
#[derive(Clone, Copy, Debug)]
pub struct ArchiveLimits {
    pub max_members: usize,
    pub max_member_size: u64,
    pub max_total_size: u64,
    pub max_ratio: f64,
    pub max_central_directory_size: u64,
    pub decode_url: bool,
}
impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_members: 10_000,
            max_member_size: 512 * 1024 * 1024,
            max_total_size: 2 * 1024 * 1024 * 1024,
            max_ratio: 250.0,
            max_central_directory_size: DEFAULT_CD,
            decode_url: true,
        }
    }
}
#[derive(Debug)]
pub struct ArchiveSummary {
    pub members: usize,
    pub total_size: u64,
}

fn python_repr(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(value.len() + 2);
    out.push(quote);
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => {
                let n = c as u32;
                if n <= 0xff {
                    out.push_str(&format!("\\x{n:02x}"));
                } else if n <= 0xffff {
                    out.push_str(&format!("\\u{n:04x}"));
                } else {
                    out.push_str(&format!("\\U{n:08x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}
fn too_many(n: u64, max: usize) -> ArchiveError {
    ArchiveError::Validation(format!("Archive contains too many members: {n} > {max}"))
}
fn preflight(path: &Path, limits: ArchiveLimits) -> Result<(), ArchiveError> {
    match File::open(path) {
        Ok(mut f) => preflight_file(&mut f, limits),
        Err(_) => Ok(()),
    }
}

/// Limits checks on the EOCD plus a replay of the member checks over the
/// central directory (the `zip` crate hides exact duplicates by name).
fn preflight_file(f: &mut File, limits: ArchiveLimits) -> Result<(), ArchiveError> {
    let meta = match f.metadata() {
        Ok(m) => m,
        Err(_) => return Ok(()),
    };
    if meta.len()
        > limits
            .max_central_directory_size
            .saturating_add(2 * 1024 * 1024 * 1024)
    {
        return Err(ArchiveError::Validation(
            "Archive container exceeds configured size limit".into(),
        ));
    }
    let len = meta.len().min(SEARCH as u64) as usize;
    if f.seek(SeekFrom::End(-(len as i64))).is_err() {
        return Ok(());
    }
    let mut tail = vec![0; len];
    if f.read_exact(&mut tail).is_err() {
        return Ok(());
    }
    // The real record is the one whose comment length reaches exactly the
    // end of the file: a fake signature inside the comment does not.
    let Some(pos) = eocd_pos(&tail) else {
        return Ok(());
    };
    let disk = u16at(&tail, pos + 4);
    let count = u16at(&tail, pos + 10);
    let cd_size = u32at(&tail, pos + 12);
    let cd = u32at(&tail, pos + 16);
    if count != u16::MAX && cd != u32::MAX {
        if usize::from(count) > limits.max_members {
            return Err(too_many(count.into(), limits.max_members));
        }
        if u64::from(cd_size) > limits.max_central_directory_size {
            return Err(ArchiveError::Validation(
                "Archive central directory exceeds configured limit".into(),
            ));
        }
        if disk == 0 {
            replay_central_entries(
                f,
                u64::from(cd),
                u64::from(cd_size),
                u64::from(count),
                limits,
            )?;
        }
        return Ok(());
    }
    let Some(p64) = rpos_before(&tail, ZIP64, pos) else {
        return Ok(());
    };
    if tail.len() < p64 + 56 {
        return Ok(());
    }
    let count64 = u64at(&tail, p64 + 32);
    let cd_size64 = u64at(&tail, p64 + 40);
    let cd64 = u64at(&tail, p64 + 48);
    if count64 > limits.max_members as u64 {
        return Err(too_many(count64, limits.max_members));
    }
    if cd_size64 > limits.max_central_directory_size {
        return Err(ArchiveError::Validation(
            "Archive central directory exceeds configured limit".into(),
        ));
    }
    if disk == 0 {
        replay_central_entries(f, cd64, cd_size64, count64, limits)?;
    }
    Ok(())
}

/// The full Python member loop over the raw central directory, in stored
/// order. The `zip` crate's by-name index keeps only the last entry of a
/// duplicated name, so its loop alone can neither see duplicate paths nor
/// the original per-entry error order.
fn replay_central_entries(
    f: &mut File,
    offset: u64,
    size: u64,
    entries: u64,
    limits: ArchiveLimits,
) -> Result<(), ArchiveError> {
    let Ok(meta) = f.metadata() else {
        return Ok(());
    };
    if offset.saturating_add(size) > meta.len() || f.seek(SeekFrom::Start(offset)).is_err() {
        return Ok(());
    }
    let mut state = MemberState::default();
    let mut header = [0u8; 46];
    for _ in 0..entries {
        if f.read_exact(&mut header).is_err() || &header[..4] != b"PK\x01\x02" {
            return Ok(());
        }
        let nlen = usize::from(u16::from_le_bytes([header[28], header[29]]));
        let elen = u16::from_le_bytes([header[30], header[31]]);
        let clen = u16::from_le_bytes([header[32], header[33]]);
        let mut name = vec![0u8; nlen];
        if f.read_exact(&mut name).is_err()
            || f.seek(SeekFrom::Current(i64::from(elen) + i64::from(clen)))
                .is_err()
        {
            return Ok(());
        }
        // ZipInfo normalizes the platform separator to '/'.
        let name = decode_zip_name(&name).replace('\\', "/");
        let is_dir = name.ends_with('/');
        validate_member(
            &mut state,
            limits,
            &name,
            is_dir,
            u32at(&header, 38) >> 16,
            u64::from(u32at(&header, 24)),
            u64::from(u32at(&header, 20)),
        )?;
    }
    Ok(())
}

/// Match the ZIP reader's UTF-8 / IBM CP437 filename decoding. Lossy UTF-8
/// would collapse distinct legacy names into the same replacement character.
fn decode_zip_name(bytes: &[u8]) -> String {
    const HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■ ";
    if let Ok(name) = std::str::from_utf8(bytes) {
        return name.to_owned();
    }
    let high: Vec<char> = HIGH.chars().collect();
    bytes
        .iter()
        .map(|&b| {
            if b < 128 {
                char::from(b)
            } else {
                high[usize::from(b - 128)]
            }
        })
        .collect()
}

fn eocd_pos(tail: &[u8]) -> Option<usize> {
    let mut end = tail.len();
    while let Some(pos) = rpos(&tail[..end], EOCD) {
        if pos + 22 <= tail.len() && pos + 22 + usize::from(u16at(tail, pos + 20)) == tail.len() {
            return Some(pos);
        }
        end = pos + EOCD.len() - 1;
    }
    None
}
fn rpos(b: &[u8], n: &[u8]) -> Option<usize> {
    b.windows(n.len()).rposition(|w| w == n)
}
fn rpos_before(b: &[u8], n: &[u8], end: usize) -> Option<usize> {
    b[..end].windows(n.len()).rposition(|w| w == n)
}
fn u16at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
fn u64at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes([
        b[i],
        b[i + 1],
        b[i + 2],
        b[i + 3],
        b[i + 4],
        b[i + 5],
        b[i + 6],
        b[i + 7],
    ])
}

pub fn validate_zip_path(
    path: impl AsRef<Path>,
    limits: ArchiveLimits,
) -> Result<ArchiveSummary, ArchiveError> {
    let path = path.as_ref();
    preflight(path, limits)?;
    let mut zip = ZipArchive::new(File::open(path)?)?;
    validate_zip_archive(&mut zip, limits)
}

/// `validate_zip_path` on an open file; returns the validated archive so the
/// caller extracts exactly what was checked.
pub fn open_validated_zip(
    mut file: File,
    limits: ArchiveLimits,
) -> Result<ZipArchive<File>, ArchiveError> {
    preflight_file(&mut file, limits)?;
    file.seek(SeekFrom::Start(0))?;
    let mut zip = ZipArchive::new(file)?;
    validate_zip_archive(&mut zip, limits)?;
    Ok(zip)
}

/// Member checks of `validate_zip_path` on an already opened archive, so a
/// caller can validate and extract the same handle (no reopen race).
pub fn validate_zip_archive<R: std::io::Read + std::io::Seek>(
    zip: &mut ZipArchive<R>,
    limits: ArchiveLimits,
) -> Result<ArchiveSummary, ArchiveError> {
    if zip.len() > limits.max_members {
        return Err(too_many(zip.len() as u64, limits.max_members));
    }
    let mut state = MemberState::default();
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let name = entry.name()?.into_owned();
        validate_member(
            &mut state,
            limits,
            &name,
            entry.is_dir(),
            entry.external_attributes() >> 16,
            entry.size(),
            entry.compressed_size(),
        )?;
    }
    Ok(ArchiveSummary {
        members: state.count,
        total_size: state.total,
    })
}

/// Accumulated per-member state (Python locals of `validate_zip_archive`).
#[derive(Default)]
struct MemberState {
    seen: HashSet<String>,
    files: HashSet<String>,
    dirs: HashSet<String>,
    total: u64,
    count: usize,
}

/// One member in the Python check order. Shared by the `zip` crate's view and
/// the raw central directory (where exact duplicates are still visible).
fn validate_member(
    state: &mut MemberState,
    limits: ArchiveLimits,
    name: &str,
    is_dir: bool,
    mode: u32,
    size: u64,
    compressed: u64,
) -> Result<(), ArchiveError> {
    let MemberState {
        seen,
        files,
        dirs,
        total,
        count,
    } = state;
    let member = if is_dir {
        name.trim_end_matches(['/', '\\'])
    } else {
        name
    };
    let rel = cyoa_core::paths::safe_archive_rel_path(member, limits.decode_url).map_err(|_| {
        ArchiveError::Validation(format!(
            "Unsafe archive path rejected: {}",
            python_repr(member)
        ))
    })?;
    let ident = rel.to_lowercase();
    if !seen.insert(ident.clone()) {
        return Err(ArchiveError::Validation(format!(
            "Archive contains duplicate paths: {name}"
        )));
    }
    // Linear bound before building ancestor prefixes (quadratic in depth).
    if ident.len() > 4096 || ident.matches('/').count() > 128 {
        return Err(ArchiveError::Validation(format!(
            "Archive path too long or too deep: {}",
            python_repr(member)
        )));
    }
    let parts: Vec<&str> = ident.split('/').collect();
    // NTFS (and most file systems) cannot create a component longer than
    // 255 characters: reject it here instead of failing mid-extraction.
    if parts.iter().any(|p| p.chars().count() > 255) {
        return Err(ArchiveError::Validation(format!(
            "Archive path component too long: {}",
            python_repr(member)
        )));
    }
    let parents: HashSet<String> = (1..parts.len()).map(|n| parts[..n].join("/")).collect();
    if parents.iter().any(|p| files.contains(p)) || (!is_dir && dirs.contains(&ident)) {
        return Err(ArchiveError::Validation(format!(
            "Archive contains conflicting file and directory paths: {name}"
        )));
    }
    dirs.extend(parents);
    if mode & 0o170000 == 0o120000 {
        return Err(ArchiveError::Validation(format!(
            "Archive contains a symbolic link: {name}"
        )));
    }
    if is_dir {
        dirs.insert(ident);
        return Ok(());
    }
    files.insert(ident);
    *count += 1;
    if size > limits.max_member_size {
        return Err(ArchiveError::Validation(format!(
            "Archive member too large: {name}"
        )));
    }
    *total = total.saturating_add(size);
    if *total > limits.max_total_size {
        return Err(ArchiveError::Validation(
            "Archive expanded size exceeds configured limit".into(),
        ));
    }
    let ratio = size as f64 / compressed.max(1) as f64;
    if size > 1024 * 1024 && ratio > limits.max_ratio {
        return Err(ArchiveError::Validation(format!(
            "Suspicious archive compression ratio: {name}"
        )));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod legacy_name_tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn distinct_cp437_names_are_not_collapsed_during_preflight() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        for name in ["x", "y"] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"data").unwrap();
        }
        zip.finish().unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        for i in 0..bytes.len().saturating_sub(46) {
            let start = if bytes[i..].starts_with(b"PK\x03\x04") {
                i + 30
            } else if bytes[i..].starts_with(b"PK\x01\x02") {
                i + 46
            } else {
                continue;
            };
            match bytes.get_mut(start) {
                Some(b @ b'x') => *b = 0x82,
                Some(b @ b'y') => *b = 0x83,
                _ => {}
            }
        }
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(decode_zip_name(&[0x82]), "é");
        assert_eq!(decode_zip_name(&[0x83]), "â");
        assert_eq!(
            validate_zip_path(path, ArchiveLimits::default())
                .unwrap()
                .members,
            2
        );
    }
}
