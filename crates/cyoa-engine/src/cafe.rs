#![allow(clippy::collapsible_if, clippy::needless_bool)]
use crate::{
    fetch_plan::python_urljoin,
    localize::{py_hostname, py_urlparse},
    website::html::{self, Element, Node},
};
use cyoa_core::url::{canonicalize_url, is_probable_url};
use cyoa_parse::project::{extract_project_text_from_payload, looks_like_project_payload};

/// Python `_looks_like_custom_viewer_html`: hand-written CYOA viewers.
fn looks_like_custom_viewer_html(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        ("id=\"cyoa-container\"", "game_data"),
        ("id='cyoa-container'", "game_data"),
        ("id=\"bg-music\"", "point-bar"),
        ("id='bg-music'", "point-bar"),
    ]
    .iter()
    .any(|(a, b)| lower.contains(a) && lower.contains(b))
}
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex, PoisonError},
    time::{Duration, Instant},
};

const FIELDS: &[&str] = &[
    "iframe_url",
    "iframeUrl",
    "url",
    "link",
    "source",
    "embed",
    "project_url",
    "game_url",
];
/// Python `_html_candidates`' `["\']field["\']\s*:\s*["\'](https?://[^"\']+)["\']`
/// scan of inline script text, one per [`FIELDS`] entry.
static SCRIPT_FIELD_RES: LazyLock<Vec<Option<Regex>>> = LazyLock::new(|| {
    FIELDS
        .iter()
        .map(|f| {
            Regex::new(&format!(
                r#"(?i)["']{}["']\s*:\s*["'](https?://[^"']+)["']"#,
                regex::escape(f)
            ))
            .ok()
        })
        .collect()
});
const TTL: Duration = Duration::from_secs(6 * 3600);
const MISS_TTL: Duration = Duration::from_secs(60);
const MAX_CACHE: usize = 256;
#[derive(Clone)]
struct Entry<T> {
    expires: Instant,
    value: T,
}
#[derive(Default)]
struct Caches {
    resolver: HashMap<String, Entry<String>>,
    records: HashMap<String, Entry<Value>>,
    misses: HashMap<String, Instant>,
}
static CACHES: LazyLock<Mutex<Caches>> = LazyLock::new(|| Mutex::new(Caches::default()));
fn lock() -> std::sync::MutexGuard<'static, Caches> {
    CACHES.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Debug)]
pub struct CafeResponse {
    pub status: u16,
    pub content_type: String,
    pub text: String,
}
pub trait CafeFetch {
    fn fetch(&mut self, url: &str) -> Option<CafeResponse>;
}

pub fn classify_cyoa_cafe_record(record: Option<&Value>) -> &'static str {
    let Some(record) = record else {
        return "unknown";
    };
    if record
        .get("cyoa_pages")
        .and_then(Value::as_array)
        .is_some_and(|pages| {
            pages
                .iter()
                .any(|p| p.as_str().is_some_and(|s| !s.trim().is_empty()))
        })
    {
        return "static_pages";
    }
    if FIELDS.iter().any(|field| {
        record
            .get(*field)
            .and_then(Value::as_str)
            .is_some_and(is_probable_url)
    }) {
        "linked_viewer"
    } else {
        "unknown"
    }
}
/// First linked viewer URL of a record (`iframe_url`, `url`, …), if any.
pub fn linked_viewer_url(record: &Value) -> Option<String> {
    FIELDS.iter().find_map(|field| {
        record
            .get(*field)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|u| is_probable_url(u))
            .map(str::to_owned)
    })
}

pub fn build_cyoa_cafe_file_url(record: &Value, filename: &str) -> Result<String, String> {
    let collection = record
        .get("collectionId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let id = record
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let name = filename.trim();
    let valid = |s: &str| {
        !s.is_empty()
            && s.len() <= 80
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    if !valid(collection) || !valid(id) || name.is_empty() {
        return Err("invalid cyoa.cafe file metadata".into());
    }
    Ok(format!(
        "https://cyoa.cafe/api/files/{}/{}/{}",
        quote(collection),
        quote(id),
        quote(name)
    ))
}
pub fn clear_caches() {
    *lock() = Caches::default();
}
fn quote(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC)
        .to_string()
        .replace("%2D", "-")
        .replace("%2E", ".")
        .replace("%5F", "_")
        .replace("%7E", "~")
}
fn slug_url(slug: &str) -> String {
    format!(
        "https://cyoa.cafe/api/collections/games/records?filter={}&perPage=10",
        quote(&format!("slug='{}'", slug.trim()))
    )
}
fn record_id(url: &str) -> String {
    let Ok(n) = canonicalize_url(url.trim()) else {
        return String::new();
    };
    let p = py_urlparse(&n);
    if !p.netloc.eq_ignore_ascii_case("cyoa.cafe") {
        return String::new();
    }
    let parts: Vec<_> = p.path.split('/').filter(|x| !x.is_empty()).collect();
    if parts.len() != 2
        || !parts[0].eq_ignore_ascii_case("game")
        || parts[1].len() > 64
        || parts[1].is_empty()
        || !parts[1]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        String::new()
    } else {
        parts[1].to_owned()
    }
}
fn normalize(url: &str) -> Result<String, String> {
    let n = canonicalize_url(url).map_err(|_| "ValueError".to_owned())?;
    let p = py_urlparse(&n);
    if p.netloc.eq_ignore_ascii_case("cyoa.cafe") && p.path.starts_with("/game/") {
        Ok(format!(
            "{}://{}{}",
            p.scheme,
            p.netloc,
            p.path.trim_end_matches('/')
        ))
    } else {
        Ok(n)
    }
}
fn cache_get(key: &str) -> Option<String> {
    let now = Instant::now();
    let mut c = lock();
    if c.resolver.get(key).is_some_and(|e| e.expires > now) {
        c.resolver.get(key).map(|e| e.value.clone())
    } else {
        c.resolver.remove(key);
        None
    }
}
fn cache_put(key: &str, value: &str) {
    let now = Instant::now();
    let mut c = lock();
    if c.resolver.len() >= MAX_CACHE {
        if let Some(k) = c
            .resolver
            .iter()
            .min_by_key(|(_, e)| e.expires)
            .map(|(k, _)| k.clone())
        {
            c.resolver.remove(&k);
        }
    }
    c.resolver.insert(
        key.into(),
        Entry {
            expires: now + TTL,
            value: value.into(),
        },
    );
}
fn fetch_record_or_slug(
    id: &str,
    lookup_id: bool,
    mut fetch: impl FnMut(&str) -> Option<CafeResponse>,
) -> Option<CafeResponse> {
    if lookup_id {
        let response = fetch(&format!(
            "https://cyoa.cafe/api/collections/games/records/{}",
            quote(id)
        ))?;
        if response.status != 404 {
            return Some(response);
        }
    }
    fetch(&slug_url(id))
}

pub fn fetch_cyoa_cafe_record(f: &mut dyn CafeFetch, url: &str, refresh: bool) -> Option<Value> {
    let id = record_id(url);
    if id.is_empty() {
        return None;
    }
    let key = format!("record:{id}");
    let now = Instant::now();
    {
        let mut c = lock();
        if !refresh {
            if let Some(e) = c.records.get(&key) {
                if e.expires > now {
                    return Some(e.value.clone());
                }
                c.records.remove(&key);
            }
            if c.misses.get(&key).is_some_and(|e| *e > now) {
                return None;
            }
            c.misses.remove(&key);
        }
    }
    let response = fetch_record_or_slug(&id, refresh || !id.contains(['-', '_']), |u| f.fetch(u))?;
    let data = if response.status == 404 {
        None
    } else {
        if !(200..300).contains(&response.status) {
            return None;
        }
        let v = serde_json::from_str::<Value>(&response.text).ok()?;
        if v.get("id").and_then(Value::as_str) == Some(&id) {
            Some(v)
        } else {
            v.get("items").and_then(Value::as_array).and_then(|items| {
                items
                    .iter()
                    .find(|x| {
                        x.get("slug")
                            .and_then(Value::as_str)
                            .is_some_and(|s| s.eq_ignore_ascii_case(&id))
                    })
                    .cloned()
            })
        }
    };
    let mut c = lock();
    if let Some(v) = data.filter(|v| {
        v.get("id")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
    }) {
        if c.records.len() >= MAX_CACHE {
            if let Some(k) = c
                .records
                .iter()
                .min_by_key(|(_, e)| e.expires)
                .map(|(k, _)| k.clone())
            {
                c.records.remove(&k);
            }
        }
        c.misses.remove(&key);
        c.records.insert(
            key,
            Entry {
                expires: Instant::now() + TTL,
                value: v.clone(),
            },
        );
        Some(v)
    } else {
        // A confirmed miss (e.g. a deleted game) must not keep serving the
        // previously cached record.
        c.records.remove(&key);
        c.misses.insert(key, Instant::now() + MISS_TTL);
        if c.misses.len() > MAX_CACHE {
            if let Some(k) = c
                .misses
                .iter()
                .min_by_key(|(_, e)| *e)
                .map(|(k, _)| k.clone())
            {
                c.misses.remove(&k);
            }
        }
        None
    }
}

pub struct CafeResolver<'a> {
    fetcher: &'a mut dyn CafeFetch,
    visited: HashSet<String>,
    rejections: Vec<(String, String)>,
    responses: HashMap<String, CafeResponse>,
    #[allow(dead_code, reason = "kept for Python resolver signature parity")]
    timeout: u64,
    max_hops: usize,
    max_depth: usize,
}
impl<'a> CafeResolver<'a> {
    pub fn new(f: &'a mut dyn CafeFetch) -> Self {
        Self {
            fetcher: f,
            visited: HashSet::new(),
            rejections: Vec::new(),
            responses: HashMap::new(),
            timeout: 15,
            max_hops: 6,
            max_depth: 4,
        }
    }
    fn fetch(&mut self, u: &str) -> Option<CafeResponse> {
        if let Some(r) = self.responses.get(u) {
            return Some(r.clone());
        }
        if self.visited.len() >= self.max_hops * 8 {
            return None;
        }
        let r = self.fetcher.fetch(u);
        if let Some(x) = &r {
            self.responses.insert(u.into(), x.clone());
        }
        r
    }
    fn candidates_json(&self, v: &Value, d: usize, out: &mut Vec<String>) {
        if d > self.max_depth {
            return;
        }
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    if FIELDS.contains(&k.as_str()) && x.as_str().is_some_and(is_probable_url) {
                        out.push(x.as_str().unwrap_or("").into())
                    } else if x.is_object() || x.is_array() {
                        self.candidates_json(x, d + 1, out)
                    }
                }
            }
            Value::Array(a) => {
                for x in a.iter().take(500) {
                    self.candidates_json(x, d + 1, out)
                }
            }
            _ => (),
        }
    }
    fn api_candidates(&mut self, n: &str) -> Vec<(String, String)> {
        let p = py_urlparse(n);
        let host = p.netloc.to_ascii_lowercase();
        let parts: Vec<_> = p.path.split('/').filter(|x| !x.is_empty()).collect();
        let responses = if host == "cyoa.cafe" && parts.len() >= 2 && parts[0] == "game" {
            fetch_record_or_slug(parts[1], true, |u| self.fetch(u))
                .into_iter()
                .collect()
        } else if host.ends_with(".cyoa.cafe")
            && let Some(slug) = parts.first()
        {
            let mut responses = Vec::new();
            for x in [format!("slug='{slug}'"), format!("iframe_url~'{slug}'")] {
                let url = format!(
                    "https://cyoa.cafe/api/collections/games/records?filter={}&perPage=10",
                    quote(&x)
                );
                responses.extend(self.fetch(&url));
            }
            responses
        } else {
            Vec::new()
        };
        let mut out = Vec::new();
        for r in responses {
            if r.status >= 400 {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&r.text) else {
                continue;
            };
            let mut cs = Vec::new();
            self.candidates_json(&v, 0, &mut cs);
            out.extend(cs.into_iter().map(|x| (x, "PocketBase API".into())));
        }
        out
    }
    fn html_candidates(&mut self, n: &str) -> Vec<(String, String)> {
        let Some(r) = self.fetch(n) else {
            return vec![];
        };
        if r.status == 404 || r.text.is_empty() {
            return vec![];
        }
        let Ok(doc) = html::parse(&r.text) else {
            return vec![];
        };
        let mut els = Vec::new();
        walk(&doc, &mut els);
        let mut out = Vec::new();
        for e in els.iter().filter(|e| e.name == "iframe") {
            let v = e.attr("src").unwrap_or("").trim();
            if !v.is_empty() {
                out.push((python_urljoin(n, v), "HTML iframe".into()));
            }
        }
        for e in els.iter().filter(|e| e.name == "script") {
            let text = element_text(e);
            let ty = e.attr("type").unwrap_or("").to_ascii_lowercase();
            let id = e.attr("id").unwrap_or("");
            if ty == "application/json"
                || ty == "application/ld+json"
                || id == "__NEXT_DATA__"
                || id == "__NUXT__"
            {
                if let Ok(data) = serde_json::from_str::<Value>(&text) {
                    let mut cs = Vec::new();
                    self.candidates_json(&data, 0, &mut cs);
                    out.extend(cs.into_iter().map(|u| (u, "embedded JSON".into())));
                }
            }
            for (field, re) in FIELDS.iter().zip(SCRIPT_FIELD_RES.iter()) {
                let Some(re) = re else { continue };
                for c in re.captures_iter(&text) {
                    if let Some(u) = c.get(1) {
                        out.push((
                            u.as_str().replace("\\/", "/"),
                            format!("script field {field}"),
                        ));
                    }
                }
            }
        }
        for e in els
            .iter()
            .filter(|e| e.name == "meta" && e.attr("property") == Some("og:url"))
        {
            let v = e.attr("content").unwrap_or("").trim();
            if !v.is_empty() {
                out.push((python_urljoin(n, v), "og:url".into()));
            }
        }
        for e in els
            .iter()
            .filter(|e| e.name == "link" && e.attr("rel").is_some_and(|x| x.contains("canonical")))
        {
            let v = e.attr("href").unwrap_or("").trim();
            if !v.is_empty() {
                out.push((python_urljoin(n, v), "canonical".into()));
            }
        }
        out
    }
    fn candidate_allowed(u: &str) -> bool {
        let p = py_urlparse(u);
        if !matches!(p.scheme.as_str(), "http" | "https") || p.netloc.is_empty() {
            return false;
        }
        let host = py_hostname(p.netloc);
        if host == "localhost"
            || host == "127.0.0.1"
            || host == "::1"
            || host.starts_with("10.")
            || host.starts_with("192.168.")
            || host.starts_with("172.16.")
        {
            return false;
        }
        let lower = u.to_ascii_lowercase();
        ![
            "github.com",
            "discord.com",
            "discord.gg",
            "twitter.com",
            "x.com",
            "facebook.com",
            "instagram.com",
            "reddit.com",
            "google-analytics.com",
            "googletagmanager.com",
        ]
        .iter()
        .any(|h| host == *h || host.ends_with(&format!(".{h}")))
            && !["/profile/", "/docs/", "/documentation/", "utm_"]
                .iter()
                .any(|x| lower.contains(x))
            && ![
                ".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg", ".mp3", ".mp4", ".woff",
                ".woff2", ".ttf", ".otf",
            ]
            .iter()
            .any(|x| p.path.to_ascii_lowercase().ends_with(x))
    }
    fn validate(&mut self, c: &str) -> bool {
        let Ok(u) = canonicalize_url(c) else {
            return false;
        };
        if !Self::candidate_allowed(&u) {
            self.rejections.push((u, "unsafe candidate".into()));
            return false;
        }
        if self.visited.contains(&u) {
            self.rejections.push((u, "already visited".into()));
            return false;
        }
        self.visited.insert(u.clone());
        let Some(r) = self.fetch(&u) else {
            self.rejections.push((u, "request failed".into()));
            return false;
        };
        if r.status == 404 {
            self.rejections.push((u, "HTTP 404".into()));
            return false;
        }
        if r.status >= 400 {
            self.rejections
                .push((u.clone(), format!("HTTP {}", r.status)));
            return false;
        }
        let text = &r.text;
        let ctype = r.content_type.to_lowercase();
        let parsed = py_urlparse(&u);
        let path = parsed.path.to_lowercase();
        if ctype.contains("json") || path.ends_with(".json") || path.ends_with(".txt") {
            if path.ends_with("dist/nodes/list.json") {
                return matches!(serde_json::from_str::<Value>(text), Ok(Value::Array(_)));
            }
            if path.ends_with("dist/platform.json") {
                return matches!(serde_json::from_str::<Value>(text), Ok(Value::Object(_)));
            }
            if extract_project_text_from_payload(text).is_some_and(|t| !t.is_empty())
                || looks_like_project_payload(text)
            {
                return true;
            }
        }
        let low = text.to_lowercase();
        const VIEWER_MARKERS: [&str; 11] = [
            "id=\"app\"",
            "id='app'",
            "interactive cyoa creator",
            "interactive cyoa",
            "project.json",
            "project.txt",
            "dist/platform.json",
            "dist/nodes/list.json",
            "window.app",
            "cyoa-viewer",
            "loading omnitrix",
        ];
        let custom = looks_like_custom_viewer_html(text);
        // Standard ICC viewer build (Vue CLI): the project may be embedded
        // in `js/app.*.js`, with no `project.json` endpoint to probe.
        let icc_build = low.contains("js/app.") && low.contains("js/chunk-vendors.");
        if VIEWER_MARKERS.iter().any(|m| low.contains(m)) || custom || icc_build {
            if parsed.netloc.to_lowercase() == "cyoa.cafe"
                && path.contains("/game/")
                && !["iframe", "project.json", "interactive cyoa creator"]
                    .iter()
                    .any(|m| low.contains(m))
                && !custom
            {
                self.rejections
                    .push((u, "metadata page, not viewer".into()));
                return false;
            }
            return true;
        }
        // Self-contained CSS/HTML-only CYOA published by the CYOA.CAFE core.
        if (ctype.contains("text/html")
            || low.starts_with("<!doctype html")
            || low.starts_with("<html"))
            && low.contains("<title>[cyoa]")
            && ["<main", "<input", "<label"]
                .iter()
                .all(|m| low.contains(m))
        {
            return true;
        }
        // Probe relative to the viewer's directory: drop `?query`/`#frag` before
        // appending the slash (`/play?lang=en` -> `/play/`).
        let stem = u.split(['?', '#']).next().unwrap_or(&u);
        let base = if stem.ends_with('/') {
            stem.to_owned()
        } else {
            format!("{stem}/")
        };
        let mut valid_platform = false;
        let mut valid_nodes = false;
        for endpoint in [
            "project.json",
            "project.txt",
            "dist/platform.json",
            "dist/nodes/list.json",
        ] {
            let ok = self.probe_project_endpoint(&python_urljoin(&base, endpoint));
            match endpoint {
                "dist/platform.json" => valid_platform = ok,
                "dist/nodes/list.json" => valid_nodes = ok,
                _ if ok => return true,
                _ => {}
            }
        }
        if valid_platform && valid_nodes {
            return true;
        }
        self.rejections
            .push((u, "no valid project/viewer signature".into()));
        false
    }
    /// Python `_probe_project_endpoint`.
    fn probe_project_endpoint(&mut self, url: &str) -> bool {
        let Some(r) = self.fetch(url) else {
            return false;
        };
        if r.status >= 400 {
            return false;
        }
        let text = r.text.trim();
        let path = py_urlparse(url).path.to_lowercase();
        if path.ends_with("dist/nodes/list.json") {
            return matches!(serde_json::from_str::<Value>(text), Ok(Value::Array(_)));
        }
        if path.ends_with("dist/platform.json") {
            return matches!(serde_json::from_str::<Value>(text), Ok(Value::Object(_)));
        }
        if path.ends_with("project.json") || path.ends_with("project.txt") {
            return extract_project_text_from_payload(text).is_some_and(|t| !t.is_empty())
                || looks_like_project_payload(text);
        }
        false
    }
    fn resolve_inner(&mut self, url: &str) -> Result<String, String> {
        let n = normalize(url)?;
        let p = py_urlparse(&n);
        let host = p.netloc.to_ascii_lowercase();
        if host != "cyoa.cafe" && !host.ends_with(".cyoa.cafe") {
            return Ok(n);
        }
        let cached = cache_get(&n);
        let authoritative = if host == "cyoa.cafe" {
            fetch_cyoa_cafe_record(self.fetcher, &n, cached.is_some()).and_then(|v| {
                FIELDS.iter().find_map(|f| {
                    v.get(*f)
                        .and_then(Value::as_str)
                        .filter(|x| is_probable_url(x))
                        .and_then(|x| canonicalize_url(x).ok())
                })
            })
        } else {
            None
        };
        // Python: discard a cached target the fresh record contradicts.
        let cached = match (cached, &authoritative) {
            (Some(c), Some(a)) if canonicalize_url(&c).unwrap_or_else(|_| c.clone()) != *a => {
                tracing::info!("Discarding stale CYOA.CAFE resolver cache: {c} (record says {a})");
                lock().resolver.remove(&n);
                None
            }
            (c, _) => c,
        };
        if let Some(c) = cached {
            if self.validate(&c) {
                return Ok(c);
            }
        }
        if let Some(c) = authoritative {
            if self.validate(&c) {
                cache_put(&n, &c);
                return Ok(c);
            }
        }
        if host.ends_with(".cyoa.cafe") && host != "cyoa.cafe" && self.validate(&n) {
            cache_put(&n, &n);
            return Ok(n);
        }
        let mut cs = self.api_candidates(&n);
        cs.extend(self.html_candidates(&n));
        if host.ends_with(".cyoa.cafe") && host != "cyoa.cafe" {
            cs.push((
                python_urljoin(&format!("{}/", n.trim_end_matches('/')), "game/"),
                "common /game/ route".into(),
            ));
        }
        if cs.is_empty() && host == "cyoa.cafe" && !record_id(&n).is_empty() {
            let _ = fetch_record_or_slug(&record_id(&n), true, |u| self.fetcher.fetch(u));
            let _ = self.fetcher.fetch(&n);
        }
        let mut seen = HashSet::new();
        for (raw, _) in cs.into_iter().take(self.max_hops * 8) {
            let joined = python_urljoin(&n, &raw);
            let Ok(c) = canonicalize_url(&joined) else {
                continue;
            };
            if !seen.insert(c.clone()) || c == n {
                continue;
            }
            if self.validate(&c) {
                cache_put(&n, &c);
                return Ok(c);
            }
        }
        let detail = self
            .rejections
            .iter()
            .rev()
            .take(5)
            .rev()
            .map(|(u, w)| format!("{u} ({w})"))
            .collect::<Vec<_>>()
            .join("; ");
        Err(format!(
            "No validated CYOA viewer target found for {n}.{}",
            if detail.is_empty() {
                " API/HTML candidates were unavailable.".into()
            } else {
                format!(" Rejected candidates: {detail}")
            }
        ))
    }
    pub fn resolve(&mut self, url: &str) -> Result<String, String> {
        self.resolve_inner(url)
    }
}
/// BeautifulSoup `tag.get_text("", strip=False)`: all descendant text
/// concatenated with no separator.
fn element_text(e: &Element) -> String {
    let mut s = String::new();
    for n in &e.children {
        match n {
            Node::Text(_, t) => s.push_str(t),
            Node::Element(ch) => s.push_str(&element_text(ch)),
        }
    }
    s
}
fn walk<'a>(e: &'a Element, out: &mut Vec<&'a Element>) {
    for n in &e.children {
        if let Node::Element(ch) = n {
            out.push(ch);
            walk(ch, out)
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::Value;
    struct Fake {
        site: Value,
        requests: Vec<String>,
    }
    impl CafeFetch for Fake {
        fn fetch(&mut self, url: &str) -> Option<CafeResponse> {
            self.requests.push(url.into());
            let v = self.site.get(url);
            if v.is_some_and(Value::is_null) {
                return None;
            }
            Some(CafeResponse {
                status: v
                    .and_then(|x| x.get("status"))
                    .and_then(Value::as_u64)
                    .unwrap_or(404) as u16,
                content_type: v
                    .and_then(|x| x.get("ct"))
                    .and_then(Value::as_str)
                    .unwrap_or("text/html")
                    .into(),
                text: v
                    .and_then(|x| x.get("text"))
                    .and_then(Value::as_str)
                    .unwrap_or("not found")
                    .into(),
            })
        }
    }
    #[test]
    fn refresh_falls_back_to_alphanumeric_slug_lookup() {
        let record = serde_json::json!({
            "id": "spacequestrecord",
            "slug": "spacequest",
            "iframe_url": "https://spacequest.cyoa.cafe/new/",
        });
        let mut fake = Fake {
            site: serde_json::json!({
                (slug_url("spacequest")): {
                    "status": 200,
                    "ct": "application/json",
                    "text": serde_json::json!({"items": [record]}).to_string(),
                },
            }),
            requests: vec![],
        };

        let found = fetch_cyoa_cafe_record(&mut fake, "https://cyoa.cafe/game/spacequest", true);
        assert_eq!(found, Some(record));
    }

    #[test]
    fn cafe_slug_lookup_requires_id_not_found() {
        let id = "abcdefghijklmno";
        let game = format!("https://cyoa.cafe/game/{id}");
        let lookup = format!("https://cyoa.cafe/api/collections/games/records/{id}");
        let slug = slug_url(id);
        let record = serde_json::json!({"id": "othergame", "slug": id});
        for response in [
            serde_json::json!({"status": 503}),
            Value::Null,
            serde_json::json!({"status": 200, "text": "{}"}),
        ] {
            let mut fake = Fake {
                site: serde_json::json!({
                    (lookup.clone()): response,
                    (slug.clone()): {
                        "status": 200,
                        "text": serde_json::json!({"items": [record]}).to_string(),
                    },
                }),
                requests: vec![],
            };

            assert_eq!(fetch_cyoa_cafe_record(&mut fake, &game, true), None);
            assert_eq!(fake.requests, [lookup.as_str()]);
            fake.requests.clear();
            assert!(CafeResolver::new(&mut fake).resolve(&game).is_err());
            assert!(!fake.requests.contains(&slug));
        }
    }

    #[test]
    fn script_embedded_viewer_urls_are_discovered() {
        clear_caches();
        let page = "https://creator.cyoa.cafe/page";
        let viewer = "https://viewer.cyoa.cafe/game/";
        let mut fake = Fake {
            site: serde_json::json!({
                (page): {
                    "status": 200,
                    "ct": "text/html",
                    "text": format!(
                        "<html><body><script>window.__DATA__ = {{\"iframe_url\": \"{viewer}\"}};</script></body></html>"
                    ),
                },
                (viewer): {
                    "status": 200,
                    "ct": "text/html",
                    "text": "<html><body><div id=\"app\"></div></body></html>",
                },
            }),
            requests: vec![],
        };
        assert_eq!(CafeResolver::new(&mut fake).resolve(page).unwrap(), viewer);
    }

    #[test]
    fn cafe_matches_python() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../../fixtures/cafe.json")).unwrap();
        for sc in fixture.as_array().unwrap() {
            let mut site = sc["site"].clone();
            for input in sc["results"].as_array().unwrap() {
                if sc["name"] != "twice" || input == &sc["results"][0] {
                    clear_caches()
                }
                let mut fake = Fake {
                    site: site.clone(),
                    requests: vec![],
                };
                let got = CafeResolver::new(&mut fake).resolve(input["url"].as_str().unwrap());
                let mut req: Vec<String> = input["requests"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap().to_owned())
                    .collect();
                // These records exist. Their unusable viewer targets still
                // allow HTML discovery, while slug fallback requires a 404.
                if matches!(
                    sc["name"].as_str(),
                    Some("record_points_offsite" | "static_pages_record")
                ) {
                    let slug = slug_url(&record_id(input["url"].as_str().unwrap()));
                    req.retain(|url| url != &slug);
                }
                assert_eq!(fake.requests, req, "{}", sc["name"]);
                if let Some(ok) = input.get("ok") {
                    assert_eq!(got.unwrap(), ok.as_str().unwrap(), "{}", sc["name"])
                } else {
                    assert_eq!(
                        got.unwrap_err(),
                        input["error"].as_str().unwrap(),
                        "{}",
                        sc["name"]
                    )
                }
                let _ = &mut site;
            }
        }
    }
}
