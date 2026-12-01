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
}
