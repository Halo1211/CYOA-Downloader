//! Inspectable session cookie jar (Python `requests.Session.cookies`).
//!
//! `reqwest::cookie::Jar` hides its `cookie_store`, so the browser handoff
//! (`_browser_session_state`) could not see a cookie's domain, path or secure
//! flag. This wrapper keeps the same storage semantics but exposes them.

use std::sync::RwLock;
use url::Url;

/// One cookie handed to the runtime browser (Python `_browser_session_state`
/// dict entries).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
}

#[derive(Debug, Default)]
pub struct SessionJar {
    store: RwLock<cookie_store::CookieStore>,
}

impl SessionJar {
    /// Add a `Set-Cookie`-style string for `url` (`reqwest::cookie::Jar` API).
    pub fn add_cookie_str(&self, cookie: &str, url: &Url) {
        let Some(cookie) = cookie::Cookie::parse(cookie)
            .ok()
            .map(cookie::Cookie::into_owned)
        else {
            return;
        };
        if let Ok(mut store) = self.store.write() {
            store.store_response_cookies(std::iter::once(cookie), url);
        }
    }

    /// Unexpired cookies that apply to one of `hosts`, with their attributes.
    /// `cookie_store` does not expose the domain of host-only cookies, so the
    /// store is queried per (host, stored path) and the matching host fills it
    /// in, like Python's `cookie.domain` from the requests jar.
    pub fn browser_cookies(&self, hosts: &[String]) -> Vec<BrowserCookie> {
        let Ok(store) = self.store.read() else {
            return Vec::new();
        };
        let mut paths: Vec<String> = store
            .iter_unexpired()
            .map(|c| c.path().unwrap_or("/").to_owned())
            .collect();
        paths.sort();
        paths.dedup();
        let mut out: Vec<BrowserCookie> = Vec::new();
        for host in hosts {
            for path in &paths {
                let sep = if path.ends_with('/') { "" } else { "/" };
                let Ok(url) = Url::parse(&format!("https://{host}{path}{sep}x")) else {
                    continue;
                };
                for c in store.matches(&url) {
                    let cookie = BrowserCookie {
                        name: c.name().to_owned(),
                        value: c.value().to_owned(),
                        domain: c.domain().map_or_else(|| host.clone(), str::to_owned),
                        path: c.path().unwrap_or("/").to_owned(),
                        secure: c.secure().unwrap_or(false),
                    };
                    if !out.contains(&cookie) {
                        out.push(cookie);
                    }
                }
            }
        }
        out
    }
}

impl reqwest::cookie::CookieStore for SessionJar {
    fn set_cookies(
        &self,
        cookie_headers: &mut dyn Iterator<Item = &reqwest::header::HeaderValue>,
        url: &Url,
    ) {
        let cookies = cookie_headers.filter_map(|v| {
            std::str::from_utf8(v.as_bytes())
                .ok()
                .and_then(|s| cookie::Cookie::parse(s).ok())
                .map(cookie::Cookie::into_owned)
        });
        if let Ok(mut store) = self.store.write() {
            store.store_response_cookies(cookies, url);
        }
    }

    fn cookies(&self, url: &Url) -> Option<reqwest::header::HeaderValue> {
        let store = self.store.read().ok()?;
        let text = store
            .get_request_values(url)
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("; ");
        if text.is_empty() {
            return None;
        }
        reqwest::header::HeaderValue::from_str(&text).ok()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn same_named_cookies_keep_their_paths_and_flags() {
        let jar = SessionJar::default();
        let url = Url::parse("https://h.test/game/page").unwrap();
        jar.add_cookie_str("id=root; Path=/", &url);
        jar.add_cookie_str("id=game; Path=/game; Secure", &url);
        jar.add_cookie_str("other=1; Domain=elsewhere.test; Path=/", &url);
        let hosts = vec!["h.test".to_owned()];
        let cookies = jar.browser_cookies(&hosts);
        assert_eq!(cookies.len(), 2, "{cookies:?}");
        assert!(
            cookies
                .iter()
                .any(|c| c.name == "id" && c.value == "root" && c.path == "/" && !c.secure)
        );
        assert!(
            cookies
                .iter()
                .any(|c| c.name == "id" && c.value == "game" && c.path == "/game" && c.secure)
        );
    }
}
