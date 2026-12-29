//! Port of `project/parse.py` (project payload detection/extraction). Draft: Luna
//! (luna_review, 2026-11-18); saved and verified against Python fixtures by Claude.
//! Not reproduced: Python's optional chardet/charset_normalizer detection for
//! non-UTF-8 bytes (Rust tries the same fixed fallback encodings, then latin-1).
use encoding_rs::{BIG5, EUC_KR, Encoding, SHIFT_JIS, UTF_8, WINDOWS_1252};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

const IMAGE_FIELDS: &[&str] = &[
    "image",
    "backgroundImage",
    "rowBackgroundImage",
    "objectBackgroundImage",
    "defaultImage",
    "bgImage",
    "bg",
    "img",
    "thumbnail",
    "coverImage",
    "headerImage",
    "icon",
    "portrait",
    "avatar",
    "picture",
    "addonBackgroundImage",
    "rowBorderImage",
    "objectBorderImage",
    "addonBorderImage",
    "backpackBgImage",
    "loadingBgImage",
    "favicon",
    "negativeImage",
    "selectedImage",
    "unselectedImage",
    "borderImage",
    "loadingImage",
    "rowImage",
    "choiceImage",
];

const PROJECT_FIELDS: &[&str] = &[
    "rows",
    "backpack",
    "cards",
    "sections",
    "scenes",
    "pages",
    "tabs",
    "choices",
    "name",
    "title",
    "author",
    "theme",
    "meta",
    "character",
    "points",
    "imageSets",
    "templates",
    "objects",
    "groups",
    "words",
    "variables",
    "defaultRowTitle",
    "defaultChoiceTitle",
    "pointTypes",
    "chapters",
    "version",
];

static MARKER_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)/\*!\s*Delete and replace this part.*?\*/").ok());
static REACTIVE_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:app|project)\s*=\s*[A-Za-z_$][\w$]*\s*\(\s*(\{)").ok());
static FALLBACK_RES: LazyLock<Vec<Option<Regex>>> = LazyLock::new(|| {
    [
        r"(?:app|project)\s*:\s*\{",
        r#""(?:app|project)"\s*:\s*\{"#,
        r"(?:const|let|var)\s+[A-Za-z_$][\w$]*\s*=\s*\{",
        r"return\s*\{",
    ]
    .iter()
    .map(|p| Regex::new(p).ok())
    .collect()
});
static KEYWORD_RES: LazyLock<Vec<Option<Regex>>> = LazyLock::new(|| {
    [
        r#"["\\']rows["\\']\s*:"#,
        r"\brows\s*:",
        r#"["\\']backpack["\\']\s*:"#,
        r"\bbackpack\s*:",
        r#"["\\']groups["\\']\s*:"#,
        r#"["\\']words["\\']\s*:"#,
    ]
    .iter()
    .map(|p| Regex::new(p).ok())
    .collect()
});

fn char_index(s: &str, byte: usize) -> usize {
    s.get(..byte.min(s.len())).map_or(0, |p| p.chars().count())
}

fn char_slice(s: &str, start: usize, end: usize) -> String {
    s.chars()
        .skip(start)
        .take(end.saturating_sub(start))
        .collect()
}

fn byte_of(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map_or(s.len(), |(i, _)| i)
}

fn find_char(s: &str, needle: &str, from: usize) -> Option<usize> {
    let byte_from = byte_of(s, from);
    s.get(byte_from..)?
        .find(needle)
        .map(|i| char_index(s, byte_from + i))
}

fn strict_decode(raw: &[u8], encoding: &'static Encoding) -> Option<String> {
    let (decoded, had_errors) = encoding.decode_without_bom_handling(raw);
    (!had_errors).then(|| decoded.into_owned())
}

fn encoding_label(label: &str) -> Option<&'static Encoding> {
    match label.to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" | "utf-8-sig" => Some(UTF_8),
        "cp1252" | "windows-1252" => Some(WINDOWS_1252),
        "shift-jis" | "shift_jis" | "sjis" => Some(SHIFT_JIS),
        "euc-kr" | "euckr" => Some(EUC_KR),
        "gb2312" | "gbk" => Encoding::for_label(b"gbk"),
        "big5" => Some(BIG5),
        _ => Encoding::for_label(label.as_bytes()),
    }
}

fn latin1(raw: &[u8]) -> String {
    raw.iter().map(|b| char::from(*b)).collect()
}

/// Decode bytes with an explicit charset, returning `None` on invalid data or
/// an unknown label. Callers that support BOMs should handle those first.
pub fn decode_with_charset(raw: &[u8], label: &str) -> Option<String> {
    match label.to_ascii_lowercase().as_str() {
        "latin-1" | "latin1" | "iso-8859-1" | "iso8859-1" => Some(latin1(raw)),
        "ascii" | "us-ascii" => raw.is_ascii().then(|| latin1(raw)),
        _ => encoding_label(label).and_then(|e| strict_decode(raw, e)),
    }
}

fn decode_utf16(bytes: &[u8], little: bool) -> Option<String> {
    let (chunks, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let units: Vec<u16> = chunks
        .iter()
        .map(|c| {
            if little {
                u16::from_le_bytes(*c)
            } else {
                u16::from_be_bytes(*c)
            }
        })
        .collect();
    String::from_utf16(&units).ok()
}

fn decode_utf32(bytes: &[u8], little: bool) -> Option<String> {
    let (chunks, rest) = bytes.as_chunks::<4>();
    if !rest.is_empty() {
        return None;
    }
    chunks
        .iter()
        .map(|c| {
            char::from_u32(if little {
                u32::from_le_bytes(*c)
            } else {
                u32::from_be_bytes(*c)
            })
        })
        .collect()
}

pub fn try_decode_bytes(raw: &[u8], preferred_encoding: &str) -> String {
    if let Some(rest) = raw.strip_prefix(b"\xff\xfe\x00\x00") {
        if let Some(s) = decode_utf32(rest, true) {
            return s;
        }
    } else if let Some(rest) = raw.strip_prefix(b"\x00\x00\xfe\xff") {
        if let Some(s) = decode_utf32(rest, false) {
            return s;
        }
    } else if let Some(rest) = raw.strip_prefix(b"\xff\xfe") {
        if let Some(s) = decode_utf16(rest, true) {
            return s;
        }
    } else if let Some(rest) = raw.strip_prefix(b"\xfe\xff")
        && let Some(s) = decode_utf16(rest, false)
    {
        return s;
    }
    if let Ok(s) = std::str::from_utf8(raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(raw)) {
        return s.to_owned();
    }
    let latin = [
        "latin-1",
        "iso-8859-1",
        "iso8859-1",
        "windows-1252",
        "cp1252",
        "cp1006",
        "ascii",
    ];
    if !preferred_encoding.is_empty()
        && !latin
            .iter()
            .any(|e| preferred_encoding.eq_ignore_ascii_case(e))
        && let Some(s) = decode_with_charset(raw, preferred_encoding)
    {
        return s;
    }
    for label in ["shift-jis", "euc-kr", "gb2312", "big5"] {
        if let Some(s) = decode_with_charset(raw, label) {
            return s;
        }
    }
    latin1(raw)
}

pub fn is_zip_bytes(raw: &[u8]) -> bool {
    raw.starts_with(b"PK\x03\x04")
}

pub fn project_object_score(obj: &Value) -> i32 {
    let Some(map) = obj.as_object() else { return 0 };
    let mut score = 0;
    for key in IMAGE_FIELDS {
        if map.contains_key(*key) {
            score += 3;
        }
    }
    for key in PROJECT_FIELDS {
        if map.contains_key(*key) {
            score += 1;
        }
    }
    if map.get("rows").is_some_and(Value::is_array) {
        score += 3;
    }
    if map.get("backpack").is_some_and(Value::is_array) {
        score += 2;
    }
    if map.get("groups").is_some_and(Value::is_array) {
        score += 1;
    }
    score
}

pub fn looks_like_project_object(obj: &Value) -> bool {
    let Some(map) = obj.as_object() else {
        return false;
    };
    if is_bare_styling_object(map) {
        return false;
    }
    project_object_score(obj) >= 4
        || map
            .get("app")
            .is_some_and(|app| project_object_score(app) >= 4)
}

/// An ICC `styling` block on its own (editor defaults bundled in a custom
/// engine's script): image-field names such as `backgroundImage` but no
/// story structure. It must not be mistaken for the project.
fn is_bare_styling_object(map: &serde_json::Map<String, Value>) -> bool {
    const STRUCTURE: &[&str] = &[
        "rows", "backpack", "cards", "sections", "scenes", "pages", "choices", "app",
    ];
    if STRUCTURE.iter().any(|k| map.contains_key(*k)) {
        return false;
    }
    let toggles = map.keys().filter(|k| k.ends_with("IsOn")).count();
    toggles >= 10 || map.contains_key("objectBorderRadiusTopLeft")
}

fn key_pattern(key: &str) -> Option<Regex> {
    // Python compiles this pattern with `re.IGNORECASE`.
    Regex::new(&format!(r#"(?i)["\\']?{}["\\']?\s*:"#, regex::escape(key))).ok()
}

/// Emulates Python's `(?<![A-Za-z0-9_$])` lookbehind. A failed lookbehind
/// makes Python's engine retry one character later, so a rejected match is
/// retried from `start + 1` instead of being skipped entirely.
fn has_key_match(text: &str, key: &str) -> bool {
    let Some(re) = key_pattern(key) else {
        return false;
    };
    let mut from = 0;
    while from <= text.len() {
        let Some(m) = re.find_at(text, from) else {
            return false;
        };
        let ok = text[..m.start()]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'));
        if ok {
            return true;
        }
        from = m.start() + text[m.start()..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

pub fn looks_like_project_payload(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let parsed = parse_jsonish_text(text);
    let standalone = text.trim();
    if standalone.starts_with('{') && standalone.ends_with('}') && parsed.is_none() {
        return false;
    }
    if let Some(value) = parsed
        && value.is_object()
    {
        return looks_like_project_object(&value);
    }
    let sample: String = text.chars().take(300_000).collect();
    let lowered = sample.to_lowercase();
    let mut score = 0;
    for key in IMAGE_FIELDS {
        if has_key_match(&sample, key) {
            score += 3;
        }
    }
    // Python's payload heuristic scores only the first 21 keys (through
    // `variables`); `_project_object_score` is the one that uses all of them.
    for key in &PROJECT_FIELDS[..21] {
        if has_key_match(&sample, key) {
            score += 1;
        }
    }
    score >= 4
        || (sample.trim().starts_with('{')
            && sample.trim().ends_with('}')
            && (lowered.contains(r#""image""#)
                || lowered.contains(r#""rows""#)
                || lowered.contains(r#""backpack""#)))
}

pub fn extract_balanced_brace_block(text: &str, start_idx: usize) -> String {
    // Walk from the start brace only: collecting the whole text into a
    // `Vec<char>` per call made repeated candidate scans quadratic.
    let Some((start_byte, '{')) = text.char_indices().nth(start_idx) else {
        return String::new();
    };
    balanced_block_from_byte(text, start_byte)
}

/// [`extract_balanced_brace_block`] for a byte offset already known to hold
/// `{`, so callers walking many candidates avoid char-index rescans.
fn balanced_block_from_byte(text: &str, start_byte: usize) -> String {
    if text.as_bytes().get(start_byte) != Some(&b'{') {
        return String::new();
    }
    let tail = &text[start_byte..];
    let (mut depth, mut in_string, mut escaped, mut line_comment, mut block_comment) =
        (0_i32, false, false, false, false);
    let mut quote = '\0';
    let mut comment_open = 0_usize;
    let mut prev = '\0';
    let mut iter = tail.char_indices().peekable();
    let mut i = 0_usize;
    while let Some((byte, ch)) = iter.next() {
        let next = iter.peek().map_or('\0', |&(_, c)| c);
        let before = std::mem::replace(&mut prev, ch);
        let at = i;
        i += 1;
        if line_comment {
            if ch == '\r' || ch == '\n' {
                line_comment = false;
            }
            continue;
        }
        if block_comment {
            // `at > comment_open + 2`: the opening `/*`'s own `*` can't close it (`/*/`).
            if before == '*' && ch == '/' && at > comment_open + 2 {
                block_comment = false;
            }
            continue;
        }
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == quote {
                in_string = false;
            }
            continue;
        }
        if ch == '/' && next == '/' {
            line_comment = true;
            continue;
        }
        if ch == '/' && next == '*' {
            block_comment = true;
            comment_open = at;
            continue;
        }
        if ch == '"' || ch == '\'' {
            in_string = true;
            quote = ch;
            continue;
        }
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 {
                return tail[..byte + 1].to_owned();
            }
        }
    }
    String::new()
}

/// A block lifted out of a script must carry story structure as well:
/// custom engines bundle icon tables and style defaults whose field names
/// (`image`, `backgroundImage`) otherwise score like a project.
fn looks_like_js_project(block: &str) -> bool {
    if !looks_like_project_payload(block) {
        return false;
    }
    const STRUCTURE: &[&str] = &[
        "rows", "backpack", "cards", "sections", "scenes", "pages", "choices",
    ];
    let has = |v: &Value| {
        v.as_object().is_some_and(|m| {
            STRUCTURE.iter().any(|k| {
                m.get(*k)
                    .and_then(Value::as_array)
                    .is_some_and(|items| items.iter().any(Value::is_object))
            })
        })
    };
    // An empty ICC skeleton (`rows: [], backpack: []`) still counts.
    let skeleton = |v: &Value| {
        v.get("rows").is_some_and(Value::is_array) && v.get("backpack").is_some_and(Value::is_array)
    };
    match parse_jsonish_text(block) {
        Some(v) => has(&v) || skeleton(&v) || v.get("app").is_some_and(has),
        None => STRUCTURE.iter().any(|k| {
            Regex::new(&format!(r#"(?:^|[^\w$])["']?{k}["']?\s*:\s*\[\s*\{{"#))
                .is_ok_and(|re| re.is_match(block))
        }),
    }
}

fn block_at(text: &str, brace_idx: usize) -> Option<String> {
    let block = extract_balanced_brace_block(text, brace_idx);
    (!block.is_empty() && looks_like_js_project(&block)).then_some(block)
}

/// Heuristic: is byte `at` on a line that is a `//` comment? Stops a
/// commented-out declaration from winning over the live project.
const MAX_MARKER_CANDIDATES: usize = 512;

fn in_js_comment(text: &str, at: usize) -> bool {
    // Look back a bounded distance: on a giant minified line the comment
    // check must not rescan the whole prefix for every candidate.
    const LOOKBACK: usize = 64 * 1024;
    let mut from = at.saturating_sub(LOOKBACK);
    while !text.is_char_boundary(from) {
        from -= 1;
    }
    let before = &text[from..at];
    if from > 0 && !before.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        return false;
    }
    let line_start = before
        .rfind(['\n', '\r', '\u{2028}', '\u{2029}'])
        .map_or(0, |i| {
            i + before[i..].chars().next().map_or(1, char::len_utf8)
        });
    let line = &before[line_start..];
    // Only `//` at line start: `/*` also appears in strings like "image/*",
    // so block-comment detection would hide real projects in bundles.
    line.trim_start().starts_with("//")
}

pub fn extract_embedded_project_from_js(js_text: &str) -> Option<String> {
    if let Some(re) = MARKER_RE.as_ref() {
        for m in re.find_iter(js_text) {
            if in_js_comment(js_text, m.start()) {
                continue;
            }
            let end = char_index(js_text, m.end());
            if let Some(i) = find_char(js_text, "{", end)
                && let Some(block) = block_at(js_text, i)
            {
                return Some(block);
            }
        }
    }
    for (start_marker, end_marker) in [
        ("Store({state:{app:", "},getters"),
        ("state:{app:", "},getters"),
    ] {
        if js_text.contains(start_marker)
            && js_text.contains(end_marker)
            && let Some(i) = js_text
                .rfind(start_marker)
                .and_then(|p| find_char(js_text, "{", char_index(js_text, p + start_marker.len())))
            && let Some(end) = find_char(js_text, end_marker, i)
        {
            let candidate = char_slice(js_text, i, end);
            if let Some(b) = block_at(&candidate, 0) {
                return Some(b);
            }
        }
    }
    let markers = [
        "Store({state:{app:",
        "state:{app:",
        "__INITIAL_STATE__=",
        "__INITIAL_STATE__ =",
        "window.__INITIAL_STATE__=",
        "window.__INITIAL_STATE__ =",
        "window.__APP__=",
        "window.__APP__ =",
        "window.__NUXT__=",
        "window.__NUXT__ =",
        "app:{",
        r#""app":{"#,
        "project:{",
        r#""project":{"#,
    ];
    // Byte offsets throughout, plus a candidate budget: a script with
    // millions of `app:{};` repeats must not turn into quadratic work.
    let mut candidates = 0;
    'markers: for marker in markers {
        for (idx, _) in js_text.match_indices(marker) {
            candidates += 1;
            if candidates > MAX_MARKER_CANDIDATES {
                break 'markers;
            }
            let Some(brace) = js_text[idx..].find('{').map(|b| idx + b) else {
                break;
            };
            // A commented-out declaration must not win over the live one.
            if in_js_comment(js_text, idx) {
                continue;
            }
            let block = balanced_block_from_byte(js_text, brace);
            if !block.is_empty() && looks_like_js_project(&block) {
                return Some(block);
            }
        }
    }
    // Shared budget for the regex paths below, all on byte offsets: hostile
    // scripts full of near-miss markers must not cost quadratic time.
    let mut budget = MAX_MARKER_CANDIDATES * 4;
    let try_block = |brace: usize| {
        let block = balanced_block_from_byte(js_text, brace);
        (!block.is_empty() && looks_like_js_project(&block)).then_some(block)
    };
    if let Some(re) = REACTIVE_RE.as_ref() {
        for captures in re.captures_iter(js_text) {
            budget = budget.checked_sub(1)?;
            if let Some(m) = captures.get(1)
                && !in_js_comment(js_text, m.start())
                && let Some(block) = try_block(m.start())
            {
                return Some(block);
            }
        }
    }
    for re in FALLBACK_RES.iter().flatten() {
        for m in re.find_iter(js_text) {
            budget = budget.checked_sub(1)?;
            if in_js_comment(js_text, m.start()) {
                continue;
            }
            if let Some(i) = js_text[m.start()..].find('{').map(|b| m.start() + b)
                && let Some(block) = try_block(i)
            {
                return Some(block);
            }
        }
    }
    for re in KEYWORD_RES.iter().flatten() {
        for m in re.find_iter(js_text) {
            budget = budget.checked_sub(1)?;
            if in_js_comment(js_text, m.start()) {
                continue;
            }
            let at = m.start();
            let scan = at.saturating_sub(250_000);
            let mut brace = js_text[..at].rfind('{');
            while let Some(i) = brace {
                budget = budget.checked_sub(1)?;
                let block = balanced_block_from_byte(js_text, i);
                if !block.is_empty()
                    && at < i + block.len()
                    && block.chars().count() > 100
                    && looks_like_js_project(&block)
                {
                    return Some(block);
                }
                if i <= scan {
                    break;
                }
                brace = js_text[..i].rfind('{');
            }
        }
    }
    None
}

pub fn extract_json_like_block(text: &str) -> String {
    let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) else {
        return String::new();
    };
    if end < start {
        String::new()
    } else {
        text[start..=end].to_owned()
    }
}

pub fn parse_jsonish_text(text: &str) -> Option<Value> {
    if text.is_empty() {
        return None;
    }
    let trimmed = text.trim();
    let block = extract_json_like_block(text);
    let candidates = if !block.is_empty() && block != trimmed {
        vec![trimmed, block.as_str()]
    } else {
        vec![trimmed]
    };
    for candidate in candidates {
        if let Ok(mut value) = serde_json::from_str(candidate) {
            // Preserve integer tokens exactly. Project floats keep their
            // existing finite-f64 representation and overflow becomes null.
            let mut values = vec![&mut value];
            while let Some(item) = values.pop() {
                match item {
                    Value::Array(items) => values.extend(items),
                    Value::Object(items) => values.extend(items.values_mut()),
                    Value::Number(number) if number.as_str().contains(['.', 'e', 'E']) => {
                        *item = number
                            .as_f64()
                            .and_then(serde_json::Number::from_f64)
                            .map_or(Value::Null, Value::Number);
                    }
                    _ => {}
                }
            }
            return Some(value);
        }
        if let Some(value) = json5_bounded(candidate) {
            return Some(value);
        }
    }
    None
}

/// Maximum `[`/`{` nesting handed to json5, whose deserializer recurses
/// without a depth guard (deep input would overflow the stack).
const JSON5_MAX_DEPTH: usize = 128;

/// `json5::from_str`, refused for input nested deeper than
/// `JSON5_MAX_DEPTH`. Strings and comments are skipped while counting.
pub fn json5_bounded(text: &str) -> Option<Value> {
    let b = text.as_bytes();
    let mut i = 0;
    let mut stack = Vec::new();
    let mut expects_value = true;
    let mut wide = Vec::new();
    while i < b.len() {
        match b[i] {
            q @ (b'"' | b'\'') => {
                expects_value = false;
                i += 1;
                while i < b.len() && b[i] != q {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len()
                    && !matches!(b[i], b'\n' | b'\r')
                    && !b[i..].starts_with("\u{2028}".as_bytes())
                    && !b[i..].starts_with("\u{2029}".as_bytes())
                {
                    i += 1;
                }
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(b.len());
                continue;
            }
            opening @ (b'[' | b'{') => {
                stack.push(opening);
                if stack.len() > JSON5_MAX_DEPTH {
                    return None;
                }
                expects_value = opening == b'[';
            }
            b']' | b'}' => {
                stack.pop();
                expects_value = false;
            }
            b':' => expects_value = true,
            b',' => expects_value = stack.last() == Some(&b'['),
            b'0'..=b'9' | b'+' | b'-' if expects_value => {
                let start = i;
                i += 1;
                while b
                    .get(i)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || b"._+-".contains(c))
                {
                    i += 1;
                }
                if let Some(number) = wide_json5_integer(&text[start..i]) {
                    wide.push((start..i, number));
                }
                expects_value = false;
                continue;
            }
            _ => {
                let c = text[i..].chars().next()?;
                if !json5::char::is_json5_whitespace(c) && !json5::char::is_json5_line_terminator(c)
                {
                    expects_value = false;
                }
                i += c.len_utf8();
                continue;
            }
        }
        i += 1;
    }
    if wide.is_empty() {
        return json5::from_str(text).ok();
    }
    // Parse with two distinct marker sets. A literal string in the input
    // appears identically in both trees, even when written with escapes.
    let parse = |prefix: &str| {
        use std::fmt::Write;
        let mut input = String::with_capacity(text.len());
        let mut previous = 0;
        for (index, (span, _)) in wide.iter().enumerate() {
            input.push_str(&text[previous..span.start]);
            write!(input, "\"{prefix}{index}\"").ok()?;
            previous = span.end;
        }
        input.push_str(&text[previous..]);
        json5::from_str::<Value>(&input).ok()
    };
    let mut value = parse("cyoa-left-")?;
    restore_json5_integers(&mut value, parse("cyoa-right-")?, &wide)?;
    Some(value)
}

fn wide_json5_integer(token: &str) -> Option<serde_json::Number> {
    let digits = token.strip_prefix(['+', '-']).unwrap_or(token);
    if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        if hex.len() < 16 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut n = num_bigint::BigInt::parse_bytes(hex.as_bytes(), 16)?;
        if token.starts_with('-') {
            n = -n;
        }
        return n.to_string().parse().ok();
    }
    if digits.len() < 19 || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    token.strip_prefix('+').unwrap_or(token).parse().ok()
}

fn restore_json5_integers(
    left: &mut Value,
    right: Value,
    wide: &[(std::ops::Range<usize>, serde_json::Number)],
) -> Option<()> {
    match (&mut *left, right) {
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (l, r) in a.iter_mut().zip(b) {
                restore_json5_integers(l, r, wide)?;
            }
        }
        (Value::Object(a), Value::Object(b)) if a.len() == b.len() => {
            for (key, right) in b {
                restore_json5_integers(a.get_mut(&key)?, right, wide)?;
            }
        }
        (Value::String(a), Value::String(b)) if *a != b => {
            let index = a.strip_prefix("cyoa-left-")?;
            if b.strip_prefix("cyoa-right-")? != index {
                return None;
            }
            *left = Value::Number(wide.get(index.parse::<usize>().ok()?)?.1.clone());
        }
        (a, b) if *a == b => {}
        _ => return None,
    }
    Some(())
}

/// Python: `json.dumps(obj, ensure_ascii=False, separators=(",", ":"))` == serde_json compact.
pub fn normalize_project_payload_text(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let normalized = |v: Value| -> Option<String> {
        if v.is_object() && looks_like_project_object(&v) {
            serde_json::to_string(&v).ok()
        } else {
            None
        }
    };
    if let Some(value) = parse_jsonish_text(text)
        && let Some(s) = normalized(value)
    {
        return Some(s);
    }
    let cleaned = extract_json_like_block(text);
    if !cleaned.is_empty()
        && let Some(value) = parse_jsonish_text(&cleaned)
        && let Some(s) = normalized(value)
    {
        return Some(s);
    }
    None
}

pub fn extract_project_text_from_payload(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    if let Some(s) = normalize_project_payload_text(text) {
        return Some(s);
    }
    let embedded = extract_embedded_project_from_js(text)?;
    normalize_project_payload_text(&embedded).or(Some(embedded))
}

// TODO(F-020): port extract_project_from_archive_bytes and _extract_website_from_archive_zip_name.

#[cfg(test)]
mod brace_comment_tests {
    use super::*;

    #[test]
    fn json5_preserves_wide_decimal_and_hex_integers_without_editing_strings() {
        let source = r#"{rows: [], image: "image.png",
            decimal: +123456789012345678901234567890,
            nested: [ /* comment */ -18446744073709551617, 0x100000000000000000000000000000000,
                -0x10000000000000000, 1.234567890123456789e19 ],
            markers: ["cyoa-left-0", "\u0063yoa-right-2", "123456789012345678901"],
            "123456789012345678901": 4,
            duplicate: 99999999999999999999999999, duplicate: "last"}"#;
        let parsed = json5_bounded(source).unwrap_or_default();
        assert_eq!(
            parsed["decimal"].to_string(),
            "123456789012345678901234567890"
        );
        assert_eq!(parsed["nested"][0].to_string(), "-18446744073709551617");
        assert_eq!(
            parsed["nested"][1].to_string(),
            "340282366920938463463374607431768211456"
        );
        assert_eq!(parsed["nested"][2].to_string(), "-18446744073709551616");
        assert!(parsed["nested"][3].is_f64());
        assert_eq!(
            parsed["markers"],
            serde_json::json!(["cyoa-left-0", "cyoa-right-2", "123456789012345678901"])
        );
        assert_eq!(parsed["123456789012345678901"], 4);
        assert_eq!(parsed["duplicate"], "last");
        assert!(json5_bounded("{123456789012345678901: 1}").is_none());
    }

    #[test]
    fn json5_accepts_comments_strings_keys_and_extended_numbers() {
        let parsed = json5_bounded(
            r#"{ // real comment
                $url: "https://example.test/a/*literal*/", _text: 'it\'s \\ fine',
                hex: 0x2a, numbers: [Infinity, -Infinity, NaN,],
            }"#,
        );
        assert_eq!(
            parsed,
            Some(serde_json::json!({
                "$url": "https://example.test/a/*literal*/",
                "_text": "it's \\ fine",
                "hex": 42,
                "numbers": [null, null, null],
            }))
        );
    }

    #[test]
    fn json5_refuses_deep_nesting() {
        let deep = format!("{}0{}", "[".repeat(100_000), "]".repeat(100_000));
        assert!(json5_bounded(&deep).is_none());
        for separator in ['\r', '\u{2028}', '\u{2029}'] {
            assert!(json5_bounded(&format!("// comment{separator}{deep}")).is_none());
        }
        assert!(json5_bounded("{a: [1, '[[[', /* [[[ */ 2],}").is_some());
    }

    #[test]
    fn commented_out_app_marker_does_not_win() {
        let js = "// app:{rows:[{title:'Preview'}]}
const current={rows:[{title:'Live'}]};";
        let got = extract_embedded_project_from_js(js).unwrap_or_default();
        assert!(!got.contains("Preview"), "{got}");
    }

    #[test]
    fn icon_tables_and_style_defaults_are_not_projects() {
        let js = r#"const ICONS = {
  back: '<path d="M15 18"/>', rows: '<path d="M3 6h18"/>', image: '<rect/>', icon: '<g/>',
  title: 'x', name: 'y', theme: 'z'
};
const app = {selFilterBlurIsOn: false, backgroundImage: '', rowBackgroundImage: '', objectBackgroundImage: '',
  aIsOn: 1, bIsOn: 1, cIsOn: 1, dIsOn: 1, eIsOn: 1, fIsOn: 1, gIsOn: 1, hIsOn: 1, iIsOn: 1, jIsOn: 1};"#;
        assert_eq!(extract_embedded_project_from_js(js), None);
    }

    #[test]
    fn many_empty_app_markers_stay_fast() {
        let js = "app:{};".repeat(300_000);
        let started = std::time::Instant::now();
        let _ = extract_embedded_project_from_js(&js);
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
    }

    #[test]
    fn commented_out_declaration_does_not_win() {
        let js = "// const preview = {rows: []};\nconst current = {rows: [{title: 'Live'}]};";
        let got = extract_embedded_project_from_js(js).unwrap_or_default();
        assert!(got.contains("Live"), "{got}");
    }

    #[test]
    fn opening_star_does_not_close_block_comment() {
        let text = "{ /*/ } */ rows: [] }";
        assert_eq!(extract_balanced_brace_block(text, 0), text);
        assert_eq!(extract_balanced_brace_block("{/**/a}", 0), "{/**/a}");
    }
}
