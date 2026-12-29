//! Batch list import: port of `importers/batch.py::import_queue_items_from_file`
//! for local `.txt` and `.csv` files (the CSV path follows pandas `read_csv`
//! with `dtype=str, keep_default_na=False, on_bad_lines="skip"`, which is what
//! Python uses when pandas is installed — it is in requirements.txt).
//!
//! `.xlsx/.xls` via calamine; remote CSV/TXT and Google Sheets lists; queue export.

use cyoa_core::url::is_probable_url;
use std::{
    fs,
    io::{self, BufRead, BufReader, Write as _},
    path::Path,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchItem {
    pub url: String,
    pub filename: String,
    /// Canonical mode key, or "" for the CLI/GUI default.
    pub mode: String,
}

#[derive(Debug, thiserror::Error)]
pub enum BatchError {
    #[error("unsupported batch list format: {0} (supported: .txt, .csv, .xlsx, .xls)")]
    Unsupported(String),
    #[error("cannot read batch file {path}: {source}")]
    Read {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
    #[error("cannot read batch workbook {path}: {source}")]
    Workbook {
        path: std::path::PathBuf,
        source: calamine::Error,
    },
    #[error("invalid Unicode encoding in batch file {0}")]
    Encoding(std::path::PathBuf),
    #[error("invalid Unicode encoding in remote batch list")]
    RemoteEncoding,
    #[error("invalid remote batch URL: expected http:// or https://")]
    InvalidRemoteUrl,
    #[error("failed to download remote batch list: {0}")]
    Fetch(#[from] cyoa_net::client::FetchError),
    #[error("remote batch list returned HTTP {0}")]
    HttpStatus(u16),
}

/// `constants/modes.py::_BATCH_VALID_MODES`.
pub const BATCH_VALID_MODES: &[&str] = &[
    "auto",
    "embed",
    "zip",
    "both",
    "icc",
    "icc_zip",
    "icc_folder",
    "website",
    "website_zip",
    "website_folder",
    "pure_website",
    "pure_website_zip",
    "pure_website_folder",
    "cyoap_vue",
    "cyoap_vue_zip",
    "cyoap_vue_folder",
];

const URL_COLS: &[&str] = &["url", "link", "urls", "links"];
const NAME_COLS: &[&str] = &["filename", "name", "output", "title", "file"];
const MODE_COLS: &[&str] = &["mode", "output_mode", "type"];

/// `_normalize_batch_mode`.
pub fn normalize_batch_mode(raw: &str) -> String {
    let canon = raw.trim().to_lowercase().replace(['-', ' '], "_");
    match canon.as_str() {
        "" => String::new(),
        "icc" | "icc_zip" => "website_zip".into(),
        "icc_folder" => "website_folder".into(),
        m if BATCH_VALID_MODES.contains(&m) => canon,
        _ => {
            tracing::warn!("Unknown mode '{canon}' — using GUI/CLI default");
            String::new()
        }
    }
}

/// Open a strict UTF-8 stream, transcoding UTF-16/32 when a BOM is present.
fn text_reader<'a>(mut reader: BufReader<impl io::Read + 'a>) -> io::Result<Box<dyn BufRead + 'a>> {
    let start = reader.fill_buf()?;
    let (width, big_endian, bom) = if start.starts_with(b"\xff\xfe\x00\x00") {
        (4, false, 4)
    } else if start.starts_with(b"\x00\x00\xfe\xff") {
        (4, true, 4)
    } else if start.starts_with(b"\xff\xfe") {
        (2, false, 2)
    } else if start.starts_with(b"\xfe\xff") {
        (2, true, 2)
    } else {
        let bom = usize::from(start.starts_with(b"\xef\xbb\xbf")) * 3;
        reader.consume(bom);
        return Ok(Box::new(reader));
    };
    reader.consume(bom);
    Ok(Box::new(BufReader::new(WideText {
        reader,
        width,
        big_endian,
        pending: [0; 4],
        available: 0..0,
    })))
}

struct WideText<R> {
    reader: R,
    width: usize,
    big_endian: bool,
    pending: [u8; 4],
    available: std::ops::Range<usize>,
}

fn invalid_encoding() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid Unicode encoding")
}

impl<R: io::Read> WideText<R> {
    fn unit(&mut self) -> io::Result<Option<u32>> {
        let mut bytes = [0; 4];
        loop {
            match self.reader.read(&mut bytes[..1]) {
                Ok(0) => return Ok(None),
                Ok(_) => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        self.reader
            .read_exact(&mut bytes[1..self.width])
            .map_err(|e| {
                if e.kind() == io::ErrorKind::UnexpectedEof {
                    invalid_encoding()
                } else {
                    e
                }
            })?;
        if self.big_endian {
            bytes[..self.width].reverse();
        }
        Ok(Some(u32::from_le_bytes(bytes)))
    }

    fn next_char(&mut self) -> io::Result<Option<char>> {
        let Some(mut value) = self.unit()? else {
            return Ok(None);
        };
        if self.width == 2 && (0xd800..=0xdbff).contains(&value) {
            let trailing = self
                .unit()?
                .filter(|unit| (0xdc00..=0xdfff).contains(unit))
                .ok_or_else(invalid_encoding)?;
            value = 0x1_0000 + ((value - 0xd800) << 10) + trailing - 0xdc00;
        }
        char::from_u32(value).map(Some).ok_or_else(invalid_encoding)
    }
}

impl<R: io::Read> io::Read for WideText<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let mut written = 0;
        while written < output.len() {
            if self.available.is_empty() {
                let Some(ch) = self.next_char()? else { break };
                self.available = 0..ch.encode_utf8(&mut self.pending).len();
            }
            let count = self.available.len().min(output.len() - written);
            let end = self.available.start + count;
            output[written..written + count]
                .copy_from_slice(&self.pending[self.available.start..end]);
            self.available.start = end;
            written += count;
        }
        Ok(written)
    }
}

fn decode(bytes: &[u8]) -> Option<String> {
    use io::Read as _;
    let mut text = String::new();
    text_reader(BufReader::new(bytes))
        .ok()?
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

fn txt_item(raw: &str) -> Option<BatchItem> {
    let line = raw.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let mut parts = line.split('|').map(str::trim);
    let url = parts.next()?;
    let filename = parts.next().unwrap_or_default();
    let mode = parts.next().unwrap_or_default();
    is_probable_url(url).then(|| BatchItem {
        url: url.to_owned(),
        filename: filename.to_owned(),
        mode: normalize_batch_mode(mode),
    })
}

#[cfg(test)]
fn parse_txt(text: &str) -> Vec<BatchItem> {
    text.split(['\r', '\n']).filter_map(txt_item).collect()
}

fn read_batch_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<bool> {
    line.clear();
    loop {
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            return Ok(!line.is_empty());
        }
        let end = bytes.iter().position(|&b| matches!(b, b'\r' | b'\n'));
        let size = end.unwrap_or(bytes.len());
        line.extend_from_slice(&bytes[..size]);
        reader.consume(size + usize::from(end.is_some()));
        if end.is_some() {
            return Ok(true);
        }
    }
}

fn parse_txt_reader(mut reader: impl BufRead) -> io::Result<Vec<BatchItem>> {
    let mut items = Vec::new();
    let mut line = Vec::new();
    while read_batch_line(&mut reader, &mut line)? {
        let text = std::str::from_utf8(&line).map_err(|_| invalid_encoding())?;
        items.extend(txt_item(text));
    }
    Ok(items)
}

fn sniff_batch_delimiter(mut reader: impl BufRead) -> io::Result<Option<u8>> {
    let mut line = Vec::new();
    while read_batch_line(&mut reader, &mut line)? {
        let header = std::str::from_utf8(&line)
            .map_err(|_| invalid_encoding())?
            .trim();
        if header.is_empty() || header.starts_with('#') {
            continue;
        }
        return Ok(header_delimiter(header));
    }
    Ok(None)
}

fn header_delimiter(header: &str) -> Option<u8> {
    b",;\t".iter().copied().find(|&delimiter| {
        csv::ReaderBuilder::new()
            .has_headers(false)
            .delimiter(delimiter)
            .from_reader(header.as_bytes())
            .records()
            .next()
            .and_then(Result::ok)
            .is_some_and(|row| {
                row.len() > 1
                    && row.iter().any(|field| {
                        URL_COLS
                            .iter()
                            .any(|alias| field.trim().eq_ignore_ascii_case(alias))
                    })
            })
    })
}

fn parse_csv_reader(reader: impl io::Read, delimiter: u8) -> io::Result<Vec<BatchItem>> {
    let mut csv = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .from_reader(reader);
    let mut failure = None;
    let mut rows = csv
        .records()
        .map_while(|record| match record {
            Ok(record) => Some(record.iter().map(str::to_owned).collect()),
            Err(error) => {
                failure = Some(match error.into_kind() {
                    csv::ErrorKind::Utf8 { .. } => invalid_encoding(),
                    csv::ErrorKind::Io(error) => error,
                    other => io::Error::other(format!("{other:?}")),
                });
                None
            }
        })
        .fuse();
    let items = items_from_csv_rows(&mut rows);
    // An unusable header still requires checking the input encoding.
    rows.for_each(drop);
    failure.map_or(Ok(items), Err)
}

/// pandas `read_excel(dtype=str, keep_default_na=False)` cell text.
fn excel_cell(c: &calamine::Data) -> String {
    use calamine::Data;
    match c {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        Data::Int(i) => i.to_string(),
        // openpyxl returns whole numbers as int ("12345"), others as float.
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
        Data::Float(f) => f.to_string(),
        Data::Bool(b) => {
            if *b {
                "True".into()
            } else {
                "False".into()
            }
        }
        other => other.to_string(),
    }
}

/// Legacy XLS: first worksheet, row 1 is the header (pandas default).
fn parse_xls(path: &Path) -> Result<Vec<BatchItem>, BatchError> {
    let error = |source: calamine::XlsError| BatchError::Workbook {
        path: path.to_path_buf(),
        source: source.into(),
    };
    let file = fs::File::open(path).map_err(|e| error(e.into()))?;
    let mut cells = calamine::Xls::read_first_sheet_cells(BufReader::new(file)).map_err(error)?;
    // BIFF records may be out of order. Preserve record order within each
    // coordinate so duplicate records still use the last value.
    cells.sort_by_key(calamine::Cell::get_position);
    let mut cells = cells.into_iter();
    items_from_sheet_cells(|| Ok(cells.next()), excel_cell)
}

/// Read only populated cells in the first XLSX sheet. Distant rows never
/// create empty cells or force Calamine to allocate a rectangular Range.
fn parse_xlsx(path: &Path) -> Result<Vec<BatchItem>, BatchError> {
    use calamine::{Data, Reader, Xlsx};
    let error = |source: calamine::XlsxError| BatchError::Workbook {
        path: path.to_path_buf(),
        source: source.into(),
    };
    let mut book: Xlsx<_> = calamine::open_workbook(path).map_err(error)?;
    let Some(name) = book.sheet_names().into_iter().next() else {
        return Ok(Vec::new());
    };
    let mut cells = book.worksheet_cells_reader(&name).map_err(error)?;
    items_from_sheet_cells(
        || cells.next_cell().map_err(error),
        |value: &calamine::DataRef<'_>| excel_cell(&Data::from(value.clone())),
    )
}

/// Consume cells in row order. Row 1 is the header even if it is empty.
fn items_from_sheet_cells<T: calamine::CellType>(
    mut next_cell: impl FnMut() -> Result<Option<calamine::Cell<T>>, BatchError>,
    cell_text: impl Fn(&T) -> String,
) -> Result<Vec<BatchItem>, BatchError> {
    use std::collections::BTreeMap;

    let mut header = BTreeMap::new();
    let first_data = loop {
        let Some(cell) = next_cell()? else { break None };
        let (row, col) = cell.get_position();
        if row != 0 {
            break Some(cell);
        }
        header.insert(col, cell_text(cell.get_value()).trim().to_lowercase());
    };
    let find = |names: &[&str]| {
        header
            .iter()
            .find(|(_, value)| names.contains(&value.as_str()))
            .map(|(&col, _)| col)
    };
    let Some(url_col) = find(URL_COLS) else {
        tracing::warn!("Batch import: no URL/Link column found.");
        return Ok(Vec::new());
    };
    let (name_col, mode_col) = (find(NAME_COLS), find(MODE_COLS));
    let mut items = Vec::new();
    let mut row = 1;
    let (mut url, mut filename, mut mode) = (String::new(), String::new(), String::new());
    let mut flush = |url: &mut String, filename: &mut String, mode: &mut String| {
        if is_probable_url(url) {
            items.push(BatchItem {
                url: std::mem::take(url),
                filename: std::mem::take(filename),
                mode: normalize_batch_mode(mode),
            });
        }
        url.clear();
        filename.clear();
        mode.clear();
    };
    let mut next = first_data;
    while let Some(cell) = next {
        let (cell_row, col) = cell.get_position();
        if cell_row != row {
            flush(&mut url, &mut filename, &mut mode);
            row = cell_row;
        }
        let field = if col == url_col {
            Some(&mut url)
        } else if Some(col) == name_col {
            Some(&mut filename)
        } else if Some(col) == mode_col {
            Some(&mut mode)
        } else {
            None
        };
        if let Some(field) = field {
            *field = cell_text(cell.get_value()).trim().to_owned();
        }
        next = next_cell()?;
    }
    flush(&mut url, &mut filename, &mut mode);
    Ok(items)
}

/// Apply the CSV header and pandas' `on_bad_lines="skip"` behavior.
fn items_from_csv_rows(mut records: impl Iterator<Item = Vec<String>>) -> Vec<BatchItem> {
    let Some(header) = records.find(|row| {
        row.first().is_some_and(|first| {
            !first.trim_start().starts_with('#') && (row.len() > 1 || !first.trim().is_empty())
        })
    }) else {
        return Vec::new();
    };
    let header: Vec<String> = header.iter().map(|h| h.trim().to_lowercase()).collect();
    let find = |names: &[&str]| header.iter().position(|h| names.contains(&h.as_str()));
    let Some(url_col) = find(URL_COLS) else {
        tracing::warn!("Batch import: no URL/Link column found.");
        return Vec::new();
    };
    let name_col = find(NAME_COLS);
    let mode_col = find(MODE_COLS);
    let mut items = Vec::new();
    for rec in records {
        // pandas skip_blank_lines + on_bad_lines="skip" (more fields than header).
        if rec.len() == 1 && rec.first().is_some_and(String::is_empty) {
            continue;
        }
        if rec.len() > header.len() {
            continue;
        }
        let field = |i: Option<usize>| i.and_then(|i| rec.get(i)).map_or("", |s| s.trim());
        let url = field(Some(url_col));
        if url.is_empty() || !is_probable_url(url) {
            continue;
        }
        items.push(BatchItem {
            url: url.to_owned(),
            filename: field(name_col).to_owned(),
            mode: mode_col.map_or_else(String::new, |_| normalize_batch_mode(field(mode_col))),
        });
    }
    items
}

/// Import a local queue. Missing paths yield an empty list for compatibility.
pub fn import_batch_file(path: &Path) -> Result<Vec<BatchItem>, BatchError> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let read_error = |source| BatchError::Read {
        path: path.to_path_buf(),
        source,
    };
    match fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(read_error(e)),
        Ok(meta) if !meta.is_file() => {
            return Err(read_error(std::io::Error::other("expected a regular file")));
        }
        Ok(_) => {}
    }
    if ext == "xlsx" {
        return parse_xlsx(path);
    }
    if ext == "xls" {
        return parse_xls(path);
    }
    use io::Seek as _;
    let input_error = |error: io::Error| {
        if error.kind() == io::ErrorKind::InvalidData {
            BatchError::Encoding(path.to_path_buf())
        } else {
            read_error(error)
        }
    };
    let mut file = fs::File::open(path).map_err(read_error)?;
    let delimiter = match ext.as_str() {
        "txt" => {
            return parse_txt_reader(text_reader(BufReader::new(file)).map_err(input_error)?)
                .map_err(input_error);
        }
        _ => {
            let hint =
                sniff_batch_delimiter(text_reader(BufReader::new(&mut file)).map_err(input_error)?)
                    .map_err(input_error)?;
            file.rewind().map_err(read_error)?;
            if let Some(delimiter) = hint {
                delimiter
            } else if ext == "csv" {
                b','
            } else {
                let items =
                    parse_txt_reader(text_reader(BufReader::new(&mut file)).map_err(input_error)?)
                        .map_err(input_error)?;
                if !items.is_empty() {
                    return Ok(items);
                }
                file.rewind().map_err(read_error)?;
                b','
            }
        }
    };
    parse_csv_reader(
        text_reader(BufReader::new(file)).map_err(input_error)?,
        delimiter,
    )
    .map_err(input_error)
}

/// `export_queue_items_to_file`: CSV (UTF-8 BOM, CRLF, minimal quoting) or
/// TXT (`url | filename | mode`). Returns the number of rows written.
pub fn export_queue_items(items: &[BatchItem], path: &Path) -> Result<usize, String> {
    use cyoa_storage::atomic_io::atomic_write_with;

    let rows = items.iter().filter_map(|item| {
        let url = item.url.trim();
        let mode = item.mode.trim();
        (!url.is_empty()).then_some([
            url,
            item.filename.trim(),
            if mode.is_empty() { "auto" } else { mode },
        ])
    });
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut count = 0;
    match ext.as_str() {
        "txt" => {
            const UNREPRESENTABLE: &str =
                "TXT cannot preserve pipes or line breaks in queue fields; export as CSV instead";
            if rows
                .clone()
                .flatten()
                .any(|field| field.contains(['|', '\r', '\n']))
            {
                return Err(UNREPRESENTABLE.into());
            }
            atomic_write_with(path, |file| {
                let mut out = io::BufWriter::new(file);
                for [url, filename, mode] in rows {
                    writeln!(out, "{url} | {filename} | {mode}")?;
                    count += 1;
                }
                out.flush()
            })
            .map_err(|error| error.to_string())?;
        }
        "csv" => {
            atomic_write_with(path, |file| {
                file.write_all(b"\xef\xbb\xbf")?;
                let mut out = csv::WriterBuilder::new()
                    .terminator(csv::Terminator::CRLF)
                    .from_writer(file);
                out.write_record(["url", "filename", "mode"])?;
                for row in rows {
                    out.write_record(row)?;
                    count += 1;
                }
                out.flush()
            })
            .map_err(|error| error.to_string())?;
        }
        _ => return Err("Queue export supports .csv and .txt files only".into()),
    }
    Ok(count)
}

/// `_google_sheet_csv_export_url`.
pub fn google_sheet_csv_export_url(url: &str) -> String {
    let Ok(parsed) = url::Url::parse(url) else {
        return url.to_owned();
    };
    let path = parsed.path().strip_prefix("/spreadsheets/d/");
    let Some((id, published)) = path.and_then(|path| {
        let (path, published) = path.strip_prefix("e/").map_or((path, false), |p| (p, true));
        let id = path.split('/').next()?;
        (!id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)))
        .then_some((id, published))
    }) else {
        return url.to_owned();
    };
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str() != Some("docs.google.com")
    {
        return url.to_owned();
    }
    let gid = parsed
        .query_pairs()
        .chain(url::form_urlencoded::parse(
            parsed.fragment().unwrap_or_default().as_bytes(),
        ))
        .find_map(|(key, value)| {
            (key == "gid" && !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()))
                .then_some(value)
        });
    let gid = gid.as_deref().unwrap_or("0");
    if published {
        format!("https://docs.google.com/spreadsheets/d/e/{id}/pub?output=csv&gid={gid}")
    } else {
        format!("https://docs.google.com/spreadsheets/d/{id}/export?format=csv&gid={gid}")
    }
}

fn csv_line(line: &str) -> Vec<String> {
    csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(line.as_bytes())
        .records()
        .next()
        .and_then(Result::ok)
        .map(|r| r.iter().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// The parsing half of `import_queue_items_from_source` for a fetched body.
pub fn parse_remote_list(url: &str, text: &str) -> Vec<BatchItem> {
    let parsed = url::Url::parse(url).ok();
    let ext = remote_extension(parsed.as_ref());
    parse_remote_rows(&ext, text)
}

fn remote_extension(url: Option<&url::Url>) -> String {
    Path::new(url.map_or("", url::Url::path))
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn parse_remote_rows(ext: &str, text: &str) -> Vec<BatchItem> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let first_line = text
        .split(['\r', '\n'])
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'));
    let delimiter = first_line.and_then(header_delimiter);
    // An extensionless share link serving `URL | filename | mode` rows is a
    // TXT list too; read as CSV, the whole row would become the URL.
    let is_txt = match (ext, delimiter) {
        ("txt", None | Some(b',')) => true,
        ("csv", _) | (_, Some(_)) => false,
        _ => first_line.is_some_and(|line| line.contains('|')),
    };
    let mut rows: Vec<Vec<String>> = Vec::new();
    if is_txt {
        for raw in text.split(['\r', '\n']) {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let csv_header = rows.first().is_some_and(|r| {
                r.iter()
                    .any(|f| URL_COLS.contains(&f.trim().to_lowercase().as_str()))
            });
            if let Some((first, _)) = line.split_once('|')
                && (is_probable_url(first)
                    || URL_COLS.contains(&first.trim().to_lowercase().as_str()))
                && (!csv_header || !first.contains(','))
            {
                rows.push(
                    line.split('|')
                        .take(3)
                        .map(|f| f.trim().to_owned())
                        .collect(),
                );
                continue;
            }
            let literal = is_probable_url(line);
            let csv_row = csv_line(line);
            let csv_mode = csv_row
                .get(2)
                .map(|m| m.trim().to_lowercase().replace(['-', ' '], "_"))
                .unwrap_or_default();
            let comma_in_url = literal
                && url::Url::parse(line).is_ok_and(|u| {
                    u.path().contains(',')
                        || u.query().is_some_and(|q| q.contains(','))
                        || u.fragment().is_some_and(|f| f.contains(','))
                });
            if !csv_header && !BATCH_VALID_MODES.contains(&csv_mode.as_str()) && comma_in_url {
                rows.push(vec![line.to_owned()]);
            } else {
                rows.push(csv_row);
            }
        }
    } else {
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .delimiter(delimiter.unwrap_or(b','))
            .from_reader(text.as_bytes());
        rows = reader
            .records()
            .filter_map(Result::ok)
            .map(|r| r.iter().map(str::to_owned).collect())
            .collect();
    }
    let rows = rows.iter().filter(|row| {
        row.first()
            .is_some_and(|first| !first.trim_start().starts_with('#'))
    });
    let Some(first) = rows.clone().next() else {
        return Vec::new();
    };
    let header: Vec<String> = first.iter().map(|c| c.trim().to_lowercase()).collect();
    let mut items = Vec::new();
    let mut add = |url: &str, filename: &str, mode: &str| {
        let (url, filename) = (url.trim(), filename.trim());
        if url.starts_with('#') || !is_probable_url(url) {
            return;
        }
        items.push(BatchItem {
            url: url.into(),
            filename: filename.into(),
            mode: normalize_batch_mode(mode),
        });
    };
    fn get(row: &[String], index: Option<usize>) -> &str {
        index.and_then(|i| row.get(i)).map_or("", String::as_str)
    }
    if header.iter().any(|h| URL_COLS.contains(&h.as_str())) {
        let find = |names: &[&str]| header.iter().position(|h| names.contains(&h.as_str()));
        let (u, f, m) = (find(URL_COLS).or(Some(0)), find(NAME_COLS), find(MODE_COLS));
        for row in rows.skip(1) {
            add(get(row, u), get(row, f), get(row, m));
        }
    } else {
        for row in rows {
            add(get(row, Some(0)), get(row, Some(1)), get(row, Some(2)));
        }
    }
    items
}

/// Python `_REMOTE_BATCH_MAX_BYTES`.
pub const REMOTE_BATCH_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// `import_queue_items_from_source`: a local file, or an http(s) list
/// (remote CSV/TXT, Google Sheets share links). Errors read as an empty list.
pub async fn import_batch_source(
    client: &cyoa_net::client::FetchClient,
    source: &str,
    cancel: &tokio_util::sync::CancellationToken,
) -> Vec<BatchItem> {
    let source = source.trim();
    if source.is_empty() {
        return Vec::new();
    }
    if Path::new(source).is_file() {
        return import_batch_file(Path::new(source)).unwrap_or_default();
    }
    match import_remote_list(client, source, cancel).await {
        Ok(items) => items,
        Err(e) => {
            tracing::error!("Failed to import remote list: {e}");
            Vec::new()
        }
    }
}

/// Fetch and parse a remote queue, distinguishing errors from an empty queue.
pub async fn import_remote_list(
    client: &cyoa_net::client::FetchClient,
    source: &str,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<Vec<BatchItem>, BatchError> {
    use cyoa_net::client::{
        FetchClient, FetchError, FetchOptions,
        header::{CONTENT_TYPE, HeaderValue, USER_AGENT},
    };

    let source = source.trim();
    let mut url = url::Url::parse(source).map_err(|_| BatchError::InvalidRemoteUrl)?;
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
        return Err(BatchError::InvalidRemoteUrl);
    }
    if url.host_str() == Some("docs.google.com") && url.path().starts_with("/spreadsheets/") {
        url = url::Url::parse(&google_sheet_csv_export_url(source))
            .map_err(|_| BatchError::InvalidRemoteUrl)?;
    }
    let mut opts = FetchOptions {
        return_error_response: true,
        ..Default::default()
    };
    opts.headers
        .insert(USER_AGENT, HeaderValue::from_static("Mozilla/5.0"));
    let resp = client.get(&url, &opts, cancel).await?;
    if !resp.status.is_success() {
        return Err(BatchError::HttpStatus(resp.status.as_u16()));
    }
    let final_url = resp.final_url.clone();
    let content_type = resp
        .headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let mut content_type = content_type.split(';');
    let mime = content_type.next().unwrap_or_default().trim();
    let final_ext = remote_extension(Some(&final_url));
    let source_ext = remote_extension(Some(&url));
    let format = if matches!(final_ext.as_str(), "txt" | "csv") {
        final_ext.as_str()
    } else if mime.eq_ignore_ascii_case("text/csv") {
        "csv"
    } else if matches!(source_ext.as_str(), "txt" | "csv") {
        source_ext.as_str()
    } else if mime.eq_ignore_ascii_case("text/plain") {
        "txt"
    } else {
        ""
    };
    let charset = content_type
        .filter_map(|p| p.split_once('='))
        .find_map(|(key, value)| {
            key.trim()
                .eq_ignore_ascii_case("charset")
                .then(|| value.trim().trim_matches(['\'', '"']).to_ascii_lowercase())
        })
        .unwrap_or_default();
    let body = FetchClient::bytes(resp, REMOTE_BATCH_MAX_BYTES).await?;
    if cancel.is_cancelled() {
        return Err(FetchError::Cancelled.into());
    }
    let has_bom = [
        b"\xef\xbb\xbf".as_slice(),
        b"\xff\xfe",
        b"\xfe\xff",
        b"\x00\x00\xfe\xff",
    ]
    .iter()
    .any(|prefix| body.starts_with(prefix));
    let text = if has_bom {
        decode(&body).ok_or(BatchError::RemoteEncoding)?
    } else {
        cyoa_parse::project::decode_with_charset(&body, &charset)
            .unwrap_or_else(|| cyoa_parse::project::try_decode_bytes(&body, ""))
    };
    Ok(parse_remote_rows(format, &text))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    fn extensionless_csv_keeps_columns() {
        let dir = std::env::temp_dir().join(format!("cyoa-batch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("queue");
        std::fs::write(
            &p,
            "url,filename,mode
https://example.test/game,MyGame,zip
",
        )
        .unwrap();
        let items = import_batch_file(&p).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].url, "https://example.test/game");
        assert_eq!(items[0].filename, "MyGame");
    }

    use super::*;

    #[test]
    fn extensionless_import_recognizes_delimiters_and_url_aliases() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue");
        for separator in [',', ';', '\t'] {
            std::fs::write(
                &path,
                format!("Link{separator}filename{separator}mode\r\nhttps://example.test/game{separator}MyGame{separator}zip\r\n"),
            )
            .unwrap();
            let items = import_batch_file(&path).unwrap();
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].url, "https://example.test/game");
            assert_eq!(items[0].filename, "MyGame");
            assert_eq!(items[0].mode, "zip");
        }
    }

    #[test]
    fn local_and_remote_csv_detect_headers_after_comments() {
        let dir = tempfile::tempdir().unwrap();
        let expected = [BatchItem {
            url: "https://example.test/game".into(),
            filename: "Game | Edition".into(),
            mode: "zip".into(),
        }];
        for (sep, ext) in [(';', "csv"), ('\t', ""), (',', "csv")] {
            let file = dir
                .path()
                .join(if ext.is_empty() { "queue" } else { "queue.csv" });
            let text = format!(
                " # exported queue\r\n\r\nfilename{sep}\"LINK\"{sep}mode\r\n\"Game | Edition\"{sep}https://example.test/game{sep}zip\r\n"
            );
            fs::write(&file, &text).unwrap();
            assert_eq!(import_batch_file(&file).unwrap(), expected);
            let url = format!(
                "https://lists.example/{}",
                file.file_name().unwrap().to_string_lossy()
            );
            assert_eq!(parse_remote_list(&url, &text), expected);
        }
    }

    #[test]
    fn invalid_txt_export_keeps_existing_destination() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("queue.txt");
        fs::write(&file, "previous queue").unwrap();
        let mut rows = vec![BatchItem {
            url: "https://example.test/game".into(),
            filename: "First".into(),
            mode: String::new(),
        }];
        rows.push(BatchItem {
            filename: "Game | Edition".into(),
            ..rows[0].clone()
        });
        assert!(export_queue_items(&rows, &file).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "previous queue");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        assert_eq!(export_queue_items(&rows[..1], &file).unwrap(), 1);
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "https://example.test/game | First | auto\n"
        );
    }

    #[test]
    fn remote_text_lists_support_bare_carriage_returns() {
        let text = "# queue\rhttps://a.example/ | First | zip\rhttps://b.example/\r";
        for url in [
            "https://lists.example/queue.txt",
            "https://lists.example/queue",
        ] {
            let items = parse_remote_list(url, text);
            assert_eq!(items.len(), 2);
            assert_eq!(items[0].filename, "First");
            assert_eq!(items[0].mode, "zip");
            assert_eq!(items[1].url, "https://b.example/");
        }
    }

    #[test]
    fn remote_queues_preserve_commas_and_use_headers_after_comments() {
        let text = "\u{feff}https://a.example/a,b.png\nhttps://a.example/c,d.png | Game | zip\n";
        let items = parse_remote_list("https://lists.example/queue.txt", text);
        assert_eq!(items[0].url, "https://a.example/a,b.png");
        assert_eq!(items[1].url, "https://a.example/c,d.png");
        assert_eq!(items[1].mode, "zip");
        let text = "# comment\nfilename,mode,url\nGame,zip,https://a.example/game\n";
        let items = parse_remote_list("https://lists.example/queue.csv", text);
        assert_eq!(items[0].filename, "Game");
        assert_eq!(items[0].mode, "zip");
    }

    #[test]
    fn sheet_export_uses_the_real_path_and_complete_numeric_gid() {
        assert_eq!(
            google_sheet_csv_export_url(
                "https://docs.google.com/spreadsheets/d/AbC-1_x/edit?gid=12abc#gid=42"
            ),
            "https://docs.google.com/spreadsheets/d/AbC-1_x/export?format=csv&gid=42"
        );
        assert_eq!(
            google_sheet_csv_export_url(
                "https://docs.google.com/spreadsheets/d/e/Published-Id/pubhtml?gid=9"
            ),
            "https://docs.google.com/spreadsheets/d/e/Published-Id/pub?output=csv&gid=9"
        );
        let unrelated = "https://docs.google.com/other?next=/spreadsheets/d/AbC-1_x";
        assert_eq!(google_sheet_csv_export_url(unrelated), unrelated);
    }

    #[test]
    fn malformed_local_files_report_their_actual_error() {
        let dir = tempfile::tempdir().unwrap();
        let text = dir.path().join("queue.txt");
        let workbook = dir.path().join("queue.xlsx");
        fs::write(&text, b"\xff\xfea\x00b").unwrap();
        fs::write(&workbook, b"invalid workbook").unwrap();
        assert!(matches!(import_batch_file(&text), Err(BatchError::Encoding(p)) if p == text));
        assert!(
            matches!(import_batch_file(&workbook), Err(BatchError::Workbook { path, .. }) if path == workbook)
        );
    }

    #[test]
    fn xlsx_import_handles_far_apart_cells_without_a_rectangular_allocation() {
        use std::io::{Read, Write};
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("sparse.xlsx");
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/batch/in/basic.xlsx");
        let mut original = zip::ZipArchive::new(fs::File::open(fixture).unwrap()).unwrap();
        let mut sparse = zip::ZipWriter::new(fs::File::create(&output).unwrap());
        for index in 0..original.len() {
            let mut entry = original.by_index(index).unwrap();
            let name = entry.name().unwrap().into_owned();
            sparse
                .start_file(&name, zip::write::SimpleFileOptions::default())
                .unwrap();
            if name == "xl/worksheets/sheet1.xml" {
                let mut sheet = String::new();
                entry.read_to_string(&mut sheet).unwrap();
                let sheet = sheet.replace("A1:C7", "A1:XFD1048576").replace("</sheetData>",
                    r#"<row r="1048576"><c r="A1048576" t="inlineStr"><is><t>https://last.example/</t></is></c><c r="XFD1048576" t="n"><v>99</v></c></row></sheetData>"#);
                sparse.write_all(sheet.as_bytes()).unwrap();
            } else {
                io::copy(&mut entry, &mut sparse).unwrap();
            }
        }
        sparse.finish().unwrap();
        let items = import_batch_file(&output).unwrap();
        assert_eq!(items.len(), 5);
        assert_eq!(items.last().unwrap().url, "https://last.example/");
    }

    #[test]
    fn xls_import_keeps_far_apart_cells_sparse_and_only_reads_first_sheet() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/batch/in/sparse_legacy.xls");
        let file = BufReader::new(fs::File::open(&path).unwrap());
        let cells = calamine::Xls::read_first_sheet_cells(file).unwrap();
        assert_eq!(cells.len(), 9);
        assert!(
            cells
                .iter()
                .any(|cell| cell.get_position() == (65_535, 255))
        );
        assert_eq!(
            import_batch_file(&path).unwrap(),
            [
                BatchItem {
                    url: "https://first.example/project".into(),
                    filename: "Café".into(),
                    mode: "website_zip".into(),
                },
                BatchItem {
                    url: "https://last.example/project".into(),
                    filename: "12345".into(),
                    mode: String::new(),
                },
            ]
        );
    }

    #[test]
    fn local_utf8_queues_stream_across_buffer_boundaries_and_keep_csv_quotes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.txt");
        let text = format!(
            "# comment\rhttps://example.test/{} | Wide | zip\rhttps://last.example/\n",
            "a".repeat(17_000)
        );
        fs::write(&path, &text).unwrap();
        assert_eq!(import_batch_file(&path).unwrap(), parse_txt(&text));
        let path = dir.path().join("quoted.csv");
        fs::write(
            &path,
            "\u{feff}url,filename,mode\nhttps://last.example/,\"Long,\nquoted\",zip\n",
        )
        .unwrap();
        let rows = import_batch_file(&path).unwrap();
        assert_eq!(rows[0].filename, "Long,\nquoted");
    }

    #[test]
    fn rejects_truncated_unicode_code_units() {
        assert_eq!(decode(b"\xff\xfea\x00"), Some("a".into()));
        assert_eq!(decode(b"\xff\xfea\x00b"), None);
        assert_eq!(decode(b"\x00\x00\xfe\xff\x00\x00\x00a"), Some("a".into()));
        assert_eq!(decode(b"\x00\x00\xfe\xff\x00\x00\x00a\x00"), None);
    }

    #[test]
    fn local_wide_lists_stream_and_sniff_delimiters() {
        let dir = tempfile::tempdir().unwrap();
        let name = format!("{}🎲, Café", "a".repeat(9_001));
        let text = format!("url;filename;mode\r\nhttps://example.test/game;{name};zip\r\n");
        let path = dir.path().join("wide");
        for (width, be) in [(2, false), (2, true), (4, false), (4, true)] {
            let mut bytes = match (width, be) {
                (2, false) => b"\xff\xfe".to_vec(),
                (2, true) => b"\xfe\xff".to_vec(),
                (4, false) => b"\xff\xfe\x00\x00".to_vec(),
                _ => b"\x00\x00\xfe\xff".to_vec(),
            };
            if width == 2 {
                bytes.extend(
                    text.encode_utf16()
                        .flat_map(|c| if be { c.to_be_bytes() } else { c.to_le_bytes() }),
                );
            } else {
                bytes.extend(text.chars().flat_map(|c| {
                    if be {
                        (c as u32).to_be_bytes()
                    } else {
                        (c as u32).to_le_bytes()
                    }
                }));
            }
            fs::write(&path, &bytes).unwrap();
            let items = import_batch_file(&path).unwrap();
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].filename, name);
            assert_eq!(items[0].mode, "zip");
            bytes.pop();
            fs::write(&path, bytes).unwrap();
            assert!(matches!(
                import_batch_file(&path),
                Err(BatchError::Encoding(_))
            ));
        }
    }

    #[test]
    fn txt_accepts_cr_only_line_endings() {
        let items = parse_txt("# comment\rhttps://example.org/a\r");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].url, "https://example.org/a");
    }

    #[test]
    fn matches_python_importer_fixture() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/batch");
        let expected: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join("expected.json")).unwrap()).unwrap();
        let mut bad = Vec::new();
        for (name, want) in expected.as_object().unwrap() {
            if name == "unknown.ext" {
                // Documented difference (CHANGELOG v1.1.9): Rust reads an
                // unknown extension as a URL list (CSV fallback); Python
                // warns "Unsupported import file" and imports nothing.
                continue;
            }
            let path = if name == "__missing__" {
                root.join("in/nope.txt")
            } else {
                root.join("in").join(name)
            };
            let got: Vec<serde_json::Value> = import_batch_file(&path)
                .unwrap()
                .into_iter()
                .map(|i| serde_json::json!({"url": i.url, "filename": i.filename, "mode": i.mode}))
                .collect();
            if &serde_json::Value::Array(got.clone()) != want {
                bad.push(format!("{name}:\n  rust={got:?}\n  py  ={want}"));
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    #[test]
    fn mode_aliases() {
        assert_eq!(normalize_batch_mode(" ICC "), "website_zip");
        assert_eq!(normalize_batch_mode("icc-folder"), "website_folder");
        assert_eq!(normalize_batch_mode("Cyoap Vue Zip"), "cyoap_vue_zip");
        assert_eq!(normalize_batch_mode("nope"), "");
    }
}
