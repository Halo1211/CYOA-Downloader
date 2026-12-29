//! Python "Pre-flight Check" window (`_preview_queue`): probes every queued
//! URL on a background thread and offers "▶ Proceed with Download".

use crate::theme::{self, bold};
use cyoa_engine::preflight::Preflight;
use eframe::egui::{self, Color32, RichText, vec2};
use std::sync::mpsc::{Receiver, TryRecvError};
use tokio_util::sync::CancellationToken;

enum Msg {
    Probing(usize, String),
    Row(String, Preflight),
    Done,
}

pub struct PreflightPanel {
    pub open: bool,
    total: usize,
    status: Option<(usize, String)>,
    pub job_ids: std::collections::HashSet<crate::worker::JobId>,
    progress: f32,
    rows: Vec<(String, Preflight)>,
    done: bool,
    footer: Option<String>,
    rx: Option<Receiver<Msg>>,
    cancel: CancellationToken,
}

impl Drop for PreflightPanel {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Python summary `✓ {ok}  ⚠ {warn}  ✗ {fail}  dari {n} URL`.
pub fn summary(rows: &[(String, Preflight)], total: usize) -> String {
    let count = |k: usize| rows.iter().filter(|(_, r)| r.kind() == k).count();
    let of = if crate::i18n::is_indonesian() {
        "dari"
    } else {
        "of"
    };
    format!(
        "✓ {}  ⚠ {}  ✗ {}  {of} {total} URL",
        count(0),
        count(1),
        count(2)
    )
}

impl PreflightPanel {
    pub fn start(
        jobs: Vec<(crate::worker::JobId, String)>,
        net: crate::net::NetRuntime,
        cloudflare: Option<std::sync::Arc<cyoa_net::cloudflare::CloudflareConfig>>,
        ctx: &egui::Context,
    ) -> Self {
        let (job_ids, urls): (_, Vec<_>) = jobs.into_iter().unzip();
        let (tx, rx) = std::sync::mpsc::sync_channel(128);
        let cancel = CancellationToken::new();
        let (c, repaint, total) = (cancel.clone(), ctx.clone(), urls.len());
        let _ = std::thread::Builder::new()
            .name("preflight".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                else {
                    drop(tx);
                    repaint.request_repaint();
                    return;
                };
                let client = cyoa_net::client::FetchClient::new(cyoa_net::client::ClientConfig {
                    policy: cyoa_net::policy::DestinationPolicy {
                        origin: None,
                        allow_internal: cyoa_core::allow_internal_hosts(),
                    },
                    proxy: net.proxy,
                    dns: net.dns,
                    vpn: net.vpn,
                    cloudflare,
                    ..Default::default()
                });
                for (i, url) in urls.into_iter().enumerate() {
                    if c.is_cancelled() {
                        return;
                    }
                    if tx.send(Msg::Probing(i, url.clone())).is_err() {
                        return;
                    }
                    repaint.request_repaint();
                    let r = match &client {
                        Ok(cl) => {
                            rt.block_on(cyoa_engine::preflight::preflight_probe(cl, &url, &c))
                        }
                        Err(e) => Preflight {
                            label: "✗ ERROR",
                            color: 0xef4444,
                            detail: e.to_string().chars().take(40).collect(),
                        },
                    };
                    if c.is_cancelled() {
                        return;
                    }
                    if tx.send(Msg::Row(url, r)).is_err() {
                        return;
                    }
                    repaint.request_repaint();
                }
                let _ = tx.send(Msg::Done);
                repaint.request_repaint();
            });
        Self {
            open: true,
            total,
            status: None,
            job_ids,
            progress: 0.0,
            rows: Vec::new(),
            done: false,
            footer: None,
            rx: Some(rx),
            cancel,
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.rx else { return };
        for _ in 0..128 {
            match rx.try_recv() {
                Ok(Msg::Probing(i, url)) => {
                    let short: String = url.chars().take(50).collect();
                    self.status = Some((i + 1, short));
                    self.progress = (i + 1) as f32 / self.total.max(1) as f32;
                }
                Ok(Msg::Row(url, r)) => self.rows.push((url, r)),
                Ok(Msg::Done) => {
                    self.status = None;
                    self.progress = 1.0;
                    self.done = true;
                    self.footer = Some(summary(&self.rows, self.total));
                    self.rx = None;
                    return;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.rx = None;
                    return;
                }
            }
        }
        ctx.request_repaint();
    }

    fn status_text(&self) -> String {
        use crate::i18n::tr;
        if self.done {
            tr("Probe finished.").into()
        } else if self.rx.is_none() {
            tr("Probe stopped unexpectedly.").into()
        } else if let Some((index, url)) = &self.status {
            let label = tr("Probing");
            format!("[{index}/{}] {label}: {url}…", self.total)
        } else {
            String::new()
        }
    }

    /// Returns true when "▶ Proceed with Download" was pressed.
    pub fn ui(&mut self, ctx: &egui::Context) -> bool {
        self.poll(ctx);
        let mut proceed = false;
        let mut open = true;
        let builder = egui::ViewportBuilder::default()
            .with_title(crate::i18n::tr("Pre-flight Check"))
            .with_inner_size([760.0, 480.0]);
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("queue_preview"),
            builder,
            |ui, _| {
                if ui.ctx().input(|i| i.viewport().close_requested()) {
                    open = false;
                }
                let p = theme::palette(ui);
                // Python sets no fg_color here: the CTk default window grey.
                let win_bg = if ui.visuals().dark_mode {
                    Color32::from_rgb(0x24, 0x24, 0x24)
                } else {
                    Color32::from_rgb(0xeb, 0xeb, 0xeb)
                };
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(win_bg)
                            .inner_margin(egui::Margin::same(16)),
                    )
                    .show(ui, |ui| {
                        ui.label(bold(crate::i18n::tr("Pre-flight Check"), 14.0).color(p.fg));
                        ui.label(
                            RichText::new(crate::i18n::tr(
                                "Probing URLs before the download starts…",
                            ))
                            .size(11.0)
                            .color(p.muted),
                        );
                        ui.add(egui::ProgressBar::new(self.progress).desired_height(5.0));
                        ui.label(RichText::new(self.status_text()).size(10.0).color(p.muted));
                        let footer = 40.0;
                        ui.add_space(8.0);
                        let list_h = ui.available_height() - footer;
                        egui::Frame::new()
                            .fill(p.bg)
                            .corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                egui::ScrollArea::vertical()
                                    .auto_shrink([false, false])
                                    .max_height(list_h - 16.0)
                                    .show_rows(ui, 26.0, self.rows.len(), |ui, indices| {
                                        for i in indices {
                                            let (url, r) = &self.rows[i];
                                            let bg = if i % 2 == 0 { p.surface } else { p.bg };
                                            egui::Frame::new()
                                                .fill(bg)
                                                .corner_radius(egui::CornerRadius::same(4))
                                                .inner_margin(egui::Margin::symmetric(8, 5))
                                                .show(ui, |ui| {
                                                    ui.set_width(ui.available_width());
                                                    ui.set_min_height(16.0);
                                                    ui.horizontal(|ui| {
                                                        let c = Color32::from_rgb(
                                                            (r.color >> 16) as u8,
                                                            (r.color >> 8) as u8,
                                                            r.color as u8,
                                                        );
                                                        ui.add_sized(
                                                            vec2(90.0, 16.0),
                                                            egui::Label::new(
                                                                bold(
                                                                    crate::i18n::trd(r.label),
                                                                    10.0,
                                                                )
                                                                .color(c),
                                                            ),
                                                        );
                                                        let short: String =
                                                            url.chars().take(65).collect();
                                                        let ell = if url.chars().count() > 65 {
                                                            "…"
                                                        } else {
                                                            ""
                                                        };
                                                        ui.label(
                                                            RichText::new(format!("{short}{ell}"))
                                                                .monospace()
                                                                .size(9.0)
                                                                .color(p.muted),
                                                        );
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.label(
                                                                    RichText::new(&r.detail)
                                                                        .size(9.0)
                                                                        .color(p.muted2),
                                                                );
                                                            },
                                                        );
                                                    });
                                                });
                                        }
                                    });
                            });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if theme::flat(
                                ui,
                                bold(crate::i18n::tr("▶ Proceed with Download"), 11.0)
                                    .color(Color32::WHITE),
                                p.accent,
                                vec2(0.0, 28.0),
                                self.done,
                            )
                            .clicked()
                            {
                                proceed = true;
                            }
                            if theme::flat(
                                ui,
                                RichText::new(crate::i18n::tr("Close")).color(p.muted),
                                p.surface2,
                                vec2(80.0, 28.0),
                                true,
                            )
                            .clicked()
                            {
                                self.open = false;
                            }
                            if let Some(footer) = &self.footer {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(RichText::new(footer).size(11.0).color(p.muted));
                                    },
                                );
                            }
                        });
                    });
            },
        );
        self.open = self.open && open && !proceed;
        if !self.open {
            self.cancel.cancel();
        }
        proceed
    }
}
