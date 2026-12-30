//! eframe UI. Rendering only touches in-memory state; all network and file work
//! happens in [`crate::worker`].

use crate::worker::{Event, JobId, JobResult, WorkerHandle};
use cyoa_engine::{
    batch::{self, BatchItem},
    run::{OutputMode, RunOptions},
};
use eframe::egui;
use std::{collections::VecDeque, path::PathBuf, time::Duration};

mod aux_windows;
mod layout;
mod manager_center;
mod settings_window;

pub(crate) use layout::DNS_PRESETS as DNS_PRESET_LIST;

/// The Python DNS preset label for a saved endpoint.
pub(crate) fn dns_preset_label(dns: &str) -> String {
    DNS_PRESET_LIST
        .iter()
        .find(|(_, e)| *e == dns && *e != "__custom__")
        .map_or_else(
            || {
                if dns.is_empty() {
                    "System (default)"
                } else {
                    "Custom…"
                }
                .to_owned()
            },
            |(l, _)| (*l).to_owned(),
        )
}

/// Python defaults (`cyoa_downloader_app/app_info.py`).
pub const DEFAULT_MAX_WORKERS: usize = 4;
pub const DEFAULT_WAIT_TIME: u64 = 60;
const MAX_EVENTS_PER_FRAME: usize = 2000;
const IMPORT_ROWS_PER_FRAME: usize = 512;
const LOG_CAPACITY: usize = 5000;
const SETTINGS_KEY: &str = "cyoa-settings";

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    /// Python "Auto (detect)": resolved per job (cyoap_vue or ICC website).
    Auto,
    Embed,
    Zip,
    Both,
    /// ICC website as `<name>_site.zip` (Python "ICC ZIP").
    IccZip,
    /// ICC website kept as a folder (Python "ICC Folder").
    IccFolder,
    /// Pure website (no project search) as `<name>_site.zip`.
    PureZip,
    /// Pure website kept as a folder.
    PureFolder,
    /// Dedicated cyoap_vue ICC mode, ZIP (Python "CYOAP Vue ZIP").
    CyoapZip,
    /// Dedicated cyoap_vue ICC mode, folder.
    CyoapFolder,
}

impl Mode {
    pub fn is_icc(self) -> bool {
        matches!(
            self,
            Mode::Auto
                | Mode::IccZip
                | Mode::IccFolder
                | Mode::PureZip
                | Mode::PureFolder
                | Mode::CyoapZip
                | Mode::CyoapFolder
        )
    }

    /// Python `engine_mode` for this GUI mode.
    pub fn engine(self) -> cyoa_engine::run::Engine {
        match self {
            Mode::CyoapZip | Mode::CyoapFolder => cyoa_engine::run::Engine::CyoapVue,
            _ => cyoa_engine::run::Engine::Standard,
        }
    }
}

impl From<Mode> for OutputMode {
    fn from(m: Mode) -> Self {
        match m {
            // Placeholder; the worker replaces it with the detected mode.
            Mode::Auto => OutputMode::IccFolder,
            Mode::Embed => OutputMode::Embed,
            Mode::Zip => OutputMode::Zip,
            Mode::Both => OutputMode::Both,
            Mode::IccZip => OutputMode::IccZip,
            Mode::IccFolder => OutputMode::IccFolder,
            Mode::PureZip => OutputMode::PureZip,
            Mode::PureFolder => OutputMode::PureFolder,
            Mode::CyoapZip => OutputMode::IccZip,
            Mode::CyoapFolder => OutputMode::IccFolder,
        }
    }
}

/// Python `ArchivePolicy` from the shared settings.json (`archive_*`),
/// including the Browser strategy (CDP, F-028).
/// Saved Cloudflare/FlareSolverr settings (Python GUI `_load_cloudflare_settings`).
fn cloudflare_config() -> std::sync::Arc<cyoa_net::cloudflare::CloudflareConfig> {
    let mut store =
        cyoa_storage::settings::SettingsStore::new(cyoa_storage::settings::default_path());
    std::sync::Arc::new(
        store
            .load()
            .map(cyoa_net::cloudflare::CloudflareConfig::from_settings)
            .unwrap_or_default(),
    )
}

/// Saved offline viewer settings (shared settings.json, Python keys).
fn offline_viewer_config() -> Option<cyoa_engine::run::OfflineViewerOptions> {
    let mut store =
        cyoa_storage::settings::SettingsStore::new(cyoa_storage::settings::default_path());
    store
        .load()
        .ok()
        .and_then(cyoa_engine::run::OfflineViewerOptions::from_settings)
}

/// Python setting `image_cache_max_mb` (same bounds as the settings store).
fn image_cache_limit_mb(path: &std::path::Path) -> u64 {
    cyoa_storage::settings::SettingsStore::new(path)
        .load()
        .ok()
        .and_then(|s| {
            s.get("image_cache_max_mb")
                .and_then(serde_json::Value::as_u64)
        })
        .map_or(cyoa_engine::run::DEFAULT_CACHE_LIMIT_MB, |mb| {
            mb.clamp(1, 1_048_576)
        })
}

fn archive_policy() -> Result<cyoa_engine::icc::ArchivePolicy, String> {
    let mut store =
        cyoa_storage::settings::SettingsStore::new(cyoa_storage::settings::default_path());
    let policy = store
        .load()
        .map(cyoa_engine::icc::ArchivePolicy::from_settings)
        .unwrap_or_default();
    Ok(policy)
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    pub output_dir: String,
    pub mode: Mode,
    pub threads: usize,
    pub wait_time: u64,
    /// Proxy/DNS/VPN (absent in older saved state: defaults).
    #[serde(default)]
    pub net: crate::net::NetSettings,
    /// Python GUI "Fonts" checkbox (default on).
    #[serde(default = "default_true")]
    pub fonts: bool,
    /// Python GUI "Font analysis" checkbox.
    #[serde(default)]
    pub analyse_fonts: bool,
    /// Bandwidth limit in KB/s (0 = unlimited), Python GUI `bw`.
    #[serde(default)]
    pub bandwidth_kbps: f64,
    /// Python "HTTP/2" checkbox (`http2_enabled`).
    #[serde(default)]
    pub http2: bool,
    /// Python "YT Audio" checkbox (yt-dlp audio recovery, default on).
    #[serde(default = "default_true")]
    pub ytdlp: bool,
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            output_dir: std::env::current_dir()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            mode: Mode::Auto,
            threads: DEFAULT_MAX_WORKERS,
            wait_time: DEFAULT_WAIT_TIME,
            net: crate::net::NetSettings::default(),
            fonts: true,
            analyse_fonts: false,
            bandwidth_kbps: 0.0,
            http2: false,
            ytdlp: true,
        }
    }
}

impl Settings {
    fn desktop_values(&self) -> cyoa_storage::settings::Settings {
        [
            ("desktop_output_dir", self.output_dir.as_str().into()),
            ("desktop_mode", serde_json::json!(self.mode)),
            ("desktop_threads", self.threads.into()),
            ("desktop_wait_time", self.wait_time.into()),
            ("desktop_bandwidth_kbps", self.bandwidth_kbps.into()),
            ("desktop_fonts", self.fonts.into()),
            ("desktop_analyse_fonts", self.analyse_fonts.into()),
            ("desktop_ytdlp", self.ytdlp.into()),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
    }

    fn overlay_desktop(&mut self, values: &cyoa_storage::settings::Settings) {
        use serde_json::Value;
        if let Some(dir) = values.get("desktop_output_dir").and_then(Value::as_str) {
            self.output_dir = dir.to_owned();
        }
        if let Some(mode) = values
            .get("desktop_mode")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
        {
            self.mode = mode;
        }
        if let Some(threads) = values.get("desktop_threads").and_then(Value::as_u64) {
            self.threads = threads.clamp(1, 64) as usize;
        }
        if let Some(wait) = values.get("desktop_wait_time").and_then(Value::as_u64) {
            self.wait_time = wait.min(3600);
        }
        if let Some(limit) = values.get("desktop_bandwidth_kbps").and_then(Value::as_f64) {
            self.bandwidth_kbps = limit.clamp(0.0, 1_000_000.0);
        }
        for (key, field) in [
            ("desktop_fonts", &mut self.fonts),
            ("desktop_analyse_fonts", &mut self.analyse_fonts),
            ("desktop_ytdlp", &mut self.ytdlp),
            ("http2_enabled", &mut self.http2),
        ] {
            if let Some(value) = values.get(key).and_then(Value::as_bool) {
                *field = value;
            }
        }
    }
}

/// Settings-dashboard switches that change a run (Python applies them to
/// the session immediately): deep scan, selenium, gallery-dl, itch.io and
/// the yt-dlp cookie file.
struct RunToggles {
    deep_scan: bool,
    /// `cyoap_vue_first`: probe CYOAP Vue `dist/` sites before the standard flow.
    cyoap_vue_first: bool,
    /// Raw saved `ytdlp_cookies` (validated before a run starts).
    ytdlp_cookies: String,
    integrations: cyoa_engine::run::Integrations,
}

/// Python `_prepare_ytdlp_cookies` error text for a selected file that is gone.
fn cookie_file_error(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty() || std::path::Path::new(path).is_file() {
        return None;
    }
    Some(format!(
        "Cookie file was not found: {path}\nChoose a valid Netscape cookies.txt file."
    ))
}

fn saved_run_toggles(path: Option<&std::path::Path>) -> RunToggles {
    let st = path
        .and_then(|p| {
            cyoa_storage::settings::SettingsStore::new(p)
                .load()
                .ok()
                .cloned()
        })
        .unwrap_or_default();
    let flag = |k: &str, d: bool| st.get(k).and_then(serde_json::Value::as_bool).unwrap_or(d);
    let text = |k: &str| {
        st.get(k)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    let defaults = cyoa_engine::run::Integrations::default();
    let cookies = text("ytdlp_cookies");
    RunToggles {
        deep_scan: flag("deep_scan_enabled", true),
        cyoap_vue_first: flag("cyoap_vue_first", false),
        integrations: cyoa_engine::run::Integrations {
            selenium: flag("selenium_enabled", true),
            gallery_dl_mode: match text("gallery_dl_mode").as_str() {
                "" => "off".into(),
                m => m.to_lowercase(),
            },
            gallery_dl_path: match text("gallery_dl_path").as_str() {
                "" => "gallery-dl".into(),
                v => v.to_owned(),
            },
            gallery_dl_config: text("gallery_dl_config"),
            itch: flag("itch_enabled", false),
            itch_mirror_web: flag("itch_mirror_web", false),
            itch_parallel: st
                .get("itch_parallel")
                .and_then(serde_json::Value::as_i64)
                .map_or(1, |n| n.clamp(1, 16) as i32),
            itch_only: flag("itch_only", false),
            discord_refresh: flag("discord_refresh_enabled", true),
            wayback: flag("wayback_fallback_enabled", false),
            ytdlp_cookies: (!cookies.is_empty() && std::path::Path::new(&cookies).is_file())
                .then(|| std::path::PathBuf::from(&cookies)),
            ..defaults
        },
        ytdlp_cookies: cookies,
    }
}

/// Open a local preview URL (always `http://127.0.0.1:<port>/`) in the
/// default browser.
fn open_in_browser(url: &str) -> std::io::Result<()> {
    if !url.starts_with("http://127.0.0.1:") {
        return Err(std::io::Error::other("refusing non-local preview URL"));
    }
    #[cfg(windows)]
    let mut cmd = {
        let mut c = std::process::Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.spawn().map(|_| ())
}

/// Same rule as the CLI/backend: absolute http(s) URL with a host.
pub fn validate_url(input: &str) -> Result<String, &'static str> {
    let t = input.trim();
    if t.is_empty() {
        return Err("Enter a project URL.");
    }
    match url::Url::parse(t) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => {
            Ok(t.to_owned())
        }
        _ => Err("URL must start with http:// or https://"),
    }
}

/// Bounded log: oldest lines are dropped beyond `cap`.
pub struct RingLog {
    lines: VecDeque<String>,
    cap: usize,
}

impl RingLog {
    pub fn new(cap: usize) -> Self {
        Self {
            lines: VecDeque::with_capacity(cap.min(1024)),
            cap,
        }
    }
    pub fn push(&mut self, line: String) {
        if self.lines.len() == self.cap {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }
    pub fn len(&self) -> usize {
        self.lines.len()
    }
    pub fn get(&self, i: usize) -> Option<&str> {
        self.lines.get(i).map(String::as_str)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Added to the queue; starts on "Download All" (Python queue rows).
    Pending,
    Queued,
    Running {
        done: usize,
        total: usize,
    },
    Done {
        failed_assets: usize,
    },
    Failed(String),
    Cancelled,
}

pub struct Job {
    pub id: JobId,
    pub url: String,
    pub status: Status,
    pub current: String,
    /// Output filename (empty: derived) and resolved mode for a pending row.
    pub filename: String,
    pub mode: Result<Mode, String>,
    /// Paths the finished run actually wrote (a suffixed name when the
    /// default one already existed).
    pub written: Vec<PathBuf>,
}

pub struct DownloaderApp {
    settings: Settings,
    url_input: String,
    url_error: Option<&'static str>,
    jobs: Vec<Job>,
    selected: Option<usize>,
    next_id: JobId,
    log: RingLog,
    worker: Option<WorkerHandle>,
    folder_pick: Option<std::sync::mpsc::Receiver<Option<PathBuf>>>,
    list_pick: Option<ListPick>,
    list_import: Option<(std::vec::IntoIter<BatchItem>, Mode)>,
    /// Built network objects, reused while the settings stay unchanged.
    net_cache: Option<(crate::net::NetSettings, crate::net::NetRuntime)>,
    /// Shared Python-format `settings.json` and the network values last
    /// synced with it (None: no shared file, e.g. headless tests).
    shared: Option<(PathBuf, crate::net::NetSettings)>,
    /// CYOA Manager toggle, persisted only in settings.json like Python.
    manager: crate::net::ManagerPrefs,
    manager_synced: crate::net::ManagerPrefs,
    desktop_synced: cyoa_storage::settings::Settings,
    /// Last website folder output (Python `_set_last_preview_folder`).
    last_preview: Option<PathBuf>,
    /// Running local preview server (Serve).
    preview: Option<cyoa_integrations::preview::PreviewServer>,
    /// CYOA Manager library panel (Python `open_library_panel`).
    library: Option<crate::library::LibraryPanel>,
    /// Offline viewer settings panel (F-037 V5).
    viewers: Option<crate::viewers::ViewerPanel>,
    /// F-043 AI Assist panel and the session AI state (key never persisted).
    ai_panel: Option<crate::ai_panel::AiPanel>,
    ai_session: crate::ai_panel::AiSession,
    /// F-049 Settings dashboard state.
    dash: crate::settings_dashboard::SettingsDashboard,
    /// `CYOA_DESKTOP_SHOTS` screenshot script (developer aid).
    shots: Option<crate::shots::ShotScript>,
    /// Help tab and Diagnostics Center state.
    aux: aux_windows::AuxState,
    /// CYOA Manager Center (Python `_cyoa_manager_panel`).
    mgr_center: manager_center::ManagerCenter,
    e2e: E2eState,
    /// App/history update checks (F-052).
    updates: Option<crate::updates_panel::UpdatesPanel>,
    /// Python "Filename" entry next to the URL.
    fn_input: String,
    show_settings: bool,
    show_credits: bool,
    show_help: bool,
    show_diagnostics: bool,
    diag_report: Option<String>,
    /// Python `auto_detect_output` ("folder" / "zip").
    auto_pref: String,
    /// Python `cloudflare_mode` selector value.
    cf_mode: String,
    /// DNS "Custom…" row visible.
    dns_custom: bool,
    /// Progress card "Show Details".
    show_details: bool,
    logo_dark: Option<egui::TextureHandle>,
    logo_light: Option<egui::TextureHandle>,
    /// Python `_paused` (queue paused between jobs).
    paused: bool,
    /// Background Retry Assets result.
    retry_rx: Option<std::sync::mpsc::Receiver<layout::RetryResult>>,
    /// Failed assets reported by finished/running jobs (Reports Center).
    asset_failures: Vec<(JobId, crate::reports_panel::ResultRow)>,
    /// Parent token of the Retry Assets/Images/Audio operations.
    retry_cancel: tokio_util::sync::CancellationToken,
    /// Retry worker threads, joined (bounded) on exit so their yt-dlp /
    /// ffmpeg cleanup runs before the process ends.
    retry_threads: Vec<std::thread::JoinHandle<()>>,
    /// Assets reported failed by progress events, per running job: kept for
    /// Reports when the job itself fails before returning its RunReport.
    progress_failures: std::collections::HashMap<JobId, Vec<String>>,
    reports: Option<crate::reports_panel::ReportsPanel>,
    preflight: Option<crate::preflight_panel::PreflightPanel>,
}

type ListPick = std::sync::mpsc::Receiver<Option<Result<Vec<BatchItem>, String>>>;

/// Batch row mode: empty/"auto" uses the GUI default; unknown modes are
/// refused instead of silently downgraded.
pub fn batch_item_mode(default: Mode, mode: &str) -> Result<Mode, String> {
    match mode {
        "" | "auto" => Ok(default),
        "embed" => Ok(Mode::Embed),
        "zip" => Ok(Mode::Zip),
        "both" => Ok(Mode::Both),
        "website" | "website_zip" => Ok(Mode::IccZip),
        "pure_website" | "pure_website_zip" => Ok(Mode::PureZip),
        "pure_website_folder" => Ok(Mode::PureFolder),
        "website_folder" => Ok(Mode::IccFolder),
        "cyoap_vue" | "cyoap_vue_zip" => Ok(Mode::CyoapZip),
        "cyoap_vue_folder" => Ok(Mode::CyoapFolder),
        other => Err(format!(
            "mode '{other}' is not supported by the Rust port yet"
        )),
    }
}

/// Saved Python `language` (default "en").
fn saved_str_lang(path: &std::path::Path) -> String {
    cyoa_storage::settings::SettingsStore::new(path)
        .load()
        .ok()
        .and_then(|m| {
            m.get("language")
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "en".into())
}

impl DownloaderApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut settings: Settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, SETTINGS_KEY))
            .unwrap_or_default();
        let ctx = cc.egui_ctx.clone();
        let mut log = RingLog::new(LOG_CAPACITY);
        // settings.json (shared with the Python app and the CLI) wins over the
        // eframe state file for network keys.
        let shared_path = cyoa_storage::settings::default_path();
        if let Err(e) = settings.net.load_shared(&shared_path) {
            log.push(format!("Could not read {}: {e}", shared_path.display()));
        }
        let manager = cyoa_storage::settings::SettingsStore::new(&shared_path)
            .load()
            .map(crate::net::ManagerPrefs::from_python)
            .unwrap_or_default();
        let theme_mode = cyoa_storage::settings::SettingsStore::new(&shared_path)
            .load()
            .ok()
            .and_then(|m| {
                m.get("theme_mode")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "System".into());
        let accent = cyoa_storage::settings::SettingsStore::new(&shared_path)
            .load()
            .ok()
            .and_then(|m| {
                m.get("theme_accent_color")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        if let Ok(values) = cyoa_storage::settings::SettingsStore::new(&shared_path).load() {
            crate::theme::load_overrides(values);
        }
        crate::theme::install(&cc.egui_ctx, &theme_mode, &accent);
        crate::i18n::set_language(&saved_str_lang(&shared_path));
        let saved_str = |k: &str, d: &str| {
            cyoa_storage::settings::SettingsStore::new(&shared_path)
                .load()
                .ok()
                .and_then(|m| m.get(k).and_then(|v| v.as_str()).map(str::to_owned))
                .unwrap_or_else(|| d.to_owned())
        };
        let auto_pref =
            cyoa_engine::auto_detect::normalize_pref(&saved_str("auto_detect_output", "folder"))
                .to_owned();
        let cf_mode =
            cyoa_net::cloudflare::normalize_cloudflare_mode(&saved_str("cloudflare_mode", "auto"));
        // settings.json wins for portable preferences once they have been saved.
        if let Ok(values) = cyoa_storage::settings::SettingsStore::new(&shared_path).load() {
            settings.overlay_desktop(values);
        }
        let desktop_synced = settings.desktop_values();
        let ai_enabled = cyoa_storage::settings::SettingsStore::new(&shared_path)
            .load()
            .ok()
            .and_then(|s| s.get("ai_enabled").and_then(serde_json::Value::as_bool))
            .unwrap_or(false);
        let shared = Some((shared_path, settings.net.clone()));
        let worker = match WorkerHandle::spawn(Box::new(move || ctx.request_repaint())) {
            Ok(w) => Some(w),
            Err(e) => {
                log.push(format!("Could not start the download worker: {e}"));
                None
            }
        };
        Self {
            settings,
            url_input: String::new(),
            url_error: None,
            jobs: Vec::new(),
            selected: None,
            next_id: 1,
            log,
            worker,
            folder_pick: None,
            list_pick: None,
            list_import: None,
            net_cache: None,
            shared,
            manager_synced: manager.clone(),
            desktop_synced,
            last_preview: None,
            preview: None,
            library: None,
            viewers: None,
            ai_panel: None,
            dash: crate::settings_dashboard::SettingsDashboard::default(),
            shots: crate::shots::ShotScript::from_env(),
            aux: aux_windows::AuxState::default(),
            mgr_center: manager_center::ManagerCenter::default(),
            e2e: E2eState::default(),
            ai_session: crate::ai_panel::AiSession::new(ai_enabled),
            updates: None,
            fn_input: String::new(),
            show_settings: false,
            show_credits: false,
            show_help: false,
            show_diagnostics: false,
            diag_report: None,
            auto_pref,
            cf_mode,
            dns_custom: false,
            show_details: false,
            logo_dark: None,
            logo_light: None,
            paused: false,
            retry_rx: None,
            asset_failures: Vec::new(),
            retry_cancel: tokio_util::sync::CancellationToken::new(),
            retry_threads: Vec::new(),
            progress_failures: std::collections::HashMap::new(),
            reports: None,
            preflight: None,
            manager,
        }
    }

    fn job_mut(&mut self, id: JobId) -> Option<&mut Job> {
        // Ids are monotonic, so the queue is sorted by id.
        let i = self.jobs.binary_search_by_key(&id, |j| j.id).ok()?;
        self.jobs.get_mut(i)
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        let Some(worker) = &self.worker else { return };
        use std::sync::mpsc::TryRecvError;
        let mut events = Vec::new();
        let mut disconnected = false;
        while events.len() < MAX_EVENTS_PER_FRAME {
            match worker.try_recv() {
                Ok(e) => events.push(e),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if events.len() == MAX_EVENTS_PER_FRAME {
            ctx.request_repaint();
        }
        for ev in events {
            self.apply(ev);
        }
        if disconnected {
            self.worker = None;
            let jobs: Vec<_> = self
                .jobs
                .iter()
                .filter(|job| matches!(job.status, Status::Queued | Status::Running { .. }))
                .map(|job| job.id)
                .collect();
            for job in jobs {
                self.apply(Event::Finished {
                    job,
                    result: JobResult::Failed("Download worker stopped unexpectedly.".into()),
                });
            }
        }
    }

    fn apply(&mut self, ev: Event) {
        match ev {
            Event::Started { job } => {
                if let Some(j) = self.job_mut(job) {
                    j.status = Status::Running { done: 0, total: 0 };
                    let msg = format!("Started: {}", j.url);
                    self.log.push(msg);
                }
            }
            Event::Progress {
                job,
                done,
                total,
                name,
                ok,
            } => {
                if !ok {
                    self.log.push(format!("FAILED asset: {name}"));
                    self.progress_failures
                        .entry(job)
                        .or_default()
                        .push(name.clone());
                }
                if let Some(j) = self.job_mut(job) {
                    j.status = Status::Running { done, total };
                    j.current = name;
                }
            }
            Event::Finished { job, result } => {
                let pending = self.progress_failures.remove(&job).unwrap_or_default();
                let mode = self
                    .job_mut(job)
                    .and_then(|j| j.mode.as_ref().ok().copied())
                    .map(|m| crate::theme::mode_entry(m).key.to_owned())
                    .unwrap_or_default();
                let failures = match &result {
                    JobResult::Done(summary) => summary.failures.clone(),
                    _ => pending
                        .into_iter()
                        .map(|name| (name, "download failed (job did not finish)".to_owned()))
                        .collect(),
                };
                let mut seen = std::collections::HashSet::new();
                let capacity = 100_000usize.saturating_sub(self.asset_failures.len());
                self.asset_failures.extend(
                    failures
                        .iter()
                        .filter(|(url, _)| seen.insert(url))
                        .take(capacity)
                        .map(|(url, error)| {
                            (
                                job,
                                crate::reports_panel::ResultRow {
                                    result_type: "asset".into(),
                                    status: "FAIL".into(),
                                    url: url.clone(),
                                    mode: mode.clone(),
                                    filename: String::new(),
                                    error: error.clone(),
                                },
                            )
                        }),
                );
                // Folder website outputs become the Serve target.
                if let JobResult::Done(s) = &result
                    && let Some(dir) = s.written.iter().map(PathBuf::from).find(|p| p.is_dir())
                {
                    self.last_preview = Some(dir);
                    // Optional: serve the fresh website right away.
                    if self.preview.is_none() && self.serve_options().auto_after_download {
                        self.start_preview();
                    }
                }
                let line;
                if let Some(j) = self.job_mut(job) {
                    j.current.clear();
                    match result {
                        JobResult::Done(s) => {
                            j.written = s.written.iter().map(PathBuf::from).collect();
                            j.status = Status::Done {
                                failed_assets: s.failed_assets,
                            };
                            line = format!(
                                "Done: {} ({} file(s), {} failed asset(s))",
                                j.url,
                                s.written.len(),
                                s.failed_assets
                            );
                        }
                        JobResult::Failed(e) => {
                            line = format!("Failed: {}: {e}", j.url);
                            j.status = Status::Failed(e);
                        }
                        JobResult::Cancelled => {
                            j.status = Status::Cancelled;
                            line = format!("Cancelled: {}", j.url);
                        }
                    }
                    self.log.push(line);
                }
            }
        }
    }

    fn enqueue(&mut self) {
        match validate_url(&self.url_input) {
            Err(e) => self.url_error = Some(e),
            Ok(url) => {
                self.url_error = None;
                let filename = self.fn_input.trim().to_owned();
                self.enqueue_one(url, filename, Ok(self.settings.mode));
                self.url_input.clear();
                self.fn_input.clear();
            }
        }
    }

    /// Python "Add URL" / queue import: the row waits for "Download All".
    fn enqueue_one(&mut self, url: String, filename: String, mode: Result<Mode, String>) {
        let id = self.next_id;
        self.next_id += 1;
        let status = match &mode {
            Err(e) => Status::Failed(e.clone()),
            Ok(_) => Status::Pending,
        };
        self.jobs.push(Job {
            id,
            url,
            status,
            current: String::new(),
            filename,
            mode,
            written: Vec::new(),
        });
    }

    /// Python "▶ Download All": hand every pending row to the worker.
    fn download_all(&mut self) {
        self.download_pending(None);
    }

    fn download_pending(&mut self, checked: Option<&std::collections::HashSet<JobId>>) {
        if self.list_import.is_some() {
            self.log.push(
                crate::i18n::pick(
                    "Wait for the list import to finish before starting downloads.",
                    "Tunggu impor daftar selesai sebelum memulai unduhan.",
                )
                .into(),
            );
            return;
        }
        if self.retry_rx.is_some() {
            self.log.push(
                crate::i18n::pick(
                    "Wait for the retry to finish before starting downloads.",
                    "Tunggu percobaan ulang selesai sebelum memulai unduhan.",
                )
                .into(),
            );
            return;
        }
        // Python `_prepare_ytdlp_cookies`: a selected cookie file that no
        // longer exists blocks the run instead of being silently dropped.
        let pending = self.pending_indices(checked);
        if pending.is_empty() {
            self.log
                .push("Queue is empty — add a URL first.".to_owned());
            return;
        }
        let saved = saved_run_toggles(self.shared.as_ref().map(|(p, _)| p.as_path()));
        if let Some(err) = cookie_file_error(&saved.ytdlp_cookies) {
            self.log.push(err);
            return;
        }
        let has_mode = |predicate: fn(Mode) -> bool| {
            pending.iter().any(|&i| {
                self.jobs[i]
                    .mode
                    .as_ref()
                    .is_ok_and(|mode| predicate(*mode))
            })
        };
        let archive = if has_mode(Mode::is_icc) {
            archive_policy()
        } else {
            Ok(Default::default())
        };
        let auto = has_mode(|mode| mode == Mode::Auto).then(cyoa_engine::auto_detect::saved_pref);
        let manager_db = if self.manager.enabled && has_mode(|mode| !mode.is_icc()) {
            let db = cyoa_integrations::cyoa_manager::resolve_db(&self.manager.db_path);
            if db.is_none() {
                self.log
                    .push("CYOA Manager: library.sqlite3 not found; registration skipped.".into());
            }
            db
        } else {
            None
        };
        let base = self.batch_options(saved);
        let mut queued = std::collections::HashSet::new();
        for i in pending {
            let job = &self.jobs[i];
            let id = job.id;
            let status = match (&base, &job.mode) {
                (_, Err(error)) | (Err(error), _) => Status::Failed(error.clone()),
                (Ok(base), Ok(mode)) => {
                    let archive = if mode.is_icc() {
                        archive.clone()
                    } else {
                        Ok(Default::default())
                    };
                    let archive = match archive {
                        Ok(archive) => archive,
                        Err(error) => {
                            self.jobs[i].status = Status::Failed(error);
                            continue;
                        }
                    };
                    let opts = RunOptions {
                        url: job.url.clone(),
                        file_name: (!job.filename.is_empty()).then(|| job.filename.clone()),
                        mode: (*mode).into(),
                        engine: match mode.engine() {
                            cyoa_engine::run::Engine::Standard => base.engine,
                            engine => engine,
                        },
                        archive,
                        ai: base
                            .ai
                            .as_ref()
                            .map(cyoa_engine::ai_run::AiRunConfig::for_new_download),
                        ..base.clone()
                    };
                    let spec = crate::worker::JobSpec {
                        opts,
                        manager_db: if mode.is_icc() {
                            None
                        } else {
                            manager_db.clone()
                        },
                        auto: if *mode == Mode::Auto { auto } else { None },
                    };
                    use crate::worker::SubmitError;
                    match self.worker.as_ref().map(|worker| worker.start(id, spec)) {
                        Some(Ok(())) => Status::Queued,
                        Some(Err(SubmitError::Full)) => Status::Pending,
                        _ => Status::Failed("download worker unavailable".into()),
                    }
                }
            };
            if status == Status::Pending {
                self.log.push(
                    crate::i18n::pick(
                        "The worker queue is full. Remaining rows are still pending and can be started when capacity is available.",
                        "Antrean pekerja penuh. Baris yang tersisa masih menunggu dan dapat dimulai saat ada ruang.",
                    )
                    .into(),
                );
                break;
            }
            if status == Status::Queued {
                queued.insert(id);
            }
            self.jobs[i].status = status;
        }
        if !queued.is_empty() {
            self.asset_failures.retain(|(job, _)| !queued.contains(job));
        }
    }

    fn pending_indices(&self, checked: Option<&std::collections::HashSet<JobId>>) -> Vec<usize> {
        self.jobs
            .iter()
            .enumerate()
            .filter(|(_, job)| {
                job.status == Status::Pending && checked.is_none_or(|ids| ids.contains(&job.id))
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn batch_options(&mut self, saved: RunToggles) -> Result<RunOptions, String> {
        let net = self.net_runtime()?;
        let settings_path = self.shared.as_ref().map(|(p, _)| p.as_path());
        let cache_settings = settings_path
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(cyoa_storage::settings::default_path);
        Ok(RunOptions {
            output_dir: PathBuf::from(&self.settings.output_dir),
            history_path: cyoa_storage::history::default_history_path(),
            workers: self.settings.threads,
            wait_time: self.settings.wait_time,
            proxy: net.proxy,
            dns: net.dns,
            vpn: net.vpn,
            engine: if saved.cyoap_vue_first {
                cyoa_engine::run::Engine::Auto
            } else {
                cyoa_engine::run::Engine::Standard
            },
            fonts: self.settings.fonts,
            bandwidth_kbps: self.settings.bandwidth_kbps,
            cloudflare: Some(cloudflare_config()),
            analyse_fonts: self.settings.analyse_fonts,
            cache_limit_mb: image_cache_limit_mb(&cache_settings),
            offline_viewer: offline_viewer_config(),
            ai: crate::ai_panel::run_config(settings_path, &self.ai_session),
            http2: self.settings.http2,
            deep_scan: saved.deep_scan,
            integrations: cyoa_engine::run::Integrations {
                ytdlp: self.settings.ytdlp,
                ..saved.integrations
            },
            ..RunOptions::default()
        })
    }

    fn poll_list_import(&mut self, ctx: &egui::Context) {
        if let Some((mut items, default_mode)) = self.list_import.take() {
            for item in items.by_ref().take(IMPORT_ROWS_PER_FRAME) {
                let mode = batch_item_mode(default_mode, &item.mode);
                self.enqueue_one(item.url, item.filename, mode);
            }
            if items.len() > 0 {
                self.list_import = Some((items, default_mode));
                ctx.request_repaint();
            } else {
                self.log.push("List import complete.".into());
            }
            return;
        }
        let Some(rx) = &self.list_pick else { return };
        match rx.try_recv() {
            Ok(Some(Ok(items))) => {
                self.list_pick = None;
                self.log
                    .push(format!("Importing {} item(s) from list…", items.len()));
                self.list_import = Some((items.into_iter(), self.settings.mode));
                ctx.request_repaint();
            }
            Ok(Some(Err(e))) => {
                self.list_pick = None;
                self.log.push(format!("List import failed: {e}"));
            }
            Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => self.list_pick = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    fn start_list_import(&mut self, ctx: &egui::Context) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("list-import".into())
            .spawn(move || {
                // Dialog and file parsing both stay off the UI thread.
                let picked = rfd::FileDialog::new()
                    .add_filter(
                        crate::i18n::tr("Batch list"),
                        &["txt", "csv", "xlsx", "xls"],
                    )
                    .pick_file();
                let result = picked.map(|path| match batch::import_batch_file(&path) {
                    Ok(items) if items.is_empty() => {
                        Err("No valid URLs found in batch file.".to_owned())
                    }
                    Ok(items) => Ok(items),
                    Err(e) => Err(e.to_string()),
                });
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        if spawned.is_ok() {
            self.list_pick = Some(rx);
        }
    }

    /// Validated network objects; rebuilt only when the settings changed so
    /// jobs share one DNS cache / VPN status cache.
    fn net_runtime(&mut self) -> Result<crate::net::NetRuntime, String> {
        if let Some((s, rt)) = &self.net_cache
            && *s == self.settings.net
        {
            return Ok(rt.clone());
        }
        let rt = self.settings.net.build()?;
        self.net_cache = Some((self.settings.net.clone(), rt.clone()));
        Ok(rt)
    }

    /// Serve options from settings.json (defaults when unreadable).
    pub(crate) fn serve_options(&self) -> cyoa_engine::serve_tools::ServeOptions {
        let values = self
            .shared
            .as_ref()
            .and_then(|(p, _)| {
                cyoa_storage::settings::SettingsStore::new(p)
                    .load()
                    .ok()
                    .cloned()
            })
            .unwrap_or_default();
        cyoa_engine::serve_tools::ServeOptions::from_settings(&values)
    }

    fn start_preview(&mut self) {
        let Some(folder) = self.last_preview.clone() else {
            return;
        };
        let opts = self.serve_options();
        // Same toggle the CLI's `--serve` and the Library honour.
        if !opts.enabled {
            self.log.push(
                "[Server] Serve preview is disabled in Settings — not starting the server.".into(),
            );
            return;
        }
        match cyoa_integrations::preview::PreviewServer::start_with_tools(
            &folder,
            opts.port,
            opts.snippet(),
        ) {
            Ok(server) => {
                let url = server.url();
                self.log
                    .push(format!("[Server] Serving {} at {url}", folder.display()));
                if opts.open_browser
                    && let Err(e) = open_in_browser(&opts.open_url(&url))
                {
                    self.log
                        .push(format!("[Server] Could not open browser: {e}"));
                }
                self.preview = Some(server);
            }
            Err(e) => self
                .log
                .push(format!("[Server] Could not start preview: {e}")),
        }
    }

    fn library_ui(&mut self, ctx: &egui::Context) {
        let Some(mut panel) = self.library.take() else {
            return;
        };
        let action = panel.ui(ctx, || self.net_runtime());
        match action {
            Some(crate::library::LibraryAction::Queue(records, skipped)) => {
                let n = records.len();
                for (url, name) in records {
                    self.enqueue_one(url, name, Ok(self.settings.mode));
                }
                self.log
                    .push(format!("{n} URL queued; {skipped} local-only skipped."));
            }
            Some(crate::library::LibraryAction::Serve(folder)) => {
                if self.preview.take().is_some() {
                    self.log.push("[Server] Preview stopped.".to_owned());
                }
                self.last_preview = Some(folder);
                self.start_preview();
            }
            None => {}
        }
        if panel.open {
            self.library = Some(panel);
        }
    }

    fn running_job(&self) -> Option<&Job> {
        self.jobs
            .iter()
            .rev()
            .find(|j| matches!(j.status, Status::Running { .. }))
    }
}

impl eframe::App for DownloaderApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.e2e_tick(ui.ctx());
        if let Some(step) = self
            .shots
            .as_ref()
            .and_then(crate::shots::ShotScript::current)
        {
            self.show_settings = step.starts_with("settings_");
            if let Some(i) = step.strip_prefix("settings_") {
                self.dash.page = i.parse().unwrap_or(0);
            }
            self.show_help = step == "help";
            self.show_credits = step == "credits";
            self.show_diagnostics = step == "diagnostics";
            if step == "reports" && self.reports.is_none() {
                self.reports = Some(crate::reports_panel::ReportsPanel::new(
                    crate::shots::sample_rows(),
                ));
            }
            if step != "reports" {
                self.reports = None;
            }
            self.mgr_center.open = step == "manager";
            if step == "library" && self.library.is_none() {
                self.preflight = None;
                self.open_library(ui.ctx());
            }
            if step == "history" && self.updates.is_none() {
                self.updates = Some(crate::updates_panel::UpdatesPanel::new());
            }
            if step != "history" {
                self.updates = None;
            }
            if step == "preflight"
                && self.preflight.is_none()
                && let Ok(net) = self.net_runtime()
            {
                self.preflight = Some(crate::preflight_panel::PreflightPanel::start(
                    vec![(0, "http://127.0.0.1:9/game/".to_owned())],
                    net,
                    Some(cloudflare_config()),
                    ui.ctx(),
                ));
            }
        }
        if let Some(shots) = &mut self.shots {
            let target = if shots.current().is_some_and(|s| s.starts_with("settings_")) {
                egui::ViewportId::from_hash_of(settings_window::SETTINGS_VIEWPORT)
            } else {
                egui::ViewportId::ROOT
            };
            shots.tick(ui.ctx(), target);
        }
        self.poll_settings_transfer(ui.ctx());
        self.drain_events(ui.ctx());
        self.poll_list_import(ui.ctx());
        self.poll_retry();
        // Python: `_paused.set()` when the run ends.
        if self.paused
            && !self
                .jobs
                .iter()
                .any(|j| matches!(j.status, Status::Running { .. } | Status::Queued))
        {
            self.paused = false;
            if let Some(w) = &self.worker {
                w.set_paused(false);
            }
        }
        let p = crate::theme::palette(ui);
        egui::Panel::top("titlebar")
            .exact_size(90.0)
            .frame(egui::Frame::new().fill(p.panel))
            .show(ui, |ui| self.titlebar(ui));
        egui::Panel::left("sidebar")
            .exact_size(256.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(p.sidebar))
            .show(ui, |ui| self.sidebar(ui));
        // Pinned bottom: tool pills, then progress card + LOG (Python rowB + workspace).
        egui::Panel::bottom("workspace")
            .exact_size(214.0)
            .frame(egui::Frame::new().fill(p.panel).inner_margin(egui::Margin {
                left: 0,
                right: 8,
                top: 6,
                bottom: 8,
            }))
            .show(ui, |ui| {
                self.tool_strip(ui);
                ui.add_space(8.0);
                self.bottom_area(ui);
            });
        egui::Panel::bottom("action_row")
            .exact_size(54.0)
            .frame(egui::Frame::new().fill(p.bg))
            .show(ui, |ui| self.action_row(ui));
        egui::Panel::top("input")
            .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin {
                left: 10,
                right: 14,
                top: 14,
                bottom: 8,
            }))
            .show(ui, |ui| self.input_section(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.bg))
            .show(ui, |ui| self.queue_section(ui));
        self.dialogs(ui.ctx());
        self.library_ui(ui.ctx());
        if let Some(mut panel) = self.updates.take() {
            let requeue = panel.ui(ui.ctx(), || self.net_runtime());
            for (url, name) in requeue {
                self.enqueue_one(url, name, Ok(self.settings.mode));
            }
            if panel.open {
                self.updates = Some(panel);
            }
        }
        if let Some(mut panel) = self.preflight.take() {
            if panel.ui(ui.ctx()) {
                self.download_pending(Some(&panel.job_ids));
            }
            if panel.open {
                self.preflight = Some(panel);
            }
        }
        if let Some(panel) = &mut self.reports {
            panel.ui(ui.ctx());
            if !panel.open {
                self.reports = None;
            }
        }
        // Offline viewers and AI Assist render inline in the Settings window.
        // While a job runs, the worker's waker drives repaints; no idle polling.
        if self.worker.is_some() && self.running_job().is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, SETTINGS_KEY, &self.settings);
        let current = self.settings.desktop_values();
        let mut changed = current.clone();
        changed.retain(|key, value| self.desktop_synced.get(key) != Some(value));
        if !changed.is_empty()
            && let Some((path, _)) = &self.shared
        {
            match crate::net::update_shared(path, |map| map.extend(changed)) {
                Ok(()) => self.desktop_synced = current,
                Err(e) => self
                    .log
                    .push(format!("Could not save {}: {e}", path.display())),
            }
        }
        if let Some((path, _)) = &self.shared
            && self.manager != self.manager_synced
        {
            let prefs = self.manager.clone();
            match crate::net::update_shared(path, |map| prefs.write_python(map)) {
                Ok(()) => self.manager_synced = prefs,
                Err(e) => self
                    .log
                    .push(format!("Could not save {}: {e}", path.display())),
            }
        }
        if let Some((path, synced)) = &mut self.shared
            && *synced != self.settings.net
        {
            match self.settings.net.save_shared(path, synced) {
                Ok(()) => *synced = self.settings.net.clone(),
                Err(e) => self
                    .log
                    .push(format!("Could not save {}: {e}", path.display())),
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.retry_cancel.cancel();
        if let Some(mut w) = self.worker.take() {
            // Cancellation is signalled instantly; wait only briefly so closing
            // the window never feels stuck. The engine cleans temp dirs on drop.
            w.shutdown(Duration::from_millis(500));
        }
        // Retry threads poll the token (~250 ms) and then kill their process
        // tree: give them a bounded moment to do so.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        for h in self.retry_threads.drain(..) {
            while !h.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            if h.is_finished() {
                let _ = h.join();
            }
        }
    }
}

/// Developer aid: `CYOA_DESKTOP_E2E="<url>|<output dir>|<Mode>[|<filename>]"` drives the
/// real "Add URL" and "Download All" handlers once, then writes
/// `<output dir>/gui_e2e_status.txt` and closes when every job finished.
#[derive(Default)]
pub(crate) struct E2eState {
    started: bool,
    done: bool,
}

impl DownloaderApp {
    fn e2e_tick(&mut self, ctx: &egui::Context) {
        let Ok(spec) = std::env::var("CYOA_DESKTOP_E2E") else {
            return;
        };
        let parts: Vec<&str> = spec.splitn(4, '|').collect();
        let (url, out, mode, name) = match parts[..] {
            [u, o, m] => (u, o, m, ""),
            [u, o, m, n] => (u, o, m, n),
            _ => return,
        };
        if !self.e2e.started {
            self.e2e.started = true;
            self.settings.output_dir = out.to_owned();
            if let Ok(m) = serde_json::from_str::<Mode>(&format!("\"{mode}\"")) {
                self.settings.mode = m;
            }
            self.url_input = url.to_owned();
            self.fn_input = name.to_owned();
            self.enqueue();
            self.download_all();
            return;
        }
        if self.e2e.done {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
        let finished = self.jobs.iter().all(|j| {
            matches!(
                j.status,
                Status::Done { .. } | Status::Failed(_) | Status::Cancelled
            )
        });
        if finished {
            self.e2e.done = true;
            let lines: Vec<String> = self
                .jobs
                .iter()
                .map(|j| format!("{:?}	{}", j.status, j.url))
                .collect();
            let _ = std::fs::write(
                std::path::Path::new(out).join("gui_e2e_status.txt"),
                lines.join(
                    "
",
                ),
            );
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn missing_cookie_file_blocks_the_run() {
        assert_eq!(cookie_file_error("  "), None);
        assert!(cookie_file_error("Z:\\definitely\\missing\\cookies.txt").is_some());
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("cookies.txt");
        std::fs::write(&p, "# Netscape HTTP Cookie File\n").unwrap();
        assert_eq!(cookie_file_error(&p.display().to_string()), None);
    }

    #[test]
    fn image_cache_limit_reads_and_clamps_the_shared_setting() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("settings.json");
        std::fs::write(&p, r#"{"image_cache_max_mb": 7}"#).unwrap();
        assert_eq!(image_cache_limit_mb(&p), 7);
        std::fs::write(&p, r#"{"image_cache_max_mb": 0}"#).unwrap();
        assert_eq!(image_cache_limit_mb(&p), 1);
        std::fs::write(&p, "{}").unwrap();
        assert_eq!(
            image_cache_limit_mb(&p),
            cyoa_engine::run::DEFAULT_CACHE_LIMIT_MB
        );
    }

    #[test]
    fn url_validation() {
        assert!(validate_url("https://a.example/cyoa/").is_ok());
        assert!(validate_url("  http://a.example  ").is_ok());
        assert!(validate_url("").is_err());
        assert!(validate_url("ftp://a.example/").is_err());
        assert!(validate_url("example.com").is_err());
        assert!(validate_url("http://").is_err());
    }

    #[test]
    fn desktop_retries_and_downloads_cannot_overlap() {
        let mut app = headless_app(1, 0);
        assert!(app.retry_busy());
        app.jobs[0].status = Status::Pending;
        assert!(!app.retry_busy());
        let (_retry, events) = std::sync::mpsc::channel();
        app.retry_rx = Some(events);
        assert!(app.retry_busy());
        app.download_pending(None);
        assert_eq!(app.jobs[0].status, Status::Pending);
    }

    fn headless_app(jobs: usize, log_lines: usize) -> DownloaderApp {
        let mut log = RingLog::new(LOG_CAPACITY);
        for i in 0..log_lines {
            log.push(format!("log line {i}"));
        }
        DownloaderApp {
            settings: Settings::default(),
            url_input: String::new(),
            url_error: None,
            jobs: (0..jobs as JobId)
                .map(|id| Job {
                    id,
                    url: format!("https://example.com/cyoa/{id}/"),
                    status: if id % 3 == 0 {
                        Status::Running { done: 5, total: 10 }
                    } else {
                        Status::Queued
                    },
                    current: String::new(),
                    filename: String::new(),
                    mode: Ok(Mode::Embed),
                    written: Vec::new(),
                })
                .collect(),
            selected: None,
            next_id: jobs as JobId,
            log,
            worker: None,
            folder_pick: None,
            list_pick: None,
            list_import: None,
            net_cache: None,
            shared: None,
            manager: crate::net::ManagerPrefs::default(),
            manager_synced: crate::net::ManagerPrefs::default(),
            desktop_synced: Default::default(),
            last_preview: None,
            preview: None,
            library: None,
            viewers: None,
            ai_panel: None,
            dash: crate::settings_dashboard::SettingsDashboard::default(),
            shots: None,
            aux: aux_windows::AuxState::default(),
            mgr_center: manager_center::ManagerCenter::default(),
            e2e: E2eState::default(),
            ai_session: crate::ai_panel::AiSession::default(),
            updates: None,
            fn_input: String::new(),
            show_settings: false,
            show_credits: false,
            show_help: false,
            show_diagnostics: false,
            diag_report: None,
            auto_pref: "folder".into(),
            cf_mode: "auto".into(),
            dns_custom: false,
            show_details: false,
            logo_dark: None,
            logo_light: None,
            paused: false,
            retry_rx: None,
            asset_failures: Vec::new(),
            retry_cancel: tokio_util::sync::CancellationToken::new(),
            retry_threads: Vec::new(),
            progress_failures: std::collections::HashMap::new(),
            reports: None,
            preflight: None,
        }
    }

    /// Frame cost with a 100k-row queue and a full log (virtualized rows).
    /// Prints the measured time; run with `--release --nocapture` for numbers.
    #[test]
    fn hundred_thousand_row_queue_frame_time() {
        let mut app = headless_app(100_000, LOG_CAPACITY);
        app.show_help = true;
        app.show_credits = true;
        app.show_settings = true;
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 700.0),
            )),
            ..Default::default()
        };
        let frame = |app: &mut DownloaderApp| {
            let mut out = ctx.run_ui(input(), |ui| {
                app.titlebar(ui);
                app.sidebar(ui);
                app.input_section(ui);
                app.queue_section(ui);
                app.action_row(ui);
                app.tool_strip(ui);
                app.bottom_area(ui);
                app.dialogs(ui.ctx());
            });
            // No GPU here: tessellate (part of real frame cost) and discard textures.
            let _ = ctx.tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
            out.textures_delta.clear();
        };
        for _ in 0..3 {
            frame(&mut app); // warm-up (layout caches, fonts)
        }
        let n = 30;
        let start = std::time::Instant::now();
        for _ in 0..n {
            frame(&mut app);
        }
        let per_frame = start.elapsed() / n;
        println!("100k-row queue + 5000-line log: {per_frame:?} per frame");
        assert!(
            per_frame < std::time::Duration::from_millis(250),
            "{per_frame:?}"
        );
    }

    #[test]
    fn large_list_import_keeps_row_order_and_limits_each_frame() {
        let mut app = headless_app(0, 0);
        let ctx = egui::Context::default();
        let count = 100_000;
        let items: Vec<_> = (0..count)
            .map(|i| BatchItem {
                url: format!("https://example.test/{i}"),
                filename: i.to_string(),
                mode: String::new(),
            })
            .collect();
        app.list_import = Some((items.into_iter(), Mode::Zip));
        let start = std::time::Instant::now();
        let mut max_turn = std::time::Duration::ZERO;
        while app.list_import.is_some() {
            let before = app.jobs.len();
            let turn = std::time::Instant::now();
            app.poll_list_import(&ctx);
            max_turn = max_turn.max(turn.elapsed());
            assert!(app.jobs.len() - before <= IMPORT_ROWS_PER_FRAME);
        }
        println!(
            "100k rows applied in {:?} CPU wall time, longest turn {max_turn:?}",
            start.elapsed()
        );
        assert_eq!(app.jobs.len(), count);
        for (i, job) in app.jobs.iter().enumerate() {
            assert_eq!(job.filename, i.to_string());
            assert_eq!(job.mode, Ok(Mode::Zip));
        }
    }

    #[test]
    fn batch_modes_follow_default_or_are_refused() {
        assert_eq!(batch_item_mode(Mode::Zip, ""), Ok(Mode::Zip));
        assert_eq!(batch_item_mode(Mode::Zip, "auto"), Ok(Mode::Zip));
        assert_eq!(batch_item_mode(Mode::Zip, "both"), Ok(Mode::Both));
        assert_eq!(
            batch_item_mode(Mode::Embed, "website_folder"),
            Ok(Mode::IccFolder)
        );
        assert_eq!(
            batch_item_mode(Mode::Embed, "website_zip"),
            Ok(Mode::IccZip)
        );
        assert_eq!(
            batch_item_mode(Mode::Embed, "pure_website_folder"),
            Ok(Mode::PureFolder)
        );
        assert_eq!(
            batch_item_mode(Mode::Embed, "cyoap_vue_folder"),
            Ok(Mode::CyoapFolder)
        );
        assert!(batch_item_mode(Mode::Embed, "bogus").is_err());
    }

    #[test]
    fn ring_log_is_bounded() {
        let mut log = RingLog::new(3);
        for i in 0..10 {
            log.push(i.to_string());
        }
        assert_eq!(log.len(), 3);
        assert_eq!(log.get(0), Some("7"));
        assert_eq!(log.get(2), Some("9"));
    }
}
