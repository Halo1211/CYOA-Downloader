//! GUI "🔍 Preview" pre-flight check (Python `_preview_queue` +
//! `project.discover._parallel_head_check`).

use cyoa_net::client::{FetchClient, FetchOptions, header};
use futures_util::{StreamExt, stream};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// One probed queue row (Python label / color / detail).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preflight {
    pub label: &'static str,
    /// Hex color Python uses for the label.
    pub color: u32,
    pub detail: String,
}

impl Preflight {
    pub fn kind(&self) -> usize {
        match self.label {
            "✓ FOUND" => 0,
            "⚠ JS/SCAN" => 1,
            _ => 2,
        }
    }
}

async fn ok_status(
    client: &FetchClient,
    url: &str,
    opts: &FetchOptions,
    secs: u64,
    cancel: &CancellationToken,
) -> Result<u16, String> {
    let parsed = url::Url::parse(url).map_err(|e| e.to_string())?;
    match tokio::time::timeout(Duration::from_secs(secs), client.get(&parsed, opts, cancel)).await {
        Ok(Ok(r)) => Ok(r.status.as_u16()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("timed out".into()),
    }
}

const PROBE_BYTES: usize = 4096;

/// Length of the range and full representation, for a range starting at zero.
fn initial_range(headers: &header::HeaderMap) -> Option<(usize, u64)> {
    let mut parts = headers
        .get(header::CONTENT_RANGE)?
        .to_str()
        .ok()?
        .split_whitespace();
    if !parts.next()?.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (range, total) = parts.next()?.split_once('/')?;
    let received = range
        .strip_prefix("0-")?
        .parse::<usize>()
        .ok()?
        .checked_add(1)?;
    let total = total.parse::<u64>().ok()?;
    (parts.next().is_none() && received as u64 <= total).then_some((received, total))
}

/// A complete candidate must parse as a project. For a larger payload, use
/// recognizable project fields in the bounded prefix as a preview signal.
async fn project_like(
    client: &FetchClient,
    url: &str,
    opts: &FetchOptions,
    secs: u64,
    cancel: &CancellationToken,
) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let probe = async {
        let r = client.get(&parsed, opts, cancel).await.ok()?;
        let range = match r.status.as_u16() {
            200 => None,
            206 => Some(initial_range(&r.headers)?),
            _ => return None,
        };
        let body = FetchClient::prefix(r, PROBE_BYTES + 1).await.ok()?;
        if range.is_some_and(|(received, _)| body.len() != received.min(PROBE_BYTES + 1)) {
            return None;
        }
        let partial =
            body.len() > PROBE_BYTES || range.is_some_and(|(_, total)| total > body.len() as u64);
        let text = cyoa_parse::project::try_decode_bytes(&body[..body.len().min(PROBE_BYTES)], "");
        use cyoa_parse::project::{extract_project_text_from_payload, looks_like_project_payload};
        Some(if partial {
            text.trim_start().starts_with('{') && looks_like_project_payload(&text)
        } else {
            extract_project_text_from_payload(&text).is_some()
        })
    };
    matches!(
        tokio::time::timeout(Duration::from_secs(secs), probe).await,
        Ok(Some(true))
    )
}

/// Probe project candidates concurrently and return confirmed hits in input order.
pub async fn parallel_head_check(
    client: &FetchClient,
    candidates: &[String],
    max_workers: usize,
    timeout_secs: u64,
    cancel: &CancellationToken,
) -> Vec<String> {
    let mut opts = FetchOptions {
        return_error_response: true,
        ..FetchOptions::default()
    };
    for (k, v) in [
        (header::USER_AGENT, "Mozilla/5.0"),
        (header::RANGE, "bytes=0-4095"),
        (header::ACCEPT, "application/json,text/plain,*/*"),
        (header::ACCEPT_ENCODING, "identity"),
    ] {
        opts.headers.insert(k, header::HeaderValue::from_static(v));
    }
    let opts = &opts;
    let mut probes = stream::iter(candidates.iter().enumerate())
        .map(|(i, url)| async move {
            (
                i,
                project_like(client, url, opts, timeout_secs, cancel).await,
            )
        })
        .buffer_unordered(max_workers.clamp(1, 32));
    let mut ok = vec![false; candidates.len()];
    loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => return Vec::new(),
            result = probes.next() => match result {
                Some((i, good)) => ok[i] = good,
                None => break,
            }
        }
    }
    candidates
        .iter()
        .zip(ok)
        .filter(|(_, g)| *g)
        .map(|(u, _)| u.clone())
        .collect()
}

/// Python per-row probe in `_probe_worker`.
pub async fn preflight_probe(
    client: &FetchClient,
    url: &str,
    cancel: &CancellationToken,
) -> Preflight {
    let candidates: Vec<String> = cyoa_parse::discover::build_default_project_candidates(url)
        .into_iter()
        .take(12)
        .collect();
    let live = parallel_head_check(client, &candidates, 6, 5, cancel).await;
    if !live.is_empty() {
        return Preflight {
            label: "✓ FOUND",
            color: 0x22c55e,
            detail: format!("project.json: {} candidate", live.len()),
        };
    }
    let mut opts = FetchOptions {
        return_error_response: true,
        ..FetchOptions::default()
    };
    opts.headers.insert(
        header::USER_AGENT,
        header::HeaderValue::from_static("Mozilla/5.0"),
    );
    match ok_status(client, url, &opts, 6, cancel).await {
        Ok(s) if (200..300).contains(&s) => Preflight {
            label: "⚠ JS/SCAN",
            color: 0xf59e0b,
            detail: "Page OK — might need JS scan".into(),
        },
        Ok(_) => Preflight {
            label: "✗ ERROR",
            color: 0xef4444,
            detail: "No reachable page".into(),
        },
        Err(e) => Preflight {
            label: "✗ OFFLINE",
            color: 0xef4444,
            detail: e.chars().take(40).collect(),
        },
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test(flavor = "multi_thread")]
    async fn classifies_like_python() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/found/project.json"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(r#"{"rows":[],"pointTypes":[],"styling":{}}"#),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/page/"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>"))
            .mount(&server)
            .await;
        let client = FetchClient::new(cyoa_net::client::ClientConfig {
            policy: cyoa_net::policy::DestinationPolicy {
                origin: None,
                allow_internal: true,
            },
            ..Default::default()
        })
        .unwrap();
        let c = CancellationToken::new();
        let found = preflight_probe(&client, &format!("{}/found/", server.uri()), &c).await;
        assert_eq!(found.label, "✓ FOUND", "{found:?}");
        let page = preflight_probe(&client, &format!("{}/page/", server.uri()), &c).await;
        assert_eq!(
            (page.label, page.detail.as_str()),
            ("⚠ JS/SCAN", "Page OK — might need JS scan")
        );
        let none = preflight_probe(&client, &format!("{}/none/", server.uri()), &c).await;
        assert_eq!(
            (none.label, none.detail.as_str()),
            ("✗ ERROR", "No reachable page")
        );
    }

    #[tokio::test]
    async fn preflight_rejects_non_projects_and_invalid_ranges() {
        let server = MockServer::start().await;
        let project = r#"{"rows":[],"pointTypes":[],"styling":{}}"#;
        for (route, response) in [
            ("/empty", ResponseTemplate::new(200)),
            (
                "/text",
                ResponseTemplate::new(200).set_body_string("not a project"),
            ),
            (
                "/unrelated",
                ResponseTemplate::new(200).set_body_string(r#"{"status":"ok"}"#),
            ),
            (
                "/html",
                ResponseTemplate::new(200).set_body_string("<!-- splash --><body>Offline</body>"),
            ),
            (
                "/wrong-range",
                ResponseTemplate::new(206)
                    .insert_header("Content-Range", "bytes 10-999/20")
                    .set_body_string(project),
            ),
            (
                "/project",
                ResponseTemplate::new(206)
                    .insert_header(
                        "Content-Range",
                        format!("bytes 0-{}/{}", project.len() - 1, project.len()),
                    )
                    .set_body_string(project),
            ),
        ] {
            Mock::given(path(route))
                .respond_with(response)
                .mount(&server)
                .await;
        }
        let urls: Vec<_> = [
            "empty",
            "text",
            "unrelated",
            "html",
            "wrong-range",
            "project",
        ]
        .into_iter()
        .map(|entry| format!("{}/{entry}", server.uri()))
        .collect();
        let client = FetchClient::new(cyoa_net::client::ClientConfig {
            policy: cyoa_net::policy::DestinationPolicy {
                origin: None,
                allow_internal: true,
            },
            proxy: cyoa_net::proxy::ProxyConfig::disabled(),
            ..Default::default()
        })
        .unwrap();
        let cancel = CancellationToken::new();
        assert_eq!(
            parallel_head_check(&client, &urls, 2, 5, &cancel).await,
            [urls[5].clone()]
        );
        cancel.cancel();
        assert!(
            parallel_head_check(&client, &urls, 2, 5, &cancel)
                .await
                .is_empty()
        );
        assert_eq!(server.received_requests().await.unwrap().len(), urls.len());
    }
}
