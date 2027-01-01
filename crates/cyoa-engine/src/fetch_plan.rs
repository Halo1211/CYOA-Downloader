//! Pure pre-network decisions ported from Python's `image_pipeline.fetch_one`.
use crate::localize::{py_hostname, py_urlparse};
use cyoa_parse::deep_scan::py_splitext_ext;

const IMAGE_EXTS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".bmp", ".svg", ".ico", ".tif", ".tiff",
];

#[derive(Default, Clone, Copy)]
struct Parts<'a> {
    scheme: &'a str,
    authority: Option<&'a str>,
    path: &'a str,
    query: Option<&'a str>,
    fragment: Option<&'a str>,
}

fn scheme_end(s: &str) -> Option<usize> {
    let i = s.find(':')?;
    let name = &s[..i];
    (!name.is_empty()
        && name.as_bytes()[0].is_ascii_alphabetic()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)))
    .then_some(i)
}

fn split_url(s: &str) -> Parts<'_> {
    let (mut rest, scheme) = scheme_end(s).map_or((s, ""), |i| (&s[i + 1..], &s[..i]));
    let fragment = rest.find('#').map(|i| {
        let v = &rest[i + 1..];
        rest = &rest[..i];
        v
    });
    let query = rest.find('?').map(|i| {
        let v = &rest[i + 1..];
        rest = &rest[..i];
        v
    });
    let authority = if let Some(after) = rest.strip_prefix("//") {
        let end = after.find('/').unwrap_or(after.len());
        rest = &after[end..];
        Some(&after[..end])
    } else {
        None
    };
    Parts {
        scheme,
        authority,
        path: rest,
        query,
        fragment,
    }
}

fn compose(p: Parts<'_>) -> String {
    let mut out = String::new();
    if !p.scheme.is_empty() {
        out.push_str(p.scheme);
        out.push(':');
    }
    if let Some(a) = p.authority {
        out.push_str("//");
        out.push_str(a);
        // `urlunparse` inserts the slash between a netloc and a relative path.
        if !p.path.is_empty() && !p.path.starts_with('/') {
            out.push('/');
        }
    }
    out.push_str(p.path);
    // `urlunparse` omits an empty query/fragment.
    if let Some(q) = p.query.filter(|q| !q.is_empty()) {
        out.push('?');
        out.push_str(q);
    }
    if let Some(f) = p.fragment.filter(|f| !f.is_empty()) {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// CPython 3.12 `urllib.parse.urljoin` (params are not tracked by
/// [`split_url`], so the last path segment's `;params` stay part of the path).
pub(crate) fn python_urljoin(base: &str, reference: &str) -> String {
    // CPython: `if not base: return url` / `if not url: return base`.
    if base.is_empty() {
        return reference.to_owned();
    }
    if reference.is_empty() {
        return base.to_owned();
    }
    let b = split_url(base);
    let mut r = split_url(reference);
    if !r.scheme.is_empty() && !r.scheme.eq_ignore_ascii_case(b.scheme) {
        return reference.to_owned();
    }
    r.scheme = b.scheme;
    // An empty authority in `///path` or `//` inherits the base
    // authority, as in urllib.parse.urljoin.
    if r.authority == Some("") {
        r.authority = None;
    }
    if r.authority.is_some() {
        return compose(r);
    }
    r.authority = b.authority;
    if r.path.is_empty() {
        r.path = b.path;
        // `if not query`: an empty `?` also inherits the base query.
        if r.query.unwrap_or("").is_empty() {
            r.query = b.query;
        }
        return compose(r);
    }
    let mut base_parts: Vec<&str> = b.path.split('/').collect();
    if base_parts.last() != Some(&"") {
        base_parts.pop();
    }
    let segments: Vec<&str> = if r.path.starts_with('/') {
        r.path.split('/').collect()
    } else {
        let mut v = base_parts;
        v.extend(r.path.split('/'));
        // `segments[1:-1] = filter(None, segments[1:-1])`
        if v.len() >= 2 {
            let last = v.len() - 1;
            let mid: Vec<&str> = v[1..last]
                .iter()
                .copied()
                .filter(|s| !s.is_empty())
                .collect();
            let mut filtered = vec![v[0]];
            filtered.extend(mid);
            filtered.push(v[last]);
            v = filtered;
        }
        v
    };
    let mut resolved: Vec<&str> = Vec::new();
    for seg in &segments {
        match *seg {
            ".." => {
                resolved.pop();
            }
            "." => {}
            s => resolved.push(s),
        }
    }
    if matches!(segments.last(), Some(&".") | Some(&"..")) {
        resolved.push("");
    }
    let joined = resolved.join("/");
    let path = if joined.is_empty() { "/" } else { &joined };
    compose(Parts { path, ..r })
}

fn repair_scheme_slash(url: String) -> String {
    let (prefix, colon) = if url
        .get(..6)
        .is_some_and(|s| s.eq_ignore_ascii_case("https:"))
    {
        (6, 5)
    } else if url
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("http:"))
    {
        (5, 4)
    } else {
        return url;
    };
    if url.as_bytes().get(prefix) == Some(&b'/') && url.as_bytes().get(prefix + 1) != Some(&b'/') {
        format!("{}//{}", &url[..=colon], &url[prefix + 1..])
    } else {
        url
    }
}

/// Resolve with CPython `urljoin` rules, then repair `https:/host` style URLs.
pub fn resolve_asset_url(asset_path: &str, base_url: &str) -> String {
    let resolved = if asset_path.starts_with("http://") || asset_path.starts_with("https://") {
        asset_path.to_owned()
    } else {
        python_urljoin(&format!("{}/", base_url.trim_end_matches('/')), asset_path)
    };
    repair_scheme_slash(resolved)
}

/// `urlparse(netloc).port`: `Some(None)` = no port, `Some(Some(p))` = port,
/// `None` = ValueError (non-numeric or out of range).
fn parsed_port(netloc: &str) -> Option<Option<u16>> {
    let hostinfo = netloc.rsplit_once('@').map_or(netloc, |(_, h)| h);
    let raw = if let Some(rest) = hostinfo.strip_prefix('[') {
        let close = rest.find(']')?;
        rest[close + 1..].split_once(':').map_or("", |(_, p)| p)
    } else {
        hostinfo.split_once(':').map_or("", |(_, p)| p)
    };
    if raw.is_empty() {
        Some(None)
    } else {
        raw.parse::<u16>().ok().map(Some)
    }
}

/// Port of Python `_ssrf_block_cross_origin`, with DNS classification injected.
pub fn ssrf_block_cross_origin(
    asset_url: &str,
    base_url: &str,
    allow_internal: bool,
    is_internal: impl Fn(&str) -> bool,
) -> bool {
    if allow_internal || cyoa_core::allow_internal_hosts() {
        return false;
    }
    let a = py_urlparse(asset_url);
    if !matches!(a.scheme.as_str(), "http" | "https") {
        return false;
    }
    let a_host = py_hostname(a.netloc);
    if a_host.is_empty() || !is_internal(&a_host) {
        return false;
    }
    if base_url.is_empty() {
        return true;
    }
    // Python compares (scheme, hostname, effective port); an unparseable port
    // raises ValueError and the whole screen returns False.
    let b = py_urlparse(base_url);
    let (Some(a_port), Some(b_port)) = (parsed_port(a.netloc), parsed_port(b.netloc)) else {
        return false;
    };
    let eff_port = |scheme: &str, port: Option<u16>| {
        port.or(match scheme {
            "http" => Some(80),
            "https" => Some(443),
            _ => None,
        })
    };
    !(a.scheme == b.scheme
        && a_host == py_hostname(b.netloc)
        && eff_port(&a.scheme, a_port) == eff_port(&b.scheme, b_port))
}

/// Direct attempts before browser/gallery recovery.
pub fn direct_attempts(asset_path_is_image: bool, asset_url: &str, gdl_pretried: bool) -> u32 {
    if gdl_pretried {
        return 0;
    }
    if asset_path_is_image {
        let ext = py_splitext_ext(py_urlparse(asset_url).path).to_ascii_lowercase();
        if !IMAGE_EXTS.contains(&ext.as_str()) {
            return 1;
        }
    }
    4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_authorities_inherit_the_base_host() {
        let base = "https://example.com/a/b";
        for (reference, expected) in [
            ("///foo", "https://example.com/foo"),
            ("////foo", "https://example.com//foo"),
            ("//", "https://example.com/a/b"),
            ("https:///foo", "https://example.com/foo"),
            ("//other/a/../b", "https://other/a/../b"),
        ] {
            assert_eq!(python_urljoin(base, reference), expected, "{reference}");
        }
    }

    #[test]
    fn resolves_url_references_and_repairs_scheme() {
        let base = "https://example.test/game/";
        assert_eq!(
            resolve_asset_url("../img/a.png", base),
            "https://example.test/img/a.png"
        );
        assert_eq!(
            resolve_asset_url("//cdn.test/a.png", base),
            "https://cdn.test/a.png"
        );
        assert_eq!(
            resolve_asset_url("?v=2", base),
            "https://example.test/game/?v=2"
        );
        assert_eq!(
            resolve_asset_url("#part", base),
            "https://example.test/game/#part"
        );
        assert_eq!(
            resolve_asset_url("HTTPS:/cdn.test/a.png", base),
            // Python: urljoin lowercases the matching scheme and treats
            // `/cdn.test/a.png` as an absolute path on the base host.
            "https://example.test/cdn.test/a.png"
        );
    }

    #[test]
    fn ssrf_check_accounts_for_same_origin_and_ports() {
        let internal = |h: &str| h == "localhost" || h == "127.0.0.1";
        assert!(!ssrf_block_cross_origin(
            "http://localhost/a",
            "http://localhost:80/",
            false,
            internal
        ));
        assert!(ssrf_block_cross_origin(
            "http://localhost:9/a",
            "http://localhost/",
            false,
            internal
        ));
        assert!(!ssrf_block_cross_origin(
            "https://outside.test/a",
            "",
            false,
            internal
        ));
        assert!(!ssrf_block_cross_origin(
            "http://localhost/a",
            "",
            true,
            internal
        ));
    }

    #[test]
    fn chooses_direct_attempt_count_from_image_extension() {
        assert_eq!(direct_attempts(true, "https://x/a.PNG?x=1", false), 4);
        assert_eq!(direct_attempts(true, "https://x/gallery/post", false), 1);
        assert_eq!(direct_attempts(false, "https://x/gallery/post", false), 4);
        assert_eq!(direct_attempts(true, "https://x/a.png", true), 0);
    }
}
