//! F-016 proxy profiles: port of `cyoa_downloader_app/network/proxy.py`.
//!
//! Modes: `inherit_env` (reqwest's environment discovery, incl. NO_PROXY),
//! `manual` (per-scheme URLs with an explicit bypass list) and `disabled`
//! (ignores environment proxies too). Credentials never appear in `Debug`.

use hyper_util::client::proxy::matcher::Matcher;
use std::collections::BTreeMap;
use std::fmt;

pub const DEFAULT_NO_PROXY: &str = "localhost,127.0.0.1,::1";
const SUPPORTED_SCHEMES: &[&str] = &["http", "https", "socks4", "socks4a", "socks5", "socks5h"];

/// CLI flags for proxy resolution; `None` means "not given on the command line".
#[derive(Debug, Default, Clone, Copy)]
pub struct ProxyArgs<'a> {
    pub mode: Option<&'a str>,
    pub proxy: Option<&'a str>,
    pub http: Option<&'a str>,
    pub https: Option<&'a str>,
    pub bypass: Option<&'a str>,
}

/// Python `cli.py` proxy resolution: flags override saved settings
/// (`saved(key)` returns a saved string value); proxy URL flags without
/// `--proxy-mode` select manual (any non-empty URL) or disabled.
pub fn resolve_cli(
    args: &ProxyArgs<'_>,
    saved: &dyn Fn(&str) -> Option<String>,
) -> Result<ProxyConfig, ProxyError> {
    let pick = |arg: Option<&str>, key: &str, default: &str| -> String {
        arg.map(str::to_string)
            .or_else(|| saved(key))
            .unwrap_or_else(|| default.to_string())
    };
    let proxy = pick(args.proxy, "proxy", "");
    let http = pick(args.http, "proxy_http", "");
    let https = pick(args.https, "proxy_https", "");
    let bypass = pick(args.bypass, "proxy_no_proxy", DEFAULT_NO_PROXY);
    let url_flag_given = args.proxy.is_some() || args.http.is_some() || args.https.is_some();
    let mode = if args.mode.is_none() && url_flag_given {
        if [&proxy, &http, &https].iter().any(|v| !v.is_empty()) {
            ProxyMode::Manual
        } else {
            ProxyMode::Disabled
        }
    } else {
        ProxyMode::parse(&pick(args.mode, "proxy_mode", "inherit_env"))?
    };
    ProxyConfig::new(mode, &proxy, &http, &https, &bypass)
}

/// Proxy configuration errors (messages match Python ValueError text).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProxyError {
    #[error("Unknown proxy mode")]
    UnknownMode,
    #[error("Proxy must use http://, https://, socks4://, socks5://, or socks5h://")]
    Scheme,
    #[error("Proxy port is invalid")]
    Port,
    #[error("Manual proxy mode requires at least one proxy URL")]
    ManualWithoutUrl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProxyMode {
    #[default]
    InheritEnv,
    Manual,
    Disabled,
}

impl ProxyMode {
    pub fn parse(value: &str) -> Result<Self, ProxyError> {
        let v = value.trim().to_lowercase().replace('-', "_");
        match v.as_str() {
            "" | "inherit_env" => Ok(Self::InheritEnv),
            "manual" => Ok(Self::Manual),
            "disabled" => Ok(Self::Disabled),
            _ => Err(ProxyError::UnknownMode),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::InheritEnv => "inherit_env",
            Self::Manual => "manual",
            Self::Disabled => "disabled",
        }
    }
}

/// Minimal `urllib.parse.urlsplit` equivalent for proxy URLs.
struct Split<'a> {
    scheme: String,
    userinfo: Option<&'a str>,
    host: String,
    port: Option<&'a str>,
    rest: &'a str,
}

fn split(text: &str) -> Option<Split<'_>> {
    let (scheme, after) = text.split_once("://")?;
    let valid_scheme = scheme
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    if !valid_scheme {
        return None;
    }
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let (netloc, rest) = after.split_at(end);
    let (userinfo, hostport) = match netloc.rfind('@') {
        Some(i) => (Some(&netloc[..i]), &netloc[i + 1..]),
        None => (None, netloc),
    };
    let (host, port) = if let Some(stripped) = hostport.strip_prefix('[') {
        let close = stripped.find(']')?;
        let tail = &stripped[close + 1..];
        let port = match tail.strip_prefix(':') {
            Some(p) => Some(p),
            None if tail.is_empty() => None,
            None => return None,
        };
        (&stripped[..close], port)
    } else {
        match hostport.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (hostport, None),
        }
    };
    Some(Split {
        scheme: scheme.to_ascii_lowercase(),
        userinfo,
        host: host.to_lowercase(),
        port: port.filter(|p| !p.is_empty()),
        rest,
    })
}

fn parse_port(port: Option<&str>) -> Result<Option<u16>, ProxyError> {
    match port {
        None => Ok(None),
        Some(p) => match p.parse::<u32>() {
            Ok(n) if (1..=65535).contains(&n) => Ok(Some(n as u16)),
            _ => Err(ProxyError::Port),
        },
    }
}

/// Validate a proxy URL. Empty input means "not configured".
pub fn normalize_proxy_url(value: &str) -> Result<Option<String>, ProxyError> {
    let text = value.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let parts = split(text).ok_or(ProxyError::Scheme)?;
    if !SUPPORTED_SCHEMES.contains(&parts.scheme.as_str()) || parts.host.is_empty() {
        return Err(ProxyError::Scheme);
    }
    parse_port(parts.port)?;
    Ok(Some(text.to_string()))
}

/// Render a proxy URL with any credentials replaced by `***:***`.
pub fn redact_proxy_url(value: &str) -> String {
    let text = value.trim();
    if text.is_empty() {
        return String::new();
    }
    let Some(parts) = split(text) else {
        return "[configured]".to_string();
    };
    let Ok(port) = parse_port(parts.port) else {
        return "[configured]".to_string();
    };
    let mut host = parts.host.clone();
    if host.contains(':') {
        host = format!("[{host}]");
    }
    let mut out = format!("{}://", parts.scheme);
    if parts.userinfo.is_some() {
        out.push_str("***:***@");
    }
    out.push_str(&host);
    if let Some(p) = port {
        out.push_str(&format!(":{p}"));
    }
    out.push_str(parts.rest);
    out
}

#[derive(Clone, PartialEq, Eq)]
pub struct ProxyConfig {
    pub mode: ProxyMode,
    pub common: Option<String>,
    pub http: Option<String>,
    pub https: Option<String>,
    pub no_proxy: String,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            mode: ProxyMode::InheritEnv,
            common: None,
            http: None,
            https: None,
            no_proxy: DEFAULT_NO_PROXY.to_string(),
        }
    }
}

impl fmt::Debug for ProxyConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let r = |v: &Option<String>| v.as_deref().map(redact_proxy_url);
        f.debug_struct("ProxyConfig")
            .field("mode", &self.mode)
            .field("common", &r(&self.common))
            .field("http", &r(&self.http))
            .field("https", &r(&self.https))
            .field("no_proxy", &self.no_proxy)
            .finish()
    }
}

impl ProxyConfig {
    /// Mirrors Python `_set_proxy_config` validation.
    pub fn new(
        mode: ProxyMode,
        proxy: &str,
        http_proxy: &str,
        https_proxy: &str,
        no_proxy: &str,
    ) -> Result<Self, ProxyError> {
        let manual = mode == ProxyMode::Manual;
        let norm = |v: &str| {
            if manual {
                normalize_proxy_url(v)
            } else {
                Ok(None)
            }
        };
        let common = norm(proxy)?;
        let http = norm(http_proxy)?;
        let https = norm(https_proxy)?;
        if manual && common.is_none() && http.is_none() && https.is_none() {
            return Err(ProxyError::ManualWithoutUrl);
        }
        let no_proxy = no_proxy
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join(",");
        Ok(Self {
            mode,
            common,
            http,
            https,
            no_proxy,
        })
    }

    pub fn disabled() -> Self {
        Self {
            mode: ProxyMode::Disabled,
            ..Self::default()
        }
    }

    /// Manual-mode scheme mapping (Python `_get_active_proxies` manual branch).
    pub fn active_proxies(&self) -> BTreeMap<&'static str, String> {
        let mut map = BTreeMap::new();
        if self.mode != ProxyMode::Manual {
            return map;
        }
        if let Some(v) = self.http.as_ref().or(self.common.as_ref()) {
            map.insert("http", v.clone());
        }
        if let Some(v) = self.https.as_ref().or(self.common.as_ref()) {
            map.insert("https", v.clone());
        }
        map
    }

    /// A bare `*` bypass entry means "never proxy", including IP literals
    /// (the matcher only applies `*` to host names).
    fn bypasses_everything(&self) -> bool {
        no_proxy_is_wildcard(&self.no_proxy)
    }

    pub fn apply(
        &self,
        builder: reqwest::ClientBuilder,
    ) -> reqwest::Result<reqwest::ClientBuilder> {
        match self.mode {
            ProxyMode::Disabled => Ok(builder.no_proxy()),
            ProxyMode::InheritEnv if env_no_proxy_is_wildcard() => Ok(builder.no_proxy()),
            ProxyMode::InheritEnv => Ok(builder),
            ProxyMode::Manual => {
                // Manual profiles must not also pick up environment proxies.
                let mut builder = builder.no_proxy();
                if self.bypasses_everything() {
                    return Ok(builder);
                }
                let bypass = reqwest::NoProxy::from_string(&self.no_proxy);
                for (scheme, url) in self.active_proxies() {
                    let proxy = if scheme == "http" {
                        reqwest::Proxy::http(url.as_str())?
                    } else {
                        reqwest::Proxy::https(url.as_str())?
                    };
                    builder = builder.proxy(proxy.no_proxy(bypass.clone()));
                }
                Ok(builder)
            }
        }
    }

    /// Whether reqwest sends this destination through a proxy. SOCKS4 and
    /// SOCKS5 resolve locally, while HTTP CONNECT and SOCKS*h resolve remotely.
    pub(crate) fn route_dns(&self, url: &url::Url) -> Option<bool> {
        let uri = url
            .origin()
            .ascii_serialization()
            .parse::<http::Uri>()
            .ok()?;
        let proxy = match self.mode {
            ProxyMode::Disabled => return None,
            ProxyMode::InheritEnv if env_no_proxy_is_wildcard() => return None,
            ProxyMode::InheritEnv => Matcher::from_system().intercept(&uri)?,
            ProxyMode::Manual if self.bypasses_everything() => return None,
            ProxyMode::Manual => {
                let proxies = self.active_proxies();
                let proxy = proxies.get(url.scheme())?;
                Matcher::builder()
                    .all(proxy)
                    .no(&self.no_proxy)
                    .build()
                    .intercept(&uri)?
            }
        };
        Some(!matches!(
            proxy.uri().scheme_str(),
            Some("socks4" | "socks5")
        ))
    }

    /// Python `_get_active_proxies(url)` route for `url`: the scheme-specific
    /// proxy after NO_PROXY/bypass filtering (`None` = direct).
    pub fn proxy_for_url(&self, url: &str) -> Option<String> {
        let uri = url.parse::<http::Uri>().ok()?;
        match self.mode {
            ProxyMode::Disabled => None,
            ProxyMode::Manual => {
                if self.bypasses_everything() {
                    return None;
                }
                let bypass = Matcher::builder()
                    .all("http://bypass.invalid")
                    .no(self.no_proxy.as_str())
                    .build();
                bypass.intercept(&uri)?;
                let target = url
                    .split_once("://")
                    .map_or("https", |(s, _)| s)
                    .to_ascii_lowercase();
                self.active_proxies().remove(target.as_str())
            }
            ProxyMode::InheritEnv => {
                if env_no_proxy_is_wildcard() {
                    return None;
                }
                // The matcher decides bypass, but it strips userinfo: read
                // the scheme's environment value verbatim (Python returns
                // `get_environ_proxies(url)` unchanged, credentials included).
                Matcher::from_env().intercept(&uri)?;
                let scheme = url
                    .split_once("://")
                    .map_or("https", |(s, _)| s)
                    .to_ascii_lowercase();
                env_proxy_for_scheme(&scheme, |k| std::env::var(k).ok())
            }
        }
    }

    /// Python `_get_browser_proxy_config(url)`: how a CDP browser must route
    /// `url` so a browser fallback never bypasses the configured proxy.
    pub fn browser_route(&self, url: &str) -> BrowserRoute {
        let Ok(uri) = url.parse::<http::Uri>() else {
            return BrowserRoute::Direct;
        };
        let proxy_url = match self.mode {
            ProxyMode::Disabled => return BrowserRoute::Direct,
            ProxyMode::Manual => {
                if self.bypasses_everything() {
                    return BrowserRoute::Direct;
                }
                // `_should_bypass_manual_proxy` (requests `should_bypass_proxies`).
                let bypass = Matcher::builder()
                    .all("http://bypass.invalid")
                    .no(self.no_proxy.as_str())
                    .build();
                if bypass.intercept(&uri).is_none() {
                    return BrowserRoute::Direct;
                }
                let target = url
                    .split_once("://")
                    .map_or("https", |(s, _)| s)
                    .to_ascii_lowercase();
                self.active_proxies().remove(target.as_str())
            }
            ProxyMode::InheritEnv => {
                // `get_environ_proxies(url)`: NO_PROXY first, then per-scheme
                // variables with ALL_PROXY as the fallback.
                if env_no_proxy_is_wildcard() {
                    return BrowserRoute::Direct;
                }
                return browser_route_from_matcher(&Matcher::from_env(), &uri);
            }
        };
        proxy_url
            .as_deref()
            .map_or(BrowserRoute::Direct, browser_proxy_from_url)
    }
}

/// `get_environ_proxies(url)` selection: the scheme's variable, then
/// `ALL_PROXY`. Values are returned verbatim (credentials kept).
fn env_proxy_for_scheme(scheme: &str, lookup: impl Fn(&str) -> Option<String>) -> Option<String> {
    let get = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| lookup(k).filter(|v| !v.is_empty()))
    };
    match scheme {
        "http" => get(&["HTTP_PROXY", "http_proxy"]).or_else(|| get(&["ALL_PROXY", "all_proxy"])),
        _ => get(&["HTTPS_PROXY", "https_proxy"]).or_else(|| get(&["ALL_PROXY", "all_proxy"])),
    }
}

fn browser_route_from_matcher(matcher: &Matcher, uri: &http::Uri) -> BrowserRoute {
    let Some(proxy) = matcher.intercept(uri) else {
        return BrowserRoute::Direct;
    };
    let BrowserRoute::Proxy { server, .. } = browser_proxy_from_url(&proxy.uri().to_string())
    else {
        return BrowserRoute::Unsupported;
    };
    let (username, password) = if let Some((user, pass)) = proxy.raw_auth() {
        (Some(user.to_owned()), Some(pass.to_owned()))
    } else if let Some(auth) = proxy.basic_auth() {
        let Some((user, pass)) = decode_basic_proxy_auth(auth) else {
            return BrowserRoute::Unsupported;
        };
        (Some(user), Some(pass))
    } else {
        (None, None)
    };
    BrowserRoute::Proxy {
        server,
        username,
        password,
    }
}

// The matcher strips userinfo from the proxy URI and exposes HTTP proxy
// credentials as a Basic header. The browser requires the decoded pair.
fn decode_basic_proxy_auth(auth: &http::HeaderValue) -> Option<(String, String)> {
    let encoded = auth.to_str().ok()?.strip_prefix("Basic ")?;
    let mut bytes = Vec::with_capacity(encoded.len() / 4 * 3);
    let mut accumulator = 0u16;
    let mut bits = 0;
    for byte in encoded.trim_end_matches('=').bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        accumulator = (accumulator << 6) | u16::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((accumulator >> bits) as u8);
        }
    }
    let decoded = String::from_utf8(bytes).ok()?;
    let (user, pass) = decoded.split_once(':')?;
    Some((user.to_owned(), pass.to_owned()))
}

/// A bare `*` entry means "never proxy", IP literals included (the matchers
/// only apply `*` to host names).
fn no_proxy_is_wildcard(no_proxy: &str) -> bool {
    no_proxy.split([',', ';']).any(|e| e.trim() == "*")
}

fn env_no_proxy_is_wildcard() -> bool {
    env_wildcard_from(
        std::env::var("NO_PROXY").ok(),
        std::env::var("no_proxy").ok(),
    )
}

/// Same precedence and separator as the environment matcher: `NO_PROXY`
/// wins over `no_proxy`, entries are comma-separated.
fn env_wildcard_from(upper: Option<String>, lower: Option<String>) -> bool {
    upper
        .or(lower)
        .is_some_and(|v| v.split(',').any(|e| e.trim() == "*"))
}

/// Browser routing for one request (Python: `{}` / `{"server": …}` / `None`).
#[derive(Clone, PartialEq, Eq)]
pub enum BrowserRoute {
    /// Direct (or system) routing.
    Direct,
    /// `--proxy-server` value plus optional credentials (answered through
    /// CDP `Fetch.authRequired`).
    Proxy {
        server: String,
        username: Option<String>,
        password: Option<String>,
    },
    /// The proxy scheme cannot be represented by the browser; the browser
    /// fallback must not run.
    Unsupported,
}

impl fmt::Debug for BrowserRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Direct => f.write_str("Direct"),
            Self::Unsupported => f.write_str("Unsupported"),
            Self::Proxy { server, .. } => f.debug_tuple("Proxy").field(server).finish(),
        }
    }
}

/// The scheme/host/port/credential split of `_get_browser_proxy_config`.
fn browser_proxy_from_url(proxy_url: &str) -> BrowserRoute {
    let Ok(parsed) = url::Url::parse(proxy_url) else {
        return BrowserRoute::Unsupported;
    };
    let scheme = parsed.scheme().to_ascii_lowercase();
    if !["http", "https", "socks5", "socks5h"].contains(&scheme.as_str()) {
        return BrowserRoute::Unsupported;
    }
    let browser_scheme = if scheme == "socks5h" {
        "socks5"
    } else {
        scheme.as_str()
    };
    let host = match parsed.host() {
        Some(url::Host::Ipv6(ip)) => format!("[{ip}]"),
        Some(h) => h.to_string(),
        None => String::new(),
    };
    let mut server = format!("{browser_scheme}://{host}");
    if let Some(port) = parsed.port() {
        server.push_str(&format!(":{port}"));
    }
    let decode = |s: &str| {
        percent_encoding::percent_decode_str(s)
            .decode_utf8_lossy()
            .into_owned()
    };
    let username = (!parsed.username().is_empty()).then(|| decode(parsed.username()));
    let password = parsed.password().map(decode);
    BrowserRoute::Proxy {
        server,
        username,
        password,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    fn env_wildcard_follows_matcher_precedence() {
        let o = |v: &str| Some(v.to_owned());
        assert!(!env_wildcard_from(o("localhost"), o("*")));
        assert!(env_wildcard_from(None, o("*")));
        assert!(env_wildcard_from(o("a.test, *"), None));
        assert!(!env_wildcard_from(o("localhost;*"), None));
    }

    use super::*;

    #[test]
    fn env_proxy_credentials_are_kept() {
        let vars = std::collections::HashMap::from([
            ("HTTP_PROXY", "http://user:pass@proxy.test:8080".to_owned()),
            ("ALL_PROXY", "socks5://p:1".to_owned()),
        ]);
        let lookup = |k: &str| vars.get(k).cloned();
        assert_eq!(
            env_proxy_for_scheme("http", lookup).as_deref(),
            Some("http://user:pass@proxy.test:8080")
        );
        assert_eq!(
            env_proxy_for_scheme("https", lookup).as_deref(),
            Some("socks5://p:1")
        );
    }

    #[test]
    fn browser_uses_matchers_all_proxy_fallback() {
        let matcher = Matcher::builder()
            .https("ftp://proxy.test:21")
            .all("127.0.0.1:8887")
            .build();
        let uri = http::Uri::from_static("https://story.test/");

        assert_eq!(
            browser_route_from_matcher(&matcher, &uri),
            BrowserRoute::Proxy {
                server: "http://127.0.0.1:8887".into(),
                username: None,
                password: None,
            },
        );
    }

    #[test]
    fn browser_preserves_matched_proxy_credentials() {
        let uri = http::Uri::from_static("https://story.test/");
        for (proxy, server) in [
            (
                "http://user:p%40ss%3Aword@proxy.test:8887",
                "http://proxy.test:8887",
            ),
            (
                "socks5h://user:p%40ss%3Aword@proxy.test:8887",
                "socks5://proxy.test:8887",
            ),
        ] {
            let matcher = Matcher::builder().all(proxy).build();
            assert_eq!(
                browser_route_from_matcher(&matcher, &uri),
                BrowserRoute::Proxy {
                    server: server.into(),
                    username: Some("user".into()),
                    password: Some("p@ss:word".into()),
                },
            );
        }
    }

    fn resolve(args: ProxyArgs<'_>, saved: &[(&str, &str)]) -> Result<ProxyConfig, ProxyError> {
        let map: std::collections::HashMap<String, String> = saved
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        resolve_cli(&args, &|k| map.get(k).cloned())
    }

    #[test]
    fn cli_uses_saved_values() {
        let c = resolve(
            ProxyArgs::default(),
            &[
                ("proxy_mode", "manual"),
                ("proxy", "http://saved:1"),
                ("proxy_no_proxy", "localhost, saved"),
            ],
        )
        .unwrap();
        assert_eq!(c.mode, ProxyMode::Manual);
        assert_eq!(c.common.as_deref(), Some("http://saved:1"));
        assert_eq!(c.no_proxy, "localhost,saved");
        let d = resolve(ProxyArgs::default(), &[]).unwrap();
        assert_eq!(d.mode, ProxyMode::InheritEnv);
        assert_eq!(d.no_proxy, DEFAULT_NO_PROXY);
    }

    #[test]
    fn cli_args_override_and_infer_mode() {
        let saved = [("proxy_mode", "disabled"), ("proxy", "bad")];
        let c = resolve(
            ProxyArgs {
                mode: Some("manual"),
                proxy: Some("http://arg:2"),
                ..Default::default()
            },
            &saved,
        )
        .unwrap();
        assert_eq!(c.common.as_deref(), Some("http://arg:2"));
        // Saved invalid common proxy joins the inferred manual profile and is rejected, like Python.
        assert_eq!(
            resolve(
                ProxyArgs {
                    http: Some("http://arg:3"),
                    ..Default::default()
                },
                &saved
            ),
            Err(ProxyError::Scheme)
        );
        let m = resolve(
            ProxyArgs {
                http: Some("http://arg:3"),
                ..Default::default()
            },
            &[],
        )
        .unwrap();
        assert_eq!(m.mode, ProxyMode::Manual);
        assert_eq!(m.active_proxies().len(), 1);
        let off = resolve(
            ProxyArgs {
                proxy: Some(""),
                ..Default::default()
            },
            &[],
        )
        .unwrap();
        assert_eq!(off.mode, ProxyMode::Disabled);
        let inherit = resolve(
            ProxyArgs {
                mode: Some("inherit_env"),
                proxy: Some("http://arg:4"),
                ..Default::default()
            },
            &[],
        )
        .unwrap();
        assert_eq!(inherit.mode, ProxyMode::InheritEnv);
        assert_eq!(inherit.common, None);
    }

    #[test]
    fn normalize_accepts_supported() {
        for u in [
            "http://127.0.0.1:7890",
            "HTTPS://Proxy.example",
            "socks4a://h:1",
            "socks5h://u:p@h:65535",
            "http://[::1]:8080",
        ] {
            assert_eq!(
                normalize_proxy_url(&format!("  {u} ")).unwrap(),
                Some(u.to_string())
            );
        }
        assert_eq!(normalize_proxy_url("   ").unwrap(), None);
    }

    #[test]
    fn normalize_rejects_invalid() {
        assert_eq!(normalize_proxy_url("ftp://h:1"), Err(ProxyError::Scheme));
        assert_eq!(normalize_proxy_url("http://:80"), Err(ProxyError::Scheme));
        assert_eq!(normalize_proxy_url("127.0.0.1:80"), Err(ProxyError::Scheme));
        assert_eq!(normalize_proxy_url("http://h:0"), Err(ProxyError::Port));
        assert_eq!(normalize_proxy_url("http://h:70000"), Err(ProxyError::Port));
        assert_eq!(normalize_proxy_url("http://h:abc"), Err(ProxyError::Port));
    }

    #[test]
    fn redaction_matches_python() {
        assert_eq!(
            redact_proxy_url("http://user:pa%40ss@Host:8080/x?q#f"),
            "http://***:***@host:8080/x?q#f"
        );
        assert_eq!(
            redact_proxy_url("socks5://[::1]:1080"),
            "socks5://[::1]:1080"
        );
        assert_eq!(redact_proxy_url("http://u@h"), "http://***:***@h");
        assert_eq!(redact_proxy_url("http://h:99999"), "[configured]");
        assert_eq!(redact_proxy_url(""), "");
    }

    #[test]
    fn mode_parse() {
        assert_eq!(
            ProxyMode::parse("Inherit-Env").unwrap(),
            ProxyMode::InheritEnv
        );
        assert_eq!(ProxyMode::parse("MANUAL").unwrap(), ProxyMode::Manual);
        assert_eq!(ProxyMode::parse("disabled").unwrap(), ProxyMode::Disabled);
        assert_eq!(ProxyMode::parse("system"), Err(ProxyError::UnknownMode));
    }

    #[test]
    fn manual_mapping_and_bypass() {
        let c = ProxyConfig::new(
            ProxyMode::Manual,
            "http://c:1",
            "",
            "socks5h://s:2",
            " a , ,b ,",
        )
        .unwrap();
        let m = c.active_proxies();
        assert_eq!(m["http"], "http://c:1");
        assert_eq!(m["https"], "socks5h://s:2");
        assert_eq!(c.no_proxy, "a,b");
        let only_http = ProxyConfig::new(ProxyMode::Manual, "", "http://h:1", "", "").unwrap();
        assert_eq!(only_http.active_proxies().len(), 1);
        assert!(only_http.apply(reqwest::Client::builder()).is_ok());
    }

    #[test]
    fn manual_requires_url_and_others_drop_urls() {
        assert_eq!(
            ProxyConfig::new(ProxyMode::Manual, "", " ", "", DEFAULT_NO_PROXY),
            Err(ProxyError::ManualWithoutUrl)
        );
        let c = ProxyConfig::new(ProxyMode::InheritEnv, "ftp://bad", "", "", "").unwrap();
        assert!(c.common.is_none());
        assert!(c.active_proxies().is_empty());
        assert!(ProxyConfig::disabled().active_proxies().is_empty());
    }

    #[test]
    fn debug_hides_credentials() {
        let c = ProxyConfig::new(ProxyMode::Manual, "http://bob:s3cret@h:1", "", "", "").unwrap();
        let d = format!("{c:?}");
        assert!(!d.contains("s3cret") && !d.contains("bob"), "{d}");
    }
}
