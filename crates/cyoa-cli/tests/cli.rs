#![allow(clippy::unwrap_used, clippy::expect_used)]
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
fn temp_dir() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "cyoa-cli-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    // PIDs get reused (often on Windows): never inherit a stale dir from an
    // earlier run, e.g. a leftover settings.json.
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}
/// Per-test isolated profile (tests run in parallel; a shared home lets runs
/// race on the image cache and settings.json). Stable within one test thread.
fn test_home() -> PathBuf {
    let name = thread::current()
        .name()
        .unwrap_or("unnamed")
        .replace("::", "_");
    std::env::temp_dir().join(format!("cyoa-cli-test-home-{}-{name}", std::process::id()))
}
fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cyoa-downloader"))
        .env("USERPROFILE", test_home())
        .env("HOME", test_home())
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn help_succeeds() {
    let out = cli(&["--help"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("Download and process a CYOA project"));
}
#[test]
fn rejects_invalid_url() {
    let out = cli(&["not-a-url"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("invalid URL"));
}
#[test]
fn rejects_output_file() {
    let dir = temp_dir();
    let file = dir.join("not-a-directory");
    fs::write(&file, "file").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_cyoa-downloader"))
        .env("USERPROFILE", test_home())
        .env("HOME", test_home())
        .args(["https://example.com/project.json", "--output"])
        .arg(file)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("output"));
}

/// Mock server thread, stopped explicitly by `join` (no idle timeout: under
/// a loaded parallel test run the gap between two CLI runs can exceed any
/// fixed idle window, which made `both_mode_*` flaky).
struct ServerHandle {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: thread::JoinHandle<()>,
}

impl ServerHandle {
    fn join(self) -> thread::Result<()> {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.join()
    }
}

fn mock_server() -> (String, ServerHandle) {
    let (root, handle) = spawn_mock_server(|path, stream| {
        let (status, content_type, body): (&str, &str, &[u8]) = match path {
            "/project.json" => (
                "200 OK",
                "application/json",
                br#"{"rows":[{"image":"/a.png"},{"image":"/b.png"},{"image":"/missing.png"}],"points":123456789012345678901234567890,"negative":-18446744073709551617}"#,
            ),
            "/a.png" => ("200 OK", "image/png", b"first image bytes"),
            "/b.png" => ("200 OK", "image/png", b"second image bytes"),
            _ => ("404 Not Found", "text/plain", b"not found"),
        };
        reply(stream, status, content_type, body);
    });
    (format!("{root}/project.json"), handle)
}

fn reply(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn spawn_mock_server(
    mut handle_request: impl FnMut(&str, &mut TcpStream) + Send + 'static,
) -> (String, ServerHandle) {
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_flag = stop.clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let worker = thread::spawn(move || {
        let started = Instant::now();
        // Hard cap only as a safety net if a test never joins.
        while !stop_flag.load(Ordering::Relaxed) && started.elapsed() < Duration::from_secs(120) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    // Accepted sockets inherit non-blocking mode on Windows; a
                    // WouldBlock read would be misparsed as a request for "/".
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut request = [0u8; 4096];
                    let n = stream.read(&mut request).unwrap_or(0);
                    let line = String::from_utf8_lossy(&request[..n]);
                    let path = line.split_whitespace().nth(1).unwrap_or("/");
                    handle_request(path, &mut stream);
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10))
                }
                Err(_) => break,
            }
        }
    });
    (
        base,
        ServerHandle {
            stop,
            thread: worker,
        },
    )
}

struct ArchiveChild(Child);

impl ArchiveChild {
    fn start(mode: &str, url: &str, root: &Path, profile: &str) -> Self {
        let profile = root.join(profile);
        Self(
            Command::new(env!("CARGO_BIN_EXE_cyoa-downloader"))
                .env("USERPROFILE", &profile)
                .env("HOME", &profile)
                .args([
                    mode,
                    "--archive-strategy",
                    "classic",
                    "--no-deep-scan",
                    "--no-ytdlp",
                    "--output",
                ])
                .arg(root.join("archives"))
                .args([url, "same-name"])
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        )
    }

    fn assert_success(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(35);
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                let mut stderr = String::new();
                self.0
                    .stderr
                    .take()
                    .unwrap()
                    .read_to_string(&mut stderr)
                    .unwrap();
                assert!(status.success(), "{stderr}");
                return;
            }
            assert!(Instant::now() < deadline, "website download timed out");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for ArchiveChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn collision_and_crash_restart(mode: &str, cyoap: bool) {
    const MARKER: &str = ".cyoa_download_incomplete";
    let dir = temp_dir();
    let (notify, held) = std::sync::mpsc::sync_channel(1);
    let mut notify = Some(notify);
    let counts = std::sync::Arc::new(std::array::from_fn::<_, 3, _>(|_| AtomicUsize::new(0)));
    let seen = counts.clone();
    let (url, server) = spawn_mock_server(move |path, stream| {
        if let Some(index) = [
            "/first/reuse.png",
            "/first/no-store.png",
            "/first/tampered.png",
        ]
        .iter()
        .position(|asset| path == *asset)
        {
            seen[index].fetch_add(1, Ordering::Relaxed);
            if index == 1 {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nCache-Control: no-store\r\nContent-Length: 11\r\nConnection: close\r\n\r\nimage bytes");
            } else {
                reply(stream, "200 OK", "image/png", b"image bytes");
            }
            return;
        }
        if path == "/first/hold.png"
            && let Some(notify) = notify.take()
        {
            let _ = notify.send(stream.try_clone().unwrap());
            return;
        }
        if cyoap && path.ends_with("/dist/platform.json") {
            reply(stream, "200 OK", "application/json", b"{}");
        } else if cyoap && path.ends_with("/dist/nodes/list.json") {
            reply(stream, "200 OK", "application/json", b"[]");
        } else if path.ends_with("/project.json") {
            reply(stream, "200 OK", "application/json", br##"{"rows":[{"id":"r1","title":"Test row","objects":[{"id":"o1","title":"Test choice"}]}],"pointTypes":[{"name":"Points"}],"styling":{"bg":"#fff"}}"##);
        } else if path.ends_with("/hold.png") {
            reply(stream, "200 OK", "image/png", b"test image");
        } else if matches!(path, "/first/" | "/second/") {
            let first_assets = if path == "/first/" && !cyoap {
                r#"<img src="reuse.png"><img src="no-store.png"><img src="tampered.png">"#
            } else {
                ""
            };
            let body = format!(
                "<html><head><title>{path}</title></head><body>{first_assets}<img src=\"hold.png\"></body></html>"
            );
            reply(stream, "200 OK", "text/html", body.as_bytes());
        } else {
            reply(stream, "404 Not Found", "text/plain", b"not found");
        }
    });
    let first_url = format!("{url}/first/");
    let second_url = format!("{url}/second/");
    let base = dir.join("archives/same-name");
    let sibling = dir.join("archives/same-name_1");
    let (first_entry, second_entry) = if cyoap {
        ("first/index.html", "second/index.html")
    } else {
        ("index.html", "index.html")
    };
    let mut first = ArchiveChild::start(mode, &first_url, &dir, "first-profile");
    let connection = held.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(base.join(MARKER).is_file());
    let partial = base.join("partial.txt");
    fs::write(&partial, "first process").unwrap();

    let mut second = ArchiveChild::start(mode, &second_url, &dir, "second-profile");
    second.assert_success();
    assert!(first.0.try_wait().unwrap().is_none());
    assert_eq!(fs::read_to_string(&partial).unwrap(), "first process");
    assert!(base.join(MARKER).is_file());
    let second_index = fs::read_to_string(sibling.join(second_entry)).unwrap();
    assert!(second_index.contains("/second/"));
    assert!(!sibling.join(MARKER).exists());

    first.0.kill().unwrap();
    assert!(!first.0.wait().unwrap().success());
    drop(connection);
    assert!(base.join(MARKER).is_file());
    if !cyoap {
        fs::write(base.join("tampered.png"), b"wrong bytes").unwrap();
        assert_eq!(
            counts.each_ref().map(|count| count.load(Ordering::Relaxed)),
            [1, 1, 1]
        );
    }
    ArchiveChild::start(mode, &first_url, &dir, "first-profile").assert_success();
    if !cyoap {
        assert_eq!(
            counts.each_ref().map(|count| count.load(Ordering::Relaxed)),
            [1, 2, 2]
        );
        assert_eq!(fs::read(base.join("tampered.png")).unwrap(), b"image bytes");
        let root = dir.join("first-profile/.cyoa_downloader/archive-checkpoints");
        let db = cyoa_storage::archive_checkpoint::path_for(&base, &root).unwrap();
        assert!(db.is_file());
        assert!(cyoa_storage::archive_checkpoint::source(&db).is_empty());
    }
    assert!(
        fs::read_to_string(base.join(first_entry))
            .unwrap()
            .contains("/first/")
    );
    assert!(!partial.exists());
    assert!(!base.join(MARKER).exists());
    assert_eq!(
        fs::read_to_string(sibling.join(second_entry)).unwrap(),
        second_index
    );
    assert!(!dir.join("archives/same-name_2").exists());
    server.join().unwrap();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn icc_same_name_isolated_and_restartable_after_process_crash() {
    collision_and_crash_restart("--icc-folder", false);
}

#[test]
fn pure_website_same_name_isolated_and_restartable_after_process_crash() {
    collision_and_crash_restart("--pure-website-folder", false);
}

#[test]
fn autodetected_cyoap_same_name_isolated_and_restartable_after_process_crash() {
    collision_and_crash_restart("--icc-folder", true);
}

#[test]
fn both_mode_embeds_and_zips_without_overwriting() {
    let output_dir = temp_dir();
    let profile = temp_dir();
    let (url, worker) = mock_server();
    for _ in 0..2 {
        let out = Command::new(env!("CARGO_BIN_EXE_cyoa-downloader"))
            .env("USERPROFILE", &profile)
            .env("HOME", &profile)
            .args(["--both", "--threads", "2", "--wait", "0", "--output"])
            .arg(&output_dir)
            .arg(&url)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    worker.join().unwrap();
    let history =
        cyoa_storage::history::load_history(profile.join(".cyoa_downloader/download_history.json"));
    let entry = &history[&url];
    assert_eq!(entry["success"], true);
    assert_eq!(entry["mode"], "both");
    assert_eq!(entry["filename"], "project.json");
    assert_eq!(entry["metadata_state"], "ready");
    assert!(
        entry["content_length"]
            .as_str()
            .is_some_and(|n| n.parse::<u64>().is_ok_and(|n| n > 0))
    );
    let embedded = fs::read_to_string(output_dir.join("project.json.json")).unwrap();
    assert!(embedded.contains("data:image/png;base64,"));
    assert!(embedded.contains("/missing.png"));
    assert!(embedded.contains("123456789012345678901234567890"));
    assert!(embedded.contains("-18446744073709551617"));
    assert!(output_dir.join("project.json_1.json").exists());
    assert!(output_dir.join("project.json_original.json").exists());
    assert!(output_dir.join("project.json_metadata.json").exists());
    assert!(output_dir.join("failed_images.txt").exists());
    assert!(output_dir.join("failed_assets.txt").exists());
    let archives: Vec<_> = fs::read_dir(&output_dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "zip"))
        .collect();
    assert_eq!(archives.len(), 2);
    let bytes = fs::read(&archives[0]).unwrap();
    let archive = String::from_utf8_lossy(&bytes);
    assert!(archive.contains("images/a.png"));
    assert!(archive.contains("images/b.png"));
    assert!(archive.contains("project.json"));
}

#[test]
fn list_mode_rejects_missing_file_and_reports_missing_cyoap_data() {
    let home = test_home();
    let out = temp_dir();
    let missing = Command::new(env!("CARGO_BIN_EXE_cyoa-downloader"))
        .env("USERPROFILE", &home)
        .env("HOME", &home)
        .args(["-L"])
        .arg(out.join("nope.txt"))
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));

    let list = out.join("list.txt");
    let (url, server) = mock_server();
    fs::write(
        &list,
        format!("# c\n{url} | Name | cyoap_vue_folder\nnot a url\n"),
    )
    .unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_cyoa-downloader"))
        .env("USERPROFILE", &home)
        .env("HOME", &home)
        .arg("-L")
        .arg(&list)
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    server.join().unwrap();
    assert_eq!(
        run.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let raw = fs::read_to_string(out.join("failed_urls.txt")).unwrap();
    // Python appends in text mode: CRLF on Windows, LF elsewhere.
    if cfg!(windows) {
        assert!(!raw.replace("\r\n", "").contains('\n'), "bare LF: {raw:?}");
    }
    let log = raw.replace("\r\n", "\n");
    assert!(log.starts_with("# Failed batch URL downloads\n# Format: url<TAB>error_message\n\n"));
    assert!(log.contains(&format!(
        "{url}\tcyoap_vue mode selected, but dist/platform.json + dist/nodes/list.json were not found.\n"
    )));
}

#[test]
fn network_flags_are_persisted_to_settings_like_python() {
    let home = temp_dir();
    let out = temp_dir();
    let settings = home.join(".cyoa_downloader").join("settings.json");
    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cyoa-downloader"))
            .env("USERPROFILE", &home)
            .env("HOME", &home)
            .arg("http://127.0.0.1:9/p/project.json")
            .arg("-o")
            .arg(&out)
            .args(extra)
            .output()
            .unwrap()
    };
    // Invalid configuration: rejected before anything is saved.
    let bad = run(&["--vpn-policy", "bogus", "--dns", "1.1.1.1"]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(
        !settings.exists(),
        "settings written despite invalid config"
    );

    run(&[
        "--proxy-mode",
        "disabled",
        "--proxy-bypass",
        "a.test",
        "--dns",
        "1.1.1.1",
        "--dns-port",
        "5353",
        "--no-dns-ipv6",
        "--vpn-policy",
        "require",
        "--vpn-interface",
        "zz-no-such-if",
    ]);
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(saved["proxy_mode"], "disabled");
    assert_eq!(saved["proxy_no_proxy"], "a.test");
    assert_eq!(saved["dns"], "1.1.1.1");
    assert_eq!(saved["dns_protocol"], "udp");
    assert_eq!(saved["dns_port"], 5353);
    assert_eq!(saved["dns_ipv6"], false);
    assert_eq!(saved["vpn_policy"], "require");
    assert_eq!(saved["vpn_interface"], "zz-no-such-if");
}

#[test]
fn cyoa_manager_registers_embedded_json_and_zip() {
    use cyoa_integrations::cyoa_manager::list_projects;
    let home = test_home();
    let out = temp_dir();
    let db = out.join("library.sqlite3");
    fs::write(&db, b"").unwrap(); // Python requires the configured DB to exist.
    let settings_dir = home.join(".cyoa_downloader");
    fs::create_dir_all(&settings_dir).unwrap();
    fs::write(
        settings_dir.join("settings.json"),
        serde_json::json!({ "cyoa_mgr_db_path": db.to_string_lossy() }).to_string(),
    )
    .unwrap();
    for mode in ["--zip", "--both"] {
        let (url, worker) = mock_server();
        let run = Command::new(env!("CARGO_BIN_EXE_cyoa-downloader"))
            .env("USERPROFILE", &home)
            .env("HOME", &home)
            .args([mode, "--cyoa-manager", "-w", "0", "--output"])
            .arg(&out)
            .arg(&url)
            .arg("game")
            .output()
            .unwrap();
        worker.join().unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
    let projects = list_projects(Some(&db));
    assert_eq!(projects.len(), 2, "{projects:?}");
    // ZIP: extracted beside the archive; both: the embedded JSON.
    assert!(projects.iter().all(|p| p.name == "game"));
    assert!(projects.iter().any(|p| {
        p.file_path.ends_with("project.json")
            && std::path::Path::new(&p.file_path)
                .parent()
                .unwrap()
                .ends_with("game_manager")
    }));
    assert!(projects.iter().any(|p| p.file_path.ends_with("game.json")));
    assert!(
        projects
            .iter()
            .all(|p| p.project_json_url.ends_with("/project.json"))
    );
}
