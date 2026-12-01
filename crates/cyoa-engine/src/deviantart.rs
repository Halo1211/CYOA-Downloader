//! Refresh expired DeviantArt (wixmp) image tokens.
//!
//! DeviantArt serves images from `images-wixmp-….wixmp.com/f/<uuid>/d<id>-…`
//! with a signed `?token=` that expires; old CYOA projects keep the stale
//! link and get HTTP 401. The base-36 deviation id in the path leads back to
//! the deviation page, whose public oEmbed answer carries a fresh image URL.

use cyoa_net::client::{FetchClient, FetchOptions};
use tokio_util::sync::CancellationToken;

/// HTTP statuses that mean the signed token was rejected.
pub const REFRESHABLE_STATUSES: [u16; 3] = [401, 403, 410];

/// Numeric deviation id from a wixmp image URL.
pub fn deviation_id(url: &str) -> Option<u64> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if !host.ends_with(".wixmp.com") {
        return None;
    }
    let mut segs = parsed.path_segments()?;
    if segs.next()? != "f" {
        return None;
    }
    segs.next()?;
    let file = segs.next()?;
    let code = file.strip_prefix('d')?.split(['-', '.']).next()?;
    if code.is_empty() || code.len() > 12 || !code.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    u64::from_str_radix(code, 36).ok()
}

/// Fresh image URL for an expired wixmp link, or `None`.
pub async fn refresh(
    client: &FetchClient,
    url: &str,
    cancel: &CancellationToken,
) -> Option<String> {
    let id = deviation_id(url)?;
    let mut opts = FetchOptions {
        return_error_response: true,
        ..FetchOptions::default()
    };
    // DeviantArt answers 403 to the full browser user agent from a
    // non-browser TLS stack, but serves a plain one.
    opts.headers.insert(
        "user-agent",
        cyoa_net::client::header::HeaderValue::from_static("Mozilla/5.0"),
    );
    // Only the redirect target is needed; the art page itself sits behind
    // bot protection, so it is not followed.
    let page = url::Url::parse(&format!("https://www.deviantart.com/deviation/{id}")).ok()?;
    let no_follow = FetchOptions {
        follow_redirects: false,
        ..opts.clone()
    };
    let canonical = match client.get(&page, &no_follow, cancel).await {
        Ok(resp) => resp
            .headers
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
            .unwrap_or_else(|| resp.final_url.to_string()),
        Err(e) => {
            tracing::debug!("  [DeviantArt] deviation lookup failed: {e}");
            return None;
        }
    };
    if !canonical.contains("/art/") {
        tracing::debug!("  [DeviantArt] no deviation page for id {id}");
        return None;
    }
    let mut oembed = url::Url::parse("https://backend.deviantart.com/oembed").ok()?;
    oembed.query_pairs_mut().append_pair("url", &canonical);
    let resp = client.get(&oembed, &opts, cancel).await.ok()?;
    if !resp.status.is_success() {
        tracing::debug!("  [DeviantArt] oEmbed HTTP {}", resp.status);
        return None;
    }
    let text = FetchClient::text(resp, 1 << 20).await.ok()?;
    let fresh = serde_json::from_str::<serde_json::Value>(&text)
        .ok()?
        .get("url")?
        .as_str()?
        .to_owned();
    deviation_id(&fresh).filter(|f| *f == id)?;
    Some(fresh)
}

#[cfg(test)]
mod tests {
    #[test]
    fn deviation_ids_from_wixmp_paths() {
        let u = "https://images-wixmp-ed30a86b8c4ca887773594c2.wixmp.com/f/10b31259-7cf0-4694-b93d-77c8100ec52f/davyz0m-93259f15.jpg/v1/fill/w_900/x.jpg?token=a";
        assert_eq!(super::deviation_id(u), Some(658_361_542));
        let u = "https://images-wixmp-ed30a86b8c4ca887773594c2.wixmp.com/f/060c5b2a/dbjg28g-41cd0e10.png?token=a";
        assert_eq!(super::deviation_id(u), Some(697_790_032));
        assert_eq!(
            super::deviation_id("https://example.com/f/x/dabc-1.png"),
            None
        );
    }
}
