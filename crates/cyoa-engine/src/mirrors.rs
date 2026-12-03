//! Alternate servers for image hosts that are often unreachable.
//!
//! Gelbooru serves the same files from several `imgN` servers; some are
//! blocked by ISPs at the IP level while `img4` stays reachable. Gelbooru
//! hot-link protection wants a `gelbooru.com` referer on those requests.

/// Same file on a reachable mirror server, or `None`.
pub fn mirror_url(url: &str) -> Option<String> {
    let mut parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let server = host.strip_suffix(".gelbooru.com")?;
    let n = server.strip_prefix("img")?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) || server == "img4" {
        return None;
    }
    parsed.set_host(Some("img4.gelbooru.com")).ok()?;
    Some(parsed.into())
}

/// Referer a host requires before it serves images directly.
pub fn referer(url: &url::Url) -> Option<&'static str> {
    let host = url.host_str()?.to_ascii_lowercase();
    host.ends_with(".gelbooru.com")
        .then_some("https://gelbooru.com/")
}

pub(crate) fn is_wayback_url(url: &str) -> bool {
    url::Url::parse(url).ok().is_some_and(|parsed| {
        parsed.host_str().is_some_and(|host| {
            let host = host.trim_end_matches('.');
            host == "archive.org" || host.ends_with(".archive.org")
        })
    })
}

/// Internet Archive copy of a file the origin no longer serves (404/410).
/// `id_` asks Wayback for the original bytes without its toolbar; the
/// archive redirects to the nearest capture or answers 404 itself.
pub fn wayback_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if is_wayback_url(url) {
        return None;
    }
    Some(format!("https://web.archive.org/web/2id_/{url}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn gelbooru_servers_fall_back_to_img4() {
        assert_eq!(
            super::mirror_url("https://img3.gelbooru.com//samples/a4/x.jpg").as_deref(),
            Some("https://img4.gelbooru.com//samples/a4/x.jpg")
        );
        assert!(super::mirror_url("https://img4.gelbooru.com/x.jpg").is_none());
        assert!(super::mirror_url("https://gelbooru.com/x.jpg").is_none());
        assert!(super::mirror_url("https://example.com/x.jpg").is_none());
    }

    #[test]
    fn wayback_wraps_web_urls_only() {
        assert_eq!(
            super::wayback_url("https://a.example/x/song.mp3").as_deref(),
            Some("https://web.archive.org/web/2id_/https://a.example/x/song.mp3")
        );
        assert!(super::wayback_url("https://web.archive.org/web/2/x").is_none());
        assert!(super::wayback_url("data:image/png;base64,AA").is_none());
    }
}
