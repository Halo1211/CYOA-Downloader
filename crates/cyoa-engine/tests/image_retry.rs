//! F-033 Retry Images: failed image URLs are embedded as data URIs in every
//! project JSON that references them (plain and `\/`-escaped forms).
#![allow(clippy::unwrap_used)]

use cyoa_engine::image_retry::{RetryImagesPlan, plan_retry_images, retry_failed_images};
use std::fs;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn retry_client() -> cyoa_net::client::FetchClient {
    cyoa_net::client::FetchClient::new(cyoa_net::client::ClientConfig {
        policy: cyoa_net::policy::DestinationPolicy {
            origin: None,
            allow_internal: true,
        },
        proxy: cyoa_net::proxy::ProxyConfig::disabled(),
        ..Default::default()
    })
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn retry_images_embeds_data_uris() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/a.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(b"PNG".to_vec()),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/page.html"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_string("<html>"),
        )
        .expect(1)
        .mount(&server)
        .await;
    let a = format!("{}/a.png", server.uri());
    let html = format!("{}/page.html", server.uri());
    let t = tempfile::tempdir().unwrap();
    fs::write(
        t.path().join("failed_images.txt"),
        format!(
            "# Project Base : {}/game/\n../a.png\tHTTP 503\n{html}\n",
            server.uri()
        ),
    )
    .unwrap();
    fs::write(
        t.path().join("one.json"),
        format!("{{\"image\":\"{a}\",\"b\":\"{html}\"}}"),
    )
    .unwrap();
    fs::write(
        t.path().join("two.json"),
        format!("{{\"image\":\"{}\"}}", a.replace('/', "\\/")),
    )
    .unwrap();
    fs::write(t.path().join("three.json"), r#"{"image":"..\/a.png"}"#).unwrap();
    fs::write(
        t.path().join("four.json"),
        format!(
            r#"{{"image":"{}","other":"{html}"}}"#,
            a.replacen("http:", "HTTP:", 1)
        ),
    )
    .unwrap();
    let RetryImagesPlan::Ready { urls, json_files } = plan_retry_images(t.path()) else {
        panic!("plan")
    };
    let client = retry_client();
    let n = retry_failed_images(
        &client,
        &urls,
        &json_files,
        &tokio_util::sync::CancellationToken::new(),
    )
    .await;
    assert_eq!(n, 4);
    let one = fs::read_to_string(t.path().join("one.json")).unwrap();
    assert!(
        one.contains("data:image/png;base64,UE5H") && one.contains(&html),
        "{one}"
    );
    let two = fs::read_to_string(t.path().join("two.json")).unwrap();
    assert_eq!(two, "{\"image\":\"data:image/png;base64,UE5H\"}");
    assert_eq!(
        fs::read_to_string(t.path().join("three.json")).unwrap(),
        two
    );
    let four = fs::read_to_string(t.path().join("four.json")).unwrap();
    assert!(four.contains("data:image/png;base64,UE5H") && four.contains(&html));
}

#[tokio::test(flavor = "multi_thread")]
async fn retry_images_does_not_overwrite_edits_made_during_the_download() {
    let server = MockServer::start().await;
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("game.json");
    let url = format!("{}/asset.png", server.uri());
    fs::write(
        &project,
        format!(r#"{{"image":"{url}","title":"original"}}"#),
    )
    .unwrap();
    let edited = format!(r#"{{"image":"{url}","title":"user edit"}}"#);
    let edited_path = project.clone();
    let new_text = edited.clone();
    Mock::given(method("GET"))
        .and(path("/asset.png"))
        .respond_with(move |_: &wiremock::Request| {
            fs::write(&edited_path, &new_text).unwrap();
            ResponseTemplate::new(200).set_body_raw(b"PNG", "Image/PNG")
        })
        .expect(1)
        .mount(&server)
        .await;
    let client = retry_client();
    let n = retry_failed_images(
        &client,
        &[url],
        std::slice::from_ref(&project),
        &tokio_util::sync::CancellationToken::new(),
    )
    .await;
    assert_eq!(n, 0);
    assert_eq!(fs::read_to_string(project).unwrap(), edited);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelled_image_retry_does_not_commit_a_partly_patched_project() {
    let server = MockServer::start().await;
    let cancel = tokio_util::sync::CancellationToken::new();
    let on_second = cancel.clone();
    Mock::given(path("/one.png"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(b"PNG", "image/png"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/two.png"))
        .respond_with(move |_: &wiremock::Request| {
            on_second.cancel();
            ResponseTemplate::new(200).set_body_raw(b"PNG", "image/png")
        })
        .expect(1)
        .mount(&server)
        .await;
    let urls = [
        format!("{}/one.png", server.uri()),
        format!("{}/two.png", server.uri()),
    ];
    let text = serde_json::json!({"image": urls[0], "bgImage": urls[1]}).to_string();
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("game.json");
    fs::write(&project, &text).unwrap();
    let client = retry_client();
    assert_eq!(
        retry_failed_images(&client, &urls, std::slice::from_ref(&project), &cancel).await,
        0
    );
    assert!(cancel.is_cancelled());
    assert_eq!(fs::read_to_string(project).unwrap(), text);
}
