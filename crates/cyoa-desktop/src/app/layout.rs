//! Main window layout matching the Python GUI (`_setup_ui_base` +
//! `_v466_setup_ui`): titlebar, mode sidebar, Input section with option rows,
//! queue, primary action row, tool pills, progress card and LOG.

use super::{DownloaderApp, Job, Status};
use crate::i18n::tr;
use crate::theme::{self, MODES, Palette, bold};
use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke, vec2};

/// Python `DNS_PRESETS` (runtime/state.py), in order.
pub const DNS_PRESETS: &[(&str, &str)] = &[
    ("System (default)", ""),
    ("Cloudflare 1.1.1.1 (UDP)", "1.1.1.1"),
    ("Cloudflare 1.0.0.1 (UDP)", "1.0.0.1"),
    ("Cloudflare (DoH)", "https://cloudflare-dns.com/dns-query"),
    ("Cloudflare (DoT)", "tls://one.one.one.one"),
    ("Google 8.8.8.8 (UDP)", "8.8.8.8"),
    ("Google 8.8.4.4 (UDP)", "8.8.4.4"),
    ("Google (DoH)", "https://dns.google/dns-query"),
    ("Quad9 9.9.9.9 (UDP)", "9.9.9.9"),
    ("Quad9 (DoH)", "https://dns.quad9.net/dns-query"),
    ("Quad9 (DoT)", "tls://dns.quad9.net"),
    (
        "BebasDNS Default (DoH)",
        "https://dns.bebasid.com/dns-query",
    ),
    (
        "BebasDNS Security (DoH)",
        "https://security.dns.bebasid.com/dns-query",
    ),
    (
        "BebasDNS Unfiltered (DoH)",
        "https://unfiltered.dns.bebasid.com/dns-query",
    ),
    (
        "BebasDNS Family (DoH)",
        "https://family.dns.bebasid.com/dns-query",
    ),
    ("OpenDNS 208.67.222", "208.67.222.222"),
    ("AdGuard 94.140.14", "94.140.14.14"),
    ("Custom…", "__custom__"),
];

/// Python Cloudflare selector labels and saved values.
const CF_MODES: &[(&str, &str)] = &[
    ("Off", "off"),
    ("Auto", "auto"),
    ("cloudscraper", "cloudscraper"),
    ("FlareSolverr", "flaresolverr"),
];

pub(crate) enum RetryResult {
    Assets(Result<cyoa_engine::website_recovery::WebsiteRecoverySummary, String>),
    Audio(Result<(usize, usize), String>),
    Images(String),
}

fn status_text(job: &Job) -> String {
    use crate::i18n::{pick, tr};
    match &job.status {
        Status::Pending => tr("Pending").to_owned(),
        Status::Queued => tr("Queued").to_owned(),
        Status::Running { done, total } => pick(
            format!("Running {done}/{total}"),
            format!("Berjalan {done}/{total}"),
        ),
        Status::Done { failed_assets: 0 } => tr("Done").to_owned(),
        Status::Done { failed_assets } => pick(
            format!("Done ({failed_assets} failed)"),
            format!("Selesai ({failed_assets} gagal)"),
        ),
        Status::Failed(e) => pick(format!("Failed: {e}"), format!("Gagal: {e}")),
        Status::Cancelled => tr("Cancelled").to_owned(),
    }
}

fn open_path(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(windows)]
    let mut cmd = std::process::Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(path).spawn().map(|_| ())
}

fn label(ui: &mut egui::Ui, p: &Palette, text: &str) {
    ui.label(
        RichText::new(crate::i18n::trd(text))
            .size(10.5)
            .color(p.muted),
    );
}

fn entry(
    ui: &mut egui::Ui,
    text: &mut String,
    hint: &str,
    width: f32,
    height: f32,
    mono: bool,
) -> egui::Response {
    let mut te = egui::TextEdit::singleline(text)
        .hint_text(hint)
        .desired_width(width)
        .min_size(vec2(width, height))
        .margin(Margin::symmetric(8, ((height - 18.0) / 2.0).max(2.0) as i8));
    if mono {
        te = te.font(egui::FontId::monospace(10.0));
    }
    ui.add(te)
}

fn number<T: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    v: &mut T,
    range: std::ops::RangeInclusive<T>,
) {
    ui.add_sized(
        vec2(46.0, 26.0),
        egui::DragValue::new(v)
            .range(range)
            .custom_formatter(|n, _| format!("{n}")),
    );
}

/// Run counters for the progress card (Python `_v46` progress model).
#[derive(Default)]
struct RunStats {
    total: usize,
    completed: usize,
    failed: usize,
    remaining: usize,
    job_index: usize,
    overall: f32,
}

fn run_stats(jobs: &[Job]) -> RunStats {
    let mut s = RunStats::default();
    let mut progress = 0.0f32;
    for (i, j) in jobs.iter().enumerate() {
        match &j.status {
            Status::Pending => continue,
            Status::Done { .. } => {
                s.completed += 1;
                progress += 1.0;
            }
            Status::Failed(_) | Status::Cancelled => {
                s.failed += 1;
                progress += 1.0;
            }
            Status::Running { done, total } => {
                s.remaining += 1;
                s.job_index = i + 1;
                if *total > 0 {
                    progress += *done as f32 / *total as f32;
                }
            }
            Status::Queued => s.remaining += 1,
        }
        s.total += 1;
    }
    if s.job_index == 0 {
        s.job_index = s.completed + s.failed;
    }
    s.overall = if s.total == 0 {
        0.0
    } else {
        progress / s.total as f32
    };
    s
}

fn current_is_custom(dns: &str) -> bool {
    !dns.is_empty() && !DNS_PRESETS.iter().any(|(_, v)| *v == dns)
}

impl DownloaderApp {
    /// Python TITLEBAR: logo, title stack, version, theme and language pills.
    pub(super) fn titlebar(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui);
        let dark = ui.visuals().dark_mode;
        let logo = self.logo_texture(ui.ctx(), dark);
        ui.horizontal_centered(|ui| {
            ui.add_space(24.0);
            ui.add(egui::Image::new((logo.id(), vec2(42.0, 42.0))));
            ui.add_space(26.0);
            ui.vertical(|ui| {
                ui.add_space(20.0);
                ui.label(bold(tr("CYOA Downloader"), 16.0).color(p.fg));
                ui.add_space(6.0);
                ui.label(
                    RichText::new(tr("ICC backup · serve preview · diagnostics"))
                        .size(8.5)
                        .color(p.muted),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(14.0);
                Frame::new()
                    .fill(p.surface)
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::same(2))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        ui.horizontal(|ui| {
                            // right-to-left parent: EN first so it reads ID · EN.
                            for lang in ["en", "id"] {
                                let on = crate::i18n::is_indonesian() == (lang == "id");
                                let (fill, color) = if on {
                                    (p.accent, Color32::WHITE)
                                } else {
                                    (Color32::TRANSPARENT, p.fg)
                                };
                                let text =
                                    RichText::new(lang.to_uppercase()).size(10.0).color(color);
                                if theme::flat(ui, text, fill, vec2(28.0, 26.0), true).clicked()
                                    && !on
                                {
                                    // Python `_apply_language` + saved `language`.
                                    crate::i18n::set_language(lang);
                                    self.save_shared_key("language", lang.into());
                                }
                            }
                        });
                    });
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("v{}", cyoa_core::app_version()))
                        .size(10.0)
                        .color(p.muted),
                );
            });
        });
    }

    /// Python SIDEBAR: section headers, mode cards with selection bar, icon box.
    pub(super) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui);
        let dark = ui.visuals().dark_mode;
        let auto_pref = self.auto_pref.clone();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(8.0);
                for entry in MODES {
                    if entry.key == "__sec__" {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(12.0);
                            ui.label(bold(tr(entry.name), 8.0).color(p.muted2));
                        });
                        ui.add_space(0.0);
                        ui.horizontal(|ui| {
                            ui.add_space(10.0);
                            let w = ui.available_width() - 10.0;
                            let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), egui::Sense::hover());
                            ui.painter().rect_filled(r, 0.0, p.separator);
                        });
                        ui.add_space(2.0);
                        continue;
                    }
                    let Some(mode) = entry.mode else { continue };
                    let selected = mode == self.settings.mode;
                    let width = ui.available_width() - 18.0;
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(width + 18.0, 48.0), egui::Sense::click());
                    let card =
                        egui::Rect::from_min_size(rect.min + vec2(8.0, 2.0), vec2(width, 46.0));
                    let painter = ui.painter();
                    if selected {
                        painter.rect_filled(card, CornerRadius::same(9), p.sel_row);
                        painter.rect_filled(
                            egui::Rect::from_min_size(card.min + vec2(0.0, 5.0), vec2(4.0, 36.0)),
                            CornerRadius::same(2),
                            p.sel_bar,
                        );
                    } else if resp.hovered() {
                        painter.rect_filled(card, CornerRadius::same(9), p.surface);
                    }
                    let icon_box =
                        egui::Rect::from_center_size(card.min + vec2(28.0, 23.0), vec2(25.0, 25.0));
                    if selected {
                        let sel_icon = if dark {
                            Color32::from_rgb(0x1e, 0x3a, 0x5f)
                        } else {
                            Color32::from_rgb(0xbf, 0xdb, 0xfe)
                        };
                        painter.rect_filled(icon_box, CornerRadius::same(7), sel_icon);
                    }
                    painter.text(
                        icon_box.center(),
                        egui::Align2::CENTER_CENTER,
                        entry.icon,
                        egui::FontId::proportional(14.0),
                        if selected {
                            p.sel_nm
                        } else {
                            Color32::from_rgb(0x94, 0xa3, 0xb8)
                        },
                    );
                    let name_color = if selected {
                        p.sel_nm
                    } else if dark {
                        Color32::from_rgb(0xe2, 0xe8, 0xf0)
                    } else {
                        Color32::from_rgb(0x47, 0x55, 0x69)
                    };
                    painter.text(
                        card.min + vec2(52.0, 15.0),
                        egui::Align2::LEFT_CENTER,
                        tr(entry.name),
                        egui::FontId::new(10.5, egui::FontFamily::Name("bold".into())),
                        name_color,
                    );
                    painter.text(
                        card.min + vec2(52.0, 33.0),
                        egui::Align2::LEFT_CENTER,
                        {
                            let d = theme::sidebar_desc(entry, &auto_pref);
                            if entry.key == "auto" { d } else { tr(d) }
                        },
                        egui::FontId::proportional(8.0),
                        if selected {
                            p.sel_desc
                        } else {
                            Color32::from_rgb(0x94, 0xa3, 0xb8)
                        },
                    );
                    if resp.clicked() && !selected {
                        self.settings.mode = mode;
                        self.log.push(format!("Mode: {}", entry.name));
                    }
                }
                ui.add_space(8.0);
            });
    }

    /// Python MAIN input card: header, URL row, option rows, output folder.
    pub(super) fn input_section(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui);
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.label(bold(tr("Input"), 12.0).color(p.accent));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let hdr = |ui: &mut egui::Ui, t: &str, w: f32| {
                    theme::flat(
                        ui,
                        bold(crate::i18n::trd(t), 10.0).color(p.muted),
                        p.surface2,
                        vec2(w, 26.0),
                        true,
                    )
                };
                if hdr(ui, tr("❔ Help / Guide"), 116.0).clicked() {
                    self.show_help = true;
                }
                if hdr(ui, tr("🩺 Diagnostics"), 112.0).clicked() {
                    self.show_diagnostics = true;
                    if self.diag_report.is_none() {
                        self.diag_report =
                            Some(cyoa_engine::diagnostics::dependency_check_report());
                    }
                }
                if hdr(ui, tr("© Credits"), 96.0).clicked() {
                    self.show_credits = true;
                }
            });
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.add_sized(
                vec2(50.0, 34.0),
                egui::Label::new(bold(tr("URL"), 10.5).color(p.muted)),
            );
            let rest = ui.available_width();
            let fn_w = (rest * 0.27).clamp(160.0, 300.0);
            let url_w = (rest - fn_w - 150.0 - 100.0).max(160.0);
            let r = entry(ui, &mut self.url_input, "", url_w, 34.0, false);
            ui.add_sized(
                vec2(72.0, 34.0),
                egui::Label::new(bold(tr("Filename"), 10.5).color(p.muted)),
            );
            let r2 = entry(ui, &mut self.fn_input, "", fn_w, 34.0, false);
            let enter = (r.lost_focus() || r2.lost_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let add = theme::flat(
                ui,
                bold(tr("➕  Add URL"), 10.5).color(Color32::WHITE),
                p.accent,
                vec2(ui.available_width(), 34.0),
                true,
            );
            if add.clicked() || enter {
                self.enqueue();
            }
        });
        if let Some(e) = self.url_error {
            ui.horizontal(|ui| {
                ui.add_space(72.0);
                ui.colored_label(p.danger_fg, tr(e));
            });
        }
        // Row 1: numerics, proxy, DNS.
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            label(ui, &p, tr("Threads:"));
            number(ui, &mut self.settings.threads, 1..=64);
            label(ui, &p, tr("Retry (s):"));
            number(ui, &mut self.settings.wait_time, 0..=3600);
            label(ui, &p, tr("BW (KB/s):"));
            number(ui, &mut self.settings.bandwidth_kbps, 0.0..=1_000_000.0);
            label(ui, &p, tr("Proxy:"));
            let before = self.settings.net.proxy.clone();
            entry(
                ui,
                &mut self.settings.net.proxy,
                "http://127.0.0.1:7890",
                160.0,
                26.0,
                true,
            );
            if self.settings.net.proxy != before {
                // Python `_apply_compact_proxy`.
                let n = &mut self.settings.net;
                let any = [&n.proxy, &n.proxy_http, &n.proxy_https]
                    .iter()
                    .any(|v| !v.trim().is_empty());
                n.proxy_mode = if any { "manual" } else { "disabled" }.into();
            }
            label(ui, &p, tr("DNS:"));
            let current = DNS_PRESETS
                .iter()
                .find(|(_, v)| *v == self.settings.net.dns && *v != "__custom__")
                .map(|(k, _)| *k)
                .unwrap_or(if self.settings.net.dns.is_empty() {
                    "System (default)"
                } else {
                    "Custom…"
                });
            let mut picked = None;
            egui::ComboBox::from_id_salt("dns_preset")
                .icon(crate::theme::combo_icon)
                .selected_text(RichText::new(current).size(9.5).color(p.muted))
                .width(200.0)
                .show_ui(ui, |ui| {
                    for (name, value) in DNS_PRESETS {
                        if ui.selectable_label(*name == current, *name).clicked() {
                            picked = Some(*value);
                        }
                    }
                });
            match picked {
                Some("__custom__") => self.dns_custom = true,
                Some(v) => {
                    self.dns_custom = false;
                    self.settings.net.dns = v.to_owned();
                    self.settings.net.dns_protocol = if v.is_empty() {
                        "system".into()
                    } else {
                        cyoa_net::dns::infer_dns_protocol(v, None)
                    };
                }
                None => {}
            }
        });
        if self.dns_custom || current_is_custom(&self.settings.net.dns) {
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                label(ui, &p, tr("Custom DNS:"));
                let before = self.settings.net.dns.clone();
                entry(
                    ui,
                    &mut self.settings.net.dns,
                    "1.1.1.1 or https://dns.example/dns-query",
                    260.0,
                    26.0,
                    true,
                );
                if self.settings.net.dns != before {
                    let v = self.settings.net.dns.trim().to_owned();
                    self.settings.net.dns_protocol = if v.is_empty() {
                        "system".into()
                    } else {
                        cyoa_net::dns::infer_dns_protocol(&v, None)
                    };
                }
            });
        }
        // Row 2: checkboxes and Cloudflare.
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            if theme::checkbox(
                ui,
                &p,
                &mut self.settings.fonts,
                tr("Fonts"),
                p.accent,
                true,
            )
            .changed()
            {
                let state = if self.settings.fonts {
                    "enabled"
                } else {
                    "disabled"
                };
                self.log.push(format!("[Feature] Font download: {state}"));
            }
            ui.add_space(48.0);
            if theme::checkbox(
                ui,
                &p,
                &mut self.settings.analyse_fonts,
                tr("Font Analysis"),
                p.accent,
                true,
            )
            .changed()
            {
                let state = if self.settings.analyse_fonts {
                    "enabled"
                } else {
                    "disabled"
                };
                self.log.push(format!("[Feature] Font analysis: {state}"));
            }
            ui.add_space(20.0);
            label(ui, &p, tr("Cloudflare:"));
            let current = CF_MODES
                .iter()
                .find(|(_, v)| *v == self.cf_mode)
                .map_or("Auto", |(l, _)| *l);
            let mut picked = None;
            egui::ComboBox::from_id_salt("cf_mode")
                .icon(crate::theme::combo_icon)
                .selected_text(RichText::new(current).size(9.5).color(p.muted))
                .width(125.0)
                .show_ui(ui, |ui| {
                    for (l, v) in CF_MODES {
                        if ui.selectable_label(*l == current, *l).clicked() {
                            picked = Some(*v);
                        }
                    }
                });
            if let Some(v) = picked {
                self.cf_mode = v.to_owned();
                self.save_shared_key("cloudflare_mode", v.into());
            }
            ui.add_space(14.0);
            if theme::checkbox(
                ui,
                &p,
                &mut self.settings.http2,
                tr("HTTP/2"),
                p.accent,
                true,
            )
            .changed()
            {
                let v = self.settings.http2;
                self.save_shared_key("http2_enabled", v.into());
            }
            ui.add_space(40.0);
            theme::checkbox(
                ui,
                &p,
                &mut self.settings.ytdlp,
                tr("YT Audio"),
                Color32::from_rgb(0xef, 0x44, 0x44),
                true,
            );
            ui.add_space(40.0);
            // Bound to the session the download worker reads; persisted as
            // `ai_enabled` like the AI panel's toggle.
            let before = self.ai_session.enabled;
            theme::checkbox(
                ui,
                &p,
                &mut self.ai_session.enabled,
                tr("🤖 AI Assist"),
                p.accent,
                true,
            )
            .on_hover_text(tr("Provider, mode and key: Settings → AI Assist"));
            if self.ai_session.enabled != before
                && let Some((path, _)) = &self.shared
            {
                let enabled = self.ai_session.enabled;
                if let Some(panel) = &mut self.ai_panel {
                    panel.set_enabled(enabled);
                }
                if let Err(e) = crate::net::update_shared(path, |map| {
                    map.insert("ai_enabled".into(), enabled.into());
                }) {
                    self.log
                        .push(format!("Could not save AI Assist toggle: {e}"));
                }
            }
        });
        // Row 3: list actions (right aligned).
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::flat(ui, RichText::new(tr("Export List…")).size(10.5).color(p.muted), p.surface2, vec2(208.0, 26.0), true).clicked() {
                    self.export_list();
                }
                if theme::flat(ui, RichText::new(tr("Import List…")).size(10.5).color(p.muted), p.surface2, vec2(208.0, 26.0), self.list_pick.is_none())
                    .on_hover_text(crate::i18n::tr(".txt (url | filename | mode), or .csv/.xlsx/.xls with url/filename/mode columns"))
                    .clicked()
                {
                    self.start_list_import(ui.ctx());
                }
            });
        });
        // Output folder.
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            ui.add_sized(
                vec2(100.0, 30.0),
                egui::Label::new(
                    RichText::new(tr("Output folder:"))
                        .size(10.5)
                        .color(p.muted),
                ),
            );
            let w = ui.available_width() - 120.0 - 8.0;
            entry(ui, &mut self.settings.output_dir, "", w, 30.0, false);
            let picking = self.folder_pick.is_some();
            if theme::flat(
                ui,
                RichText::new(tr("Browse…")).size(10.5).color(p.muted),
                p.surface2,
                vec2(ui.available_width(), 30.0),
                !picking,
            )
            .clicked()
            {
                let (tx, rx) = std::sync::mpsc::channel();
                let start = self.settings.output_dir.clone();
                let ctx = ui.ctx().clone();
                let spawned = std::thread::Builder::new()
                    .name("folder-dialog".into())
                    .spawn(move || {
                        let picked = rfd::FileDialog::new().set_directory(start).pick_folder();
                        let _ = tx.send(picked);
                        ctx.request_repaint();
                    });
                if spawned.is_ok() {
                    self.folder_pick = Some(rx);
                }
            }
            if let Some(rx) = &self.folder_pick {
                match rx.try_recv() {
                    Ok(picked) => {
                        if let Some(dir) = picked {
                            self.settings.output_dir = dir.display().to_string();
                        }
                        self.folder_pick = None;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => self.folder_pick = None,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
            }
        });
        ui.add_space(4.0);
    }

    /// Queue header and rows (fills the space between input and actions).
    pub(super) fn queue_section(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui);
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            ui.label(
                bold(
                    if crate::i18n::is_indonesian() {
                        format!("ANTREAN — {} ITEM", self.jobs.len())
                    } else {
                        format!(
                            "QUEUE — {} ITEM{}",
                            self.jobs.len(),
                            if self.jobs.len() == 1 { "" } else { "S" }
                        )
                    },
                    10.5,
                )
                .color(p.muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(12.0);
                if theme::flat(
                    ui,
                    RichText::new(tr("Clear All")).size(10.5).color(p.muted),
                    p.surface2,
                    vec2(72.0, 26.0),
                    true,
                )
                .clicked()
                {
                    self.jobs
                        .retain(|j| matches!(j.status, Status::Running { .. } | Status::Queued));
                    self.selected = None;
                }
                let sel = self
                    .selected
                    .and_then(|i| self.jobs.get(i).map(|j| (i, j.id, j.status.clone())));
                if theme::flat(
                    ui,
                    RichText::new(tr("Remove")).size(10.5).color(p.muted),
                    p.surface2,
                    vec2(66.0, 26.0),
                    sel.is_some(),
                )
                .clicked()
                    && let Some((i, id, status)) = sel
                {
                    if matches!(status, Status::Running { .. } | Status::Queued) {
                        if let Some(w) = &self.worker {
                            w.cancel(id);
                        }
                    } else {
                        self.jobs.remove(i);
                        self.selected = None;
                    }
                }
            });
        });
        let height = (ui.available_height() - 6.0).max(40.0);
        self.queue(ui, height);
    }

    /// Queue rows with Python mode badges (virtualized).
    pub(super) fn queue(&mut self, ui: &mut egui::Ui, height: f32) {
        let p = theme::palette(ui);
        let row_h = 30.0;
        let total = self.jobs.len();
        egui::ScrollArea::vertical()
            .id_salt("queue")
            .auto_shrink([false, false])
            .max_height(height)
            .show_rows(ui, row_h, total, |ui, range| {
                for i in range {
                    let Some(job) = self.jobs.get(i) else {
                        continue;
                    };
                    let selected = self.selected == Some(i);
                    let (rect, resp) = ui.allocate_exact_size(
                        vec2(ui.available_width(), row_h - 2.0),
                        egui::Sense::click(),
                    );
                    let rect = rect.shrink2(vec2(12.0, 0.0));
                    let painter = ui.painter();
                    if selected {
                        painter.rect_filled(rect, CornerRadius::same(6), p.sel_row);
                    } else if resp.hovered() {
                        painter.rect_filled(rect, CornerRadius::same(6), p.surface);
                    }
                    let mut x = rect.min.x + 8.0;
                    if let Ok(mode) = &job.mode {
                        let (bg, fg) = theme::badge(*mode);
                        let label = theme::mode_entry(*mode).name;
                        let galley = painter.layout_no_wrap(
                            label.to_owned(),
                            egui::FontId::proportional(8.5),
                            fg,
                        );
                        let badge = egui::Rect::from_min_size(
                            egui::pos2(x, rect.center().y - 9.0),
                            vec2(galley.size().x + 14.0, 18.0),
                        );
                        painter.rect_filled(badge, CornerRadius::same(6), bg);
                        painter.galley(
                            badge.min + vec2(7.0, 9.0 - galley.size().y / 2.0),
                            galley,
                            fg,
                        );
                        x = badge.max.x + 8.0;
                    }
                    let name = if job.filename.is_empty() {
                        job.url.clone()
                    } else {
                        format!("{} — {}", job.filename, job.url)
                    };
                    painter.text(
                        egui::pos2(x, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        name,
                        egui::FontId::proportional(10.0),
                        p.fg,
                    );
                    let color = match job.status {
                        Status::Done { failed_assets: 0 } => p.srv_fg,
                        Status::Failed(_) => p.danger_fg,
                        Status::Running { .. } | Status::Queued => p.accent,
                        _ => p.muted,
                    };
                    painter.text(
                        egui::pos2(rect.max.x - 8.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        status_text(job),
                        egui::FontId::proportional(9.0),
                        color,
                    );
                    if resp.clicked() {
                        self.selected = Some(i);
                    }
                }
            });
    }

    /// Python Row A: Download All, Preview, Pause, Start Serve, Folder.
    pub(super) fn action_row(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui);
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            let h = 32.0;
            if theme::flat(
                ui,
                bold(tr("▶  Download All"), 11.0).color(Color32::WHITE),
                p.accent,
                vec2(126.0, h),
                !self.website_retry_active,
            )
            .clicked()
            {
                self.download_all();
            }
            let idle = !self
                .jobs
                .iter()
                .any(|j| matches!(j.status, Status::Running { .. } | Status::Queued));
            if theme::flat(
                ui,
                RichText::new(tr("🔍 Preview")).size(10.5).color(p.muted),
                p.surface2,
                vec2(90.0, h),
                idle && self.preflight.is_none(),
            )
            .clicked()
            {
                self.open_preflight(ui.ctx());
            }
            let active = self
                .jobs
                .iter()
                .any(|j| matches!(j.status, Status::Running { .. } | Status::Queued));
            let label = if self.paused {
                "▶ Continue"
            } else {
                "⏸ Pause"
            };
            if theme::flat(
                ui,
                RichText::new(crate::i18n::trd(label))
                    .size(10.5)
                    .color(p.fg),
                p.surface2,
                vec2(86.0, h),
                active,
            )
            .clicked()
            {
                // Python `_toggle_pause`.
                self.paused = !self.paused;
                if let Some(w) = &self.worker {
                    w.set_paused(self.paused);
                }
                let line = if self.paused {
                    "[Pause] Download paused by user"
                } else {
                    "[Pause] Download continued"
                };
                tracing::info!("{line}");
                self.log.push(line.to_owned());
            }
            if let Some(url) = self.preview.as_ref().map(|s| s.url()) {
                if theme::flat(
                    ui,
                    RichText::new(tr("⧉ Copy URL")).size(10.5).color(p.muted),
                    p.surface2,
                    vec2(96.0, h),
                    true,
                )
                .on_hover_text(url.clone())
                .clicked()
                {
                    ui.ctx().copy_text(url.clone());
                    self.log.push(format!("[Server] Copied {url}"));
                }
                if theme::flat(
                    ui,
                    RichText::new(tr("■ Stop Serve")).size(10.5).color(p.srv_fg),
                    p.surface2,
                    vec2(112.0, h),
                    true,
                )
                .clicked()
                {
                    self.preview = None;
                    self.log.push("[Server] Preview stopped.".to_owned());
                }
            } else if theme::flat(
                ui,
                RichText::new(tr("⚡ Start Serve"))
                    .size(10.5)
                    .color(p.srv_fg),
                p.surface2,
                vec2(112.0, h),
                true,
            )
            .on_hover_text(if self.last_preview.is_some() {
                "Serve the last website folder on 127.0.0.1 and open it"
            } else {
                "Choose a downloaded website folder to serve on 127.0.0.1"
            })
            .clicked()
            {
                // No website downloaded this session (or it was moved or
                // deleted since): let the user pick one.
                if self.last_preview.as_ref().is_some_and(|p| !p.is_dir()) {
                    self.last_preview = None;
                }
                if self.last_preview.is_none() {
                    let start = std::path::PathBuf::from(&self.settings.output_dir);
                    if let Some(dir) = rfd::FileDialog::new().set_directory(start).pick_folder() {
                        self.last_preview =
                            Some(cyoa_integrations::preview::select_archive_root(&dir));
                    }
                }
                if self.last_preview.is_some() {
                    self.start_preview();
                }
            }
            if theme::flat(
                ui,
                RichText::new(tr("📁 Folder")).size(10.5).color(p.muted),
                p.surface2,
                vec2(84.0, h),
                true,
            )
            .clicked()
                && let Err(e) = open_path(std::path::Path::new(&self.settings.output_dir))
            {
                self.log.push(if crate::i18n::is_indonesian() {
                    format!("Gagal membuka folder: {e}")
                } else {
                    format!("Could not open folder: {e}")
                });
            }
        });
        ui.add_space(10.0);
    }

    /// Python Row B tool strip.
    pub(super) fn tool_strip(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.x = 2.0;
            let busy = self.retry_rx.is_some()
                || self
                    .jobs
                    .iter()
                    .any(|j| matches!(j.status, Status::Running { .. } | Status::Queued));
            if theme::pill(ui, "↺", tr("Retry Assets"), p.retry_asset, !busy).clicked() {
                self.retry_assets(ui.ctx());
            }
            if theme::pill(
                ui,
                "🖼",
                tr("Retry Images"),
                p.retry_image,
                self.retry_rx.is_none(),
            )
            .clicked()
            {
                self.retry_images(ui.ctx());
            }
            if theme::pill(
                ui,
                "🎵",
                tr("Retry Audio"),
                p.retry_audio,
                self.retry_rx.is_none(),
            )
            .clicked()
            {
                self.retry_audio(ui.ctx());
            }
            if theme::pill(ui, "🛠", tr("Settings"), p.settings, true).clicked() {
                self.show_settings = true;
            }
            if theme::pill(
                ui,
                "📋",
                tr("Reports"),
                (p.surface2, p.muted),
                self.reports.is_none(),
            )
            .clicked()
            {
                self.open_reports();
            }
            ui.add_space(12.0);
            let label = if self.manager.enabled {
                "CYOA Mgr ✓"
            } else {
                "CYOA Mgr ✗"
            };
            if theme::pill(ui, "📤", label, p.manager, !self.mgr_center.open).clicked() {
                self.mgr_center.open = true;
            }
        });
    }

    /// Python progress card (left) and LOG (right).
    pub(super) fn bottom_area(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui);
        let card_w = 400.0f32.min(ui.available_width() * 0.45);
        let h = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.add_space(8.0);
            Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(card_w - 24.0);
                        ui.set_min_height((h - 30.0).max(0.0));
                        self.progress_card(ui, &p);
                    });
                });
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.set_height((h - 8.0).max(0.0));
                self.log_panel(ui);
            });
        });
    }

    fn progress_card(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let s = run_stats(&self.jobs);
        let running = self.running_job().is_some();
        let state = crate::i18n::tr(if self.paused {
            "PAUSED"
        } else if running {
            "RUNNING"
        } else {
            "IDLE"
        });
        ui.horizontal(|ui| {
            ui.label(
                bold(
                    if crate::i18n::is_indonesian() {
                        format!(
                            "Progres: {state} | Job {} dari {} | Total {:.1}%",
                            s.job_index,
                            s.total,
                            s.overall * 100.0
                        )
                    } else {
                        format!(
                            "Progress: {state} | Job {} of {} | Overall {:.1}%",
                            s.job_index,
                            s.total,
                            s.overall * 100.0
                        )
                    },
                    11.0,
                )
                .color(p.fg),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let t = if self.show_details {
                    "Hide Details"
                } else {
                    "Show Details"
                };
                if theme::flat(
                    ui,
                    RichText::new(crate::i18n::tr(t)).size(10.5).color(p.muted),
                    p.surface2,
                    vec2(0.0, 26.0),
                    true,
                )
                .clicked()
                {
                    self.show_details = !self.show_details;
                }
            });
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new(if crate::i18n::is_indonesian() {
                format!(
                    "Job {} dari {} — Total: {:.1}%",
                    s.job_index,
                    s.total,
                    s.overall * 100.0
                )
            } else {
                format!(
                    "Job {} of {} — Overall: {:.1}%",
                    s.job_index,
                    s.total,
                    s.overall * 100.0
                )
            })
            .size(9.0)
            .color(p.muted),
        );
        ui.label(
            RichText::new(if crate::i18n::is_indonesian() {
                format!(
                    "Selesai: {} | Gagal: {} | Sisa: {}",
                    s.completed, s.failed, s.remaining
                )
            } else {
                format!(
                    "Completed: {} | Failed: {} | Remaining: {}",
                    s.completed, s.failed, s.remaining
                )
            })
            .size(9.0)
            .color(p.muted),
        );
        if self.show_details
            && let Some(j) = self.running_job()
        {
            ui.label(
                RichText::new(j.current.chars().take(60).collect::<String>())
                    .monospace()
                    .size(8.5)
                    .color(p.muted),
            );
        }
        ui.add_space(4.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(r, CornerRadius::same(4), p.surface2);
        let w = (r.width() * s.overall).max(8.0);
        ui.painter().rect_filled(
            egui::Rect::from_min_size(r.min, vec2(w, r.height())),
            CornerRadius::same(4),
            Color32::from_rgb(0x22, 0xc5, 0x5e),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if theme::flat(
                ui,
                RichText::new(tr("Cancel")).size(11.5).color(Color32::WHITE),
                Color32::from_rgb(0xb9, 0x1c, 0x1c),
                vec2(80.0, 30.0),
                true,
            )
            .clicked()
            {
                if let Some(w) = &self.worker {
                    w.cancel_all();
                }
                // Retry Assets/Images/Audio run outside the worker.
                self.retry_cancel.cancel();
                self.retry_cancel = tokio_util::sync::CancellationToken::new();
            }
            let last_error = self.jobs.iter().rev().find_map(|j| match &j.status {
                Status::Failed(e) => Some(format!("{}: {e}", j.url)),
                _ => None,
            });
            if theme::flat(
                ui,
                RichText::new(tr("Copy Error")).size(11.5).color(p.fg),
                p.surface2,
                vec2(92.0, 30.0),
                last_error.is_some(),
            )
            .clicked()
                && let Some(e) = last_error
            {
                ui.ctx().copy_text(e);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(bold(state, 9.0).color(p.muted));
            });
        });
    }

    /// Python LOG panel.
    pub(super) fn log_panel(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui);
        ui.horizontal(|ui| {
            ui.label(bold(tr("LOG"), 10.0).color(p.muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(14.0);
                if theme::flat(
                    ui,
                    RichText::new(tr("Clear")).size(10.5).color(p.muted),
                    p.surface2,
                    vec2(52.0, 24.0),
                    true,
                )
                .clicked()
                {
                    self.log = super::RingLog::new(super::LOG_CAPACITY);
                }
            });
        });
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace);
        let footer = 20.0;
        egui::ScrollArea::vertical()
            .id_salt("log")
            .auto_shrink([false, false])
            .max_height((ui.available_height() - footer).max(40.0))
            .stick_to_bottom(true)
            .show_rows(ui, row_h, self.log.len(), |ui, range| {
                for i in range {
                    if let Some(line) = self.log.get(i) {
                        ui.label(RichText::new(line).monospace().size(8.5).color(p.log_fg));
                    }
                }
            });
        ui.label(
            RichText::new(tr("Log written to: cyoa_downloader.log in output folder"))
                .size(8.5)
                .color(p.muted),
        );
    }

    /// Credits, Help, Diagnostics and Settings windows.
    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        self.aux_windows(ctx);
        self.manager_center(ctx);
        self.settings_viewport(ctx);
    }

    /// Python `_export_list`: Save As (CSV default), then a result dialog.
    /// Dialogs and the write run on a helper thread so the UI keeps painting.
    fn export_list(&mut self) {
        let items: Vec<cyoa_engine::batch::BatchItem> = self
            .jobs
            .iter()
            .map(|j| cyoa_engine::batch::BatchItem {
                url: j.url.clone(),
                filename: j.filename.clone(),
                mode: j
                    .mode
                    .as_ref()
                    .map(|m| theme::mode_entry(*m).key.to_owned())
                    .unwrap_or_default(),
            })
            .collect();
        let _ = std::thread::Builder::new()
            .name("export-list".into())
            .spawn(move || {
                if items.is_empty() {
                    rfd::MessageDialog::new()
                        .set_level(rfd::MessageLevel::Warning)
                        .set_title(crate::i18n::tr("Export List"))
                        .set_description(crate::i18n::tr(
                            "Queue is empty. Add at least one URL before exporting.",
                        ))
                        .show();
                    return;
                }
                let Some(path) = rfd::FileDialog::new()
                    .set_file_name("cyoa_queue.csv")
                    .add_filter(crate::i18n::tr("CSV list"), &["csv"])
                    .add_filter(crate::i18n::tr("Text list"), &["txt"])
                    .add_filter(crate::i18n::tr("All files"), &["*"])
                    .save_file()
                else {
                    return;
                };
                match cyoa_engine::batch::export_queue_items(&items, &path) {
                    Ok(n) => {
                        tracing::info!("Exported {n} queue item(s) to {}", path.display());
                        rfd::MessageDialog::new()
                            .set_title(crate::i18n::tr("Export Complete"))
                            .set_description(format!("Exported {n} item(s)."))
                            .show();
                    }
                    Err(e) => {
                        rfd::MessageDialog::new()
                            .set_level(rfd::MessageLevel::Error)
                            .set_title(crate::i18n::tr("Export Failed"))
                            .set_description(crate::i18n::trd(&e))
                            .show();
                    }
                }
            });
    }

    /// Python `_retry_failed`: website recovery when the output folder has
    /// work, else re-run failed queue rows, else the "nothing found" notice.
    fn retry_assets(&mut self, ctx: &egui::Context) {
        if self.retry_rx.is_some()
            || self
                .jobs
                .iter()
                .any(|job| matches!(job.status, Status::Queued | Status::Running { .. }))
        {
            return;
        }
        // Child of the app-wide retry token: Cancel and shutdown stop it.
        let retry_cancel = self.retry_cancel.child_token();
        let outdir = std::path::PathBuf::from(&self.settings.output_dir);
        if cyoa_engine::website_recovery::has_website_recovery_work(&outdir) {
            let net = match self.net_runtime() {
                Ok(n) => n,
                Err(e) => {
                    self.log.push(crate::i18n::pick(
                        format!("Retry Assets failed: {e}"),
                        format!("Retry Assets gagal: {e}"),
                    ));
                    return;
                }
            };
            self.log.push(
                crate::i18n::tr("Retry Assets: reading the website report and manifest...")
                    .to_owned(),
            );
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ctx.clone();
            let spawned = std::thread::Builder::new()
                .name("retry-assets".into())
                .spawn(move || {
                    let result = (|| {
                        let rt = tokio::runtime::Builder::new_multi_thread()
                            .worker_threads(2)
                            .enable_all()
                            .build()
                            .map_err(|e| e.to_string())?;
                        let client =
                            cyoa_net::client::FetchClient::new(cyoa_net::client::ClientConfig {
                                policy: cyoa_net::policy::DestinationPolicy {
                                    origin: None,
                                    allow_internal: cyoa_core::allow_internal_hosts(),
                                },
                                proxy: net.proxy,
                                dns: net.dns,
                                vpn: net.vpn,
                                ..Default::default()
                            })
                            .map_err(|e| e.to_string())?;
                        let cancel = retry_cancel.clone();
                        let s = cyoa_engine::website_recovery::retry_website_assets(
                            &outdir,
                            &client,
                            rt.handle(),
                            &cancel,
                        )?;
                        rt.shutdown_timeout(std::time::Duration::from_secs(1));
                        Ok(s)
                    })();
                    let _ = tx.send(RetryResult::Assets(result));
                    ctx.request_repaint();
                });
            if let Ok(handle) = spawned {
                self.retry_threads.retain(|h| !h.is_finished());
                self.retry_threads.push(handle);
                self.retry_rx = Some(rx);
                self.website_retry_active = true;
            } else if let Err(e) = spawned {
                self.log.push(format!("Could not start Retry Assets: {e}"));
            }
            return;
        }
        let failed: Vec<usize> = (0..self.jobs.len())
            .filter(|&i| matches!(self.jobs[i].status, Status::Failed(_) | Status::Cancelled))
            .collect();
        if failed.is_empty() {
            let has_results = self
                .jobs
                .iter()
                .any(|j| !matches!(j.status, Status::Pending));
            let _ = std::thread::Builder::new().name("retry-info".into()).spawn(move || {
                let (title, text) = if has_results {
                    (crate::i18n::tr("Retry Failed"), crate::i18n::tr("No failed items found."))
                } else {
                    (
                        crate::i18n::tr("Retry Assets"),
                        crate::i18n::tr("No failed_assets.txt, archive_manifest.json or failed job found in the output folder."),
                    )
                };
                rfd::MessageDialog::new().set_title(crate::i18n::trd(title)).set_description(crate::i18n::trd(text)).show();
            });
            return;
        }
        for &i in &failed {
            self.jobs[i].status = Status::Pending;
        }
        let line = crate::i18n::pick(
            format!(
                "[Retry] {} failed item(s) reset — restarting the download",
                failed.len()
            ),
            format!(
                "[Retry] {} item gagal di-reset — memulai ulang download",
                failed.len()
            ),
        );
        tracing::info!("{line}");
        self.log.push(line);
        self.download_all();
    }

    /// Python `_retry_failed_images` (dialogs, then a background re-embed).
    fn retry_images(&mut self, ctx: &egui::Context) {
        // Child of the app-wide retry token: Cancel and shutdown stop it.
        let retry_cancel = self.retry_cancel.child_token();
        use cyoa_engine::image_retry::{RetryImagesPlan, plan_retry_images};
        let outdir = std::path::absolute(&self.settings.output_dir)
            .unwrap_or_else(|_| std::path::PathBuf::from(&self.settings.output_dir));
        let info = |text: String| {
            let _ = std::thread::Builder::new()
                .name("retry-images-info".into())
                .spawn(move || {
                    rfd::MessageDialog::new()
                        .set_title(crate::i18n::tr("Retry Failed Images"))
                        .set_description(crate::i18n::trd(&text))
                        .show();
                });
        };
        let (urls, json_files) = match plan_retry_images(&outdir) {
            RetryImagesPlan::NoReports => {
                return info(format!(
                    "failed_images.txt tidak ditemukan di:
{}",
                    outdir.display()
                ));
            }
            RetryImagesPlan::NoUrls => {
                return info("No failed image URLs found in failed_images.txt".into());
            }
            RetryImagesPlan::NoProjects => {
                return info(format!(
                    "Tidak ada .json project ditemukan di:
{}",
                    outdir.display()
                ));
            }
            RetryImagesPlan::Ready { urls, json_files } => (urls, json_files),
        };
        if self
            .jobs
            .iter()
            .any(|j| matches!(j.status, Status::Running { .. } | Status::Queued))
        {
            let _ = std::thread::Builder::new()
                .name("retry-images-info".into())
                .spawn(|| {
                    rfd::MessageDialog::new()
                        .set_level(rfd::MessageLevel::Warning)
                        .set_title(crate::i18n::tr("Retry Failed Images"))
                        .set_description(crate::i18n::tr(
                            "Please wait for the current download to finish.",
                        ))
                        .show();
                });
            return;
        }
        let line = crate::i18n::pick(
            format!(
                "[Retry Images] {} failed image(s), {} project JSON file(s) found.",
                urls.len(),
                json_files.len()
            ),
            format!(
                "[Retry Images] {} gambar gagal, {} project JSON ditemukan.",
                urls.len(),
                json_files.len()
            ),
        );
        tracing::info!("{line}");
        self.log.push(line);
        let net = match self.net_runtime() {
            Ok(n) => n,
            Err(e) => {
                self.log.push(e);
                return;
            }
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("retry-images".into())
            .spawn(move || {
                let message = (|| -> Result<String, String> {
                    let rt = tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(2)
                        .enable_all()
                        .build()
                        .map_err(|e| e.to_string())?;
                    let client =
                        cyoa_net::client::FetchClient::new(cyoa_net::client::ClientConfig {
                            policy: cyoa_net::policy::DestinationPolicy {
                                origin: None,
                                allow_internal: cyoa_core::allow_internal_hosts(),
                            },
                            proxy: net.proxy,
                            dns: net.dns,
                            vpn: net.vpn,
                            ..Default::default()
                        })
                        .map_err(|e| e.to_string())?;
                    let cancel = retry_cancel.clone();
                    let n = rt.block_on(cyoa_engine::image_retry::retry_failed_images(
                        &client,
                        &urls,
                        &json_files,
                        &cancel,
                    ));
                    rt.shutdown_timeout(std::time::Duration::from_secs(1));
                    Ok(if n > 0 {
                        crate::i18n::pick(
                            format!("[Retry Images] Done — {n} image(s) embedded."),
                            format!("[Retry Images] Selesai — {n} gambar berhasil di-embed."),
                        )
                    } else {
                        "[Retry Images] No images were successfully downloaded.".to_owned()
                    })
                })()
                .unwrap_or_else(|e| format!("[Retry Images] {e}"));
                let _ = tx.send(RetryResult::Images(message));
                ctx.request_repaint();
            });
        if let Ok(handle) = spawned {
            self.retry_threads.retain(|h| !h.is_finished());
            self.retry_threads.push(handle);
            self.retry_rx = Some(rx);
        }
    }

    /// Python `_retry_youtube_audio` (status texts, background yt-dlp run).
    fn retry_audio(&mut self, ctx: &egui::Context) {
        // Child of the app-wide retry token: Cancel and shutdown stop it.
        let retry_cancel = self.retry_cancel.child_token();
        let out = std::path::absolute(&self.settings.output_dir)
            .unwrap_or_else(|_| std::path::PathBuf::from(&self.settings.output_dir));
        let Some(entries) = cyoa_engine::audio_retry::skipped_audio_entries(&out) else {
            self.log
                .push("No skipped_youtube_audio.txt found.".to_owned());
            return;
        };
        if entries.is_empty() {
            self.log.push("No YouTube URLs to retry.".to_owned());
            return;
        }
        let net = self.settings.net.clone();
        let total = entries
            .iter()
            .map(|(u, _)| u.as_str())
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        self.log.push(format!("Retry {total} YouTube audio…"));
        let cookies = self.shared.as_ref().and_then(|(p, _)| {
            let mut store = cyoa_storage::settings::SettingsStore::new(p);
            let v = store
                .load()
                .ok()?
                .get("ytdlp_cookies")?
                .as_str()?
                .trim()
                .to_owned();
            (!v.is_empty())
                .then(|| std::path::PathBuf::from(v))
                .filter(|p| p.is_file())
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("retry-audio".into())
            .spawn(move || {
                let result = (|| {
                    let ytdlp = cyoa_engine::audio::YtDlpExe {
                        vpn: net.build()?.vpn,
                        ..Default::default()
                    };
                    if !ytdlp.vpn_satisfied() {
                        return Err("Required VPN interface is not active.".into());
                    }
                    let groups = cyoa_engine::audio_retry::group_entries(&out, &entries);
                    let cfg = cyoa_engine::audio::AudioConfig {
                        enabled: true,
                        explicit_cookies: cookies,
                        browser_cookies: true,
                    };
                    let (ok, _) = cyoa_engine::audio_retry::retry_audio_groups(
                        &groups,
                        &cfg,
                        &ytdlp,
                        &retry_cancel,
                    );
                    Ok((ok, total))
                })();
                let _ = tx.send(RetryResult::Audio(result));
                ctx.request_repaint();
            });
        if let Ok(handle) = spawned {
            self.retry_threads.retain(|h| !h.is_finished());
            self.retry_threads.push(handle);
            self.retry_rx = Some(rx);
        }
    }

    /// Python `_preview_queue`.
    fn open_preflight(&mut self, ctx: &egui::Context) {
        let pending = self.pending_indices(None);
        if pending.is_empty() {
            let _ = std::thread::Builder::new()
                .name("preflight-info".into())
                .spawn(|| {
                    rfd::MessageDialog::new()
                        .set_level(rfd::MessageLevel::Warning)
                        .set_title(crate::i18n::tr("Queue Empty"))
                        .set_description(crate::i18n::tr("Add at least one URL."))
                        .show();
                });
            return;
        }
        match self.net_runtime() {
            Ok(net) => {
                let urls = pending
                    .into_iter()
                    .map(|index| {
                        let job = &self.jobs[index];
                        (job.id, job.url.clone())
                    })
                    .collect();
                self.preflight = Some(crate::preflight_panel::PreflightPanel::start(
                    urls,
                    net,
                    Some(super::cloudflare_config()),
                    ctx,
                ));
            }
            Err(e) => self.log.push(e),
        }
    }

    /// Python `open_results_panel`.
    fn open_reports(&mut self) {
        use crate::reports_panel::ResultRow;
        let mut rows: Vec<ResultRow> = self
            .jobs
            .iter()
            .filter_map(|j| {
                let (status, error) = match &j.status {
                    Status::Done { .. } => ("OK", String::new()),
                    Status::Failed(e) => ("FAIL", e.clone()),
                    Status::Cancelled => ("FAIL", "Cancelled".to_owned()),
                    _ => return None,
                };
                Some(ResultRow {
                    result_type: "job".into(),
                    status: status.into(),
                    url: j.url.clone(),
                    mode: j
                        .mode
                        .as_ref()
                        .map(|m| theme::mode_entry(*m).key.to_owned())
                        .unwrap_or_default(),
                    filename: j.filename.clone(),
                    error,
                })
            })
            .collect();
        rows.extend(self.asset_failures.iter().map(|(_, row)| row.clone()));
        if rows.is_empty() {
            let _ = std::thread::Builder::new()
                .name("reports-info".into())
                .spawn(|| {
                    rfd::MessageDialog::new()
                        .set_title(crate::i18n::tr("Reports"))
                        .set_description(crate::i18n::tr("No results yet. Run a download first."))
                        .show();
                });
            return;
        }
        self.reports = Some(crate::reports_panel::ReportsPanel::new(rows));
    }

    fn reconcile_recovered_assets(
        &mut self,
        summary: &cyoa_engine::website_recovery::WebsiteRecoverySummary,
    ) {
        if summary.recovered_by_folder.is_empty() {
            return;
        }
        let recovered: std::collections::HashMap<_, _> = self
            .jobs
            .iter()
            .filter_map(|job| {
                let urls = job
                    .written
                    .iter()
                    .filter_map(|path| path.canonicalize().ok())
                    .find_map(|path| summary.recovered_by_folder.get(&path))?;
                Some((job.id, urls))
            })
            .collect();
        let mut removed = std::collections::HashMap::<_, usize>::new();
        self.asset_failures.retain(|(job, row)| {
            let resolved = recovered
                .get(job)
                .is_some_and(|urls| urls.contains(&row.url));
            if resolved {
                *removed.entry(*job).or_default() += 1;
            }
            !resolved
        });
        for job in &mut self.jobs {
            if let Status::Done { failed_assets } = &mut job.status
                && let Some(count) = removed.get(&job.id)
            {
                *failed_assets = failed_assets.saturating_sub(*count);
            }
        }
    }

    /// Collect a retry result on the UI thread.
    pub(super) fn poll_retry(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = &self.retry_rx else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.retry_rx = None;
                self.website_retry_active = false;
                self.log.push(tr("Retry stopped unexpectedly.").into());
                return;
            }
        };
        self.retry_rx = None;
        self.website_retry_active = false;
        let message = match result {
            RetryResult::Assets(Ok(summary)) => {
                self.reconcile_recovered_assets(&summary);
                let status = tr(if summary.cancelled {
                    "Retry Assets cancelled"
                } else {
                    "Retry Assets done"
                });
                let recovered = summary.recovered_assets;
                let total = summary.discovered_assets;
                let routes = summary.new_routes;
                crate::i18n::pick(
                    format!(
                        "{status}: {recovered}/{total} asset(s) recovered, {routes} new route option(s)."
                    ),
                    format!("{status}: {recovered}/{total} aset pulih, {routes} opsi rute baru."),
                )
            }
            RetryResult::Assets(Err(e)) => format!("{}: {e}", tr("Retry Assets failed")),
            RetryResult::Audio(Ok((ok, total))) => crate::i18n::pick(
                format!("Retry YT audio done: {ok}/{total} succeeded"),
                format!("Percobaan ulang audio YT selesai: {ok}/{total} berhasil"),
            ),
            RetryResult::Audio(Err(e)) => {
                format!("{}: {}", tr("Retry Audio failed"), crate::i18n::trd(&e))
            }
            RetryResult::Images(message) => message,
        };
        tracing::info!("{message}");
        self.log.push(message);
    }

    pub(super) fn open_library(&mut self, ctx: &egui::Context) {
        let serve_enabled = self
            .shared
            .as_ref()
            .and_then(|(p, _)| {
                let mut store = cyoa_storage::settings::SettingsStore::new(p);
                store.load().ok()?.get("serve_enabled")?.as_bool()
            })
            .unwrap_or(true);
        self.library = Some(crate::library::LibraryPanel::open(
            self.manager.db_path.clone(),
            serve_enabled,
            ctx,
        ));
    }

    /// Persist one Python settings.json key.
    pub(super) fn save_shared_key(&mut self, key: &'static str, value: serde_json::Value) {
        if let Some((path, _)) = &self.shared
            && let Err(e) = crate::net::update_shared(path, |map| {
                map.insert(key.into(), value);
            })
        {
            self.log.push(format!("Could not save {key}: {e}"));
        }
    }

    /// Python `_load_logo_images` (dark/light emblem), uploaded once.
    fn logo_texture(&mut self, ctx: &egui::Context, dark: bool) -> egui::TextureHandle {
        let slot = if dark {
            &mut self.logo_dark
        } else {
            &mut self.logo_light
        };
        slot.get_or_insert_with(|| {
            let bytes: &[u8] = if dark {
                include_bytes!("../../assets/logo-dark-128.rgba")
            } else {
                include_bytes!("../../assets/logo-light-128.rgba")
            };
            let img = egui::ColorImage::from_rgba_unmultiplied([128, 128], bytes);
            ctx.load_texture(
                if dark { "logo-dark" } else { "logo-light" },
                img,
                egui::TextureOptions::LINEAR,
            )
        })
        .clone()
    }
}
