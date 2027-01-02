//! GUI TinyXDroid (egui/eframe).
//!
//! Tugas berat (download, start emulator, install APK) berjalan di thread
//! terpisah. Thread pekerja mengirim `Event` lewat [`Reporter`] yang
//! memperbarui [`UiState`] bersama lalu meminta repaint.
//!
//! Tema: Gray 900 (#212121) + aksen hijau muda (#B9F6CA).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Context;
use eframe::egui;

use crate::actions;
use crate::engine::Engine;
use crate::install::{self, InstallOptions};
use crate::paths::Paths;
use crate::report::{EngineStatus, Event, Progress, Reporter};
use crate::update::{self, UpdateInfo};
use crate::util::{human_bytes, open_folder, platform_name};

const LOG_LIMIT: usize = 500;
const MONITOR_INTERVAL: Duration = Duration::from_millis(3000);

// Palet: Gray 900 + hijau muda.
const GRAY_900: egui::Color32 = egui::Color32::from_rgb(0x21, 0x21, 0x21);
const GRAY_850: egui::Color32 = egui::Color32::from_rgb(0x27, 0x27, 0x27);
const GRAY_800: egui::Color32 = egui::Color32::from_rgb(0x30, 0x30, 0x30);
const GRAY_700: egui::Color32 = egui::Color32::from_rgb(0x42, 0x42, 0x42);
const LIGHT_GREEN: egui::Color32 = egui::Color32::from_rgb(0xB9, 0xF6, 0xCA);
const GREEN: egui::Color32 = egui::Color32::from_rgb(0x81, 0xC7, 0x84);
const PROGRESS_GREEN: egui::Color32 = egui::Color32::from_rgb(0x2E, 0x7D, 0x32);
const GREEN_TEXT: egui::Color32 = egui::Color32::from_rgb(0x0E, 0x2A, 0x1A);
const TEXT: egui::Color32 = egui::Color32::from_rgb(0xF2, 0xF5, 0xF2);
const MUTED: egui::Color32 = egui::Color32::from_rgb(0xA8, 0xB2, 0xAC);
const WARN: egui::Color32 = egui::Color32::from_rgb(0xFF, 0xCC, 0x80);
const ERROR: egui::Color32 = egui::Color32::from_rgb(0xEF, 0x9A, 0x9A);
const DANGER_BG: egui::Color32 = egui::Color32::from_rgb(0x5A, 0x24, 0x24);
const DANGER_BORDER: egui::Color32 = egui::Color32::from_rgb(0x8A, 0x38, 0x38);

const LOGO_RGBA: &[u8] = include_bytes!("../assets/icon-128.rgba");
const LOGO_SIZE: u32 = 128;

fn window_icon() -> Arc<egui::IconData> {
    Arc::new(egui::IconData {
        rgba: LOGO_RGBA.to_vec(),
        width: LOGO_SIZE,
        height: LOGO_SIZE,
    })
}

fn load_logo(ctx: &egui::Context) -> egui::TextureHandle {
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [LOGO_SIZE as usize, LOGO_SIZE as usize],
        LOGO_RGBA,
    );
    ctx.load_texture("tinyxdroid-logo", image, egui::TextureOptions::LINEAR)
}

fn apply_theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();

    v.override_text_color = Some(TEXT);
    v.panel_fill = GRAY_900;
    v.window_fill = GRAY_900;
    v.faint_bg_color = GRAY_850;
    v.extreme_bg_color = egui::Color32::from_rgb(0x18, 0x18, 0x18);
    v.code_bg_color = GRAY_850;
    v.window_stroke = egui::Stroke::new(1.0_f32, GRAY_700);
    v.window_corner_radius = egui::CornerRadius::same(12);
    v.menu_corner_radius = egui::CornerRadius::same(8);
    v.hyperlink_color = LIGHT_GREEN;
    v.warn_fg_color = WARN;
    v.error_fg_color = ERROR;
    v.selection.bg_fill = egui::Color32::from_rgb(0x38, 0x5A, 0x45);
    v.selection.stroke = egui::Stroke::new(1.0_f32, LIGHT_GREEN);

    let radius = egui::CornerRadius::same(8);
    let make = |bg_fill: egui::Color32,
                weak_bg_fill: egui::Color32,
                bg_stroke: egui::Stroke,
                fg_stroke: egui::Stroke|
     -> egui::style::WidgetVisuals {
        egui::style::WidgetVisuals {
            bg_fill,
            weak_bg_fill,
            bg_stroke,
            corner_radius: radius,
            fg_stroke,
            expansion: 0.0,
        }
    };

    v.widgets.noninteractive = make(
        GRAY_900,
        GRAY_900,
        egui::Stroke::new(1.0_f32, GRAY_700),
        egui::Stroke::new(1.0_f32, TEXT),
    );
    v.widgets.inactive = make(
        GRAY_800,
        GRAY_800,
        egui::Stroke::new(1.0_f32, GRAY_700),
        egui::Stroke::new(1.0_f32, TEXT),
    );
    v.widgets.hovered = make(
        GRAY_700,
        egui::Color32::from_rgb(0x3A, 0x4A, 0x40),
        egui::Stroke::new(1.0_f32, LIGHT_GREEN),
        egui::Stroke::new(1.0_f32, LIGHT_GREEN),
    );
    v.widgets.active = make(
        GREEN,
        egui::Color32::from_rgb(0x2F, 0x4D, 0x3B),
        egui::Stroke::new(1.0_f32, LIGHT_GREEN),
        egui::Stroke::new(1.0_f32, TEXT),
    );
    v.widgets.open = v.widgets.hovered;

    ctx.set_visuals(v);
    ctx.style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(14.0, 7.0);
        style.spacing.interact_size.y = 32.0;
    });
}

fn show_logo(ui: &mut egui::Ui, logo: &egui::TextureHandle, size: f32) {
    ui.add(
        egui::Image::new(egui::load::SizedTexture::new(
            logo.id(),
            egui::vec2(size, size),
        ))
        .fit_to_exact_size(egui::vec2(size, size)),
    );
}

fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(GRAY_850)
        .stroke(egui::Stroke::new(1.0_f32, GRAY_700))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(14))
}

fn primary_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let (fill, stroke, text) = if enabled {
        (
            LIGHT_GREEN,
            egui::Stroke::new(1.0_f32, LIGHT_GREEN),
            GREEN_TEXT,
        )
    } else {
        (
            egui::Color32::from_rgb(0x3D, 0x4A, 0x41),
            egui::Stroke::new(1.0_f32, GRAY_700),
            MUTED,
        )
    };
    ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(label).strong().color(text))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(8)
            .min_size(egui::vec2(124.0, 36.0)),
    )
    .clicked()
}

fn secondary_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let text = if enabled { TEXT } else { MUTED };
    ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(label).color(text))
            .fill(GRAY_800)
            .stroke(egui::Stroke::new(1.0_f32, GRAY_700))
            .corner_radius(8)
            .min_size(egui::vec2(104.0, 36.0)),
    )
    .clicked()
}

fn danger_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let (fill, stroke, text) = if enabled {
        (DANGER_BG, egui::Stroke::new(1.0_f32, DANGER_BORDER), ERROR)
    } else {
        (
            egui::Color32::from_rgb(0x3A, 0x2A, 0x2A),
            egui::Stroke::new(1.0_f32, GRAY_700),
            MUTED,
        )
    };
    ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(label).strong().color(text))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(8)
            .min_size(egui::vec2(124.0, 36.0)),
    )
    .clicked()
}

fn draw_check(painter: &egui::Painter, center: egui::Pos2, color: egui::Color32, scale: f32) {
    let points = vec![
        center + egui::vec2(-5.0 * scale, 0.0),
        center + egui::vec2(-1.2 * scale, 3.8 * scale),
        center + egui::vec2(5.4 * scale, -4.2 * scale),
    ];
    painter.add(egui::Shape::line(
        points,
        egui::Stroke::new(2.2 * scale, color),
    ));
}

fn muted(text: &str) -> egui::RichText {
    egui::RichText::new(text).color(MUTED)
}

// ---------------------------------------------------------------------------
// Jendela utama
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum UpdateUi {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Failed(String),
}

struct UiState {
    logs: VecDeque<String>,
    progress: Option<Progress>,
    busy: bool,
    status_line: String,
    runtime_ready: bool,
    engine: EngineStatus,
    pending_apk: Option<PathBuf>,
    update: UpdateUi,
}

impl UiState {
    fn push_log(&mut self, line: String) {
        while self.logs.len() >= LOG_LIMIT {
            self.logs.pop_front();
        }
        self.logs.push_back(line);
    }
}

pub fn run(paths: Paths, initial_apk: Option<PathBuf>) -> anyhow::Result<()> {
    if let Ok(exe) = std::env::current_exe() {
        update::cleanup_leftovers(&exe);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([860.0, 640.0])
            .with_min_inner_size([680.0, 500.0])
            .with_title("TinyXDroid")
            .with_icon(window_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "TinyXDroid",
        options,
        Box::new(move |cc| Ok(Box::new(GuiApp::new(cc, paths, initial_apk)))),
    )
    .map_err(|err| anyhow::anyhow!("{err}"))
}

struct GuiApp {
    paths: Paths,
    shared: Arc<Mutex<UiState>>,
    ctx: egui::Context,
    logo: egui::TextureHandle,
    first_frame: bool,
}

impl GuiApp {
    fn new(cc: &eframe::CreationContext<'_>, paths: Paths, initial_apk: Option<PathBuf>) -> Self {
        apply_theme(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let logo = load_logo(&ctx);

        let runtime_ready = paths.runtime_installed();
        let shared = Arc::new(Mutex::new(UiState {
            logs: VecDeque::new(),
            progress: None,
            busy: false,
            status_line: if runtime_ready {
                "Ready.".to_string()
            } else {
                "Runtime is not installed yet.".to_string()
            },
            runtime_ready,
            engine: EngineStatus::Stopped,
            pending_apk: initial_apk,
            update: UpdateUi::Idle,
        }));

        // Thread monitor: cek status runtime & emulator secara berkala.
        {
            let paths = paths.clone();
            let shared = shared.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || monitor_loop(paths, shared, ctx));
        }

        // Cek update terbaru di GitHub saat aplikasi dibuka.
        {
            let shared = shared.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let result = update::check_latest();
                {
                    let mut state = shared.lock().unwrap();
                    state.update = update_ui_from(result);
                }
                ctx.request_repaint();
            });
        }

        Self {
            paths,
            shared,
            ctx,
            logo,
            first_frame: true,
        }
    }

    fn reporter(&self) -> Reporter {
        make_reporter(self.shared.clone(), self.ctx.clone())
    }

    /// Jalankan tugas di thread terpisah; UI menampilkan progress & log.
    fn spawn_task<F>(&self, task: F)
    where
        F: FnOnce(&Reporter) -> anyhow::Result<String> + Send + 'static,
    {
        {
            let mut state = self.shared.lock().unwrap();
            if state.busy {
                return;
            }
            state.busy = true;
            state.progress = None;
            state.status_line = "Working...".to_string();
        }
        let reporter = self.reporter();
        let shared = self.shared.clone();
        let ctx = self.ctx.clone();
        let paths = self.paths.clone();

        std::thread::spawn(move || {
            let result = task(&reporter);
            let status_line = match result {
                Ok(msg) => msg,
                Err(err) => {
                    let msg = format!("ERROR: {err:#}");
                    reporter.log(msg.clone());
                    msg
                }
            };
            reporter.clear_progress();
            {
                let mut state = shared.lock().unwrap();
                state.busy = false;
                state.status_line = status_line;
                state.runtime_ready = paths.runtime_installed();
            }
            ctx.request_repaint();
        });
    }

    fn start_open_apk(&self, apk: PathBuf) {
        let paths = self.paths.clone();
        self.spawn_task(move |rep| actions::open_apk(&paths, &apk, rep));
    }

    fn start_setup(&self) {
        let paths = self.paths.clone();
        self.spawn_task(move |rep| actions::setup_all(&paths, rep));
    }

    fn start_engine(&self) {
        let paths = self.paths.clone();
        self.spawn_task(move |rep| actions::start_engine(&paths, rep));
    }

    fn stop_engine(&self) {
        let paths = self.paths.clone();
        self.spawn_task(move |rep| actions::stop_engine(&paths, rep));
    }

    fn register_association(&self) {
        let paths = self.paths.clone();
        self.spawn_task(move |rep| {
            actions::register_association(&paths, rep);
            Ok("Registered TinyXDroid for .apk files (right-click an APK → Open with).".to_string())
        });
    }

    fn check_updates(&self) {
        {
            let mut state = self.shared.lock().unwrap();
            if state.busy {
                return;
            }
            state.update = UpdateUi::Checking;
            state.status_line = "Checking for updates...".to_string();
        }
        self.ctx.request_repaint();
        let shared = self.shared.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = update::check_latest();
            let (next, status) = match result {
                Ok(Some(info)) => (
                    UpdateUi::Available(info.clone()),
                    format!("Update available: v{}", info.version),
                ),
                Ok(None) => (
                    UpdateUi::UpToDate,
                    format!("TinyXDroid v{} is up to date.", env!("CARGO_PKG_VERSION")),
                ),
                Err(err) => (
                    UpdateUi::Failed(format!("{err:#}")),
                    format!("Could not check for updates: {err:#}"),
                ),
            };
            {
                let mut state = shared.lock().unwrap();
                state.update = next;
                state.status_line = status;
            }
            ctx.request_repaint();
        });
    }

    fn start_update(&self, info: UpdateInfo) {
        {
            let mut state = self.shared.lock().unwrap();
            if state.busy {
                return;
            }
            state.busy = true;
            state.progress = None;
            state.status_line = format!("Downloading TinyXDroid v{}...", info.version);
        }
        let reporter = self.reporter();
        let shared = self.shared.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let work = || -> anyhow::Result<String> {
                let target = std::env::current_exe()
                    .context("could not find the running executable")?;
                let staged = update::staged_path(&target);
                reporter.log(format!("Downloading TinyXDroid {}...", info.tag));
                update::download_update(&info, &staged, &reporter)?;
                reporter.clear_progress();
                reporter.log("Applying update and restarting...");
                update::apply_and_restart(&staged, &target)?;
                Ok(format!("Update v{} applied. Restarting...", info.version))
            };
            match work() {
                Ok(msg) => {
                    {
                        let mut state = shared.lock().unwrap();
                        state.busy = false;
                        state.status_line = msg;
                        state.update = UpdateUi::UpToDate;
                    }
                    ctx.request_repaint();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(err) => {
                    let msg = format!("ERROR: {err:#}");
                    reporter.log(msg.clone());
                    reporter.clear_progress();
                    {
                        let mut state = shared.lock().unwrap();
                        state.busy = false;
                        state.status_line = msg;
                        state.update = UpdateUi::Failed(format!("{err:#}"));
                    }
                    ctx.request_repaint();
                }
            }
        });
    }

    fn first_frame_setup(&mut self) {
        // Daftarkan ulang asosiasi tiap start supaya path exe selalu benar.
        let rep = self.reporter();
        actions::register_association(&self.paths, &rep);

        let pending = self.shared.lock().unwrap().pending_apk.take();
        if let Some(apk) = pending {
            // APK dibuka lewat "Open with" / argumen: langsung jalankan
            // (runtime akan diunduh otomatis bila belum ada).
            self.start_open_apk(apk);
        }
    }
}

impl eframe::App for GuiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.first_frame {
            self.first_frame = false;
            self.first_frame_setup();
        }

        // Drag & drop file APK ke jendela.
        let dropped: Option<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .find_map(|f| f.path.clone())
        });
        if let Some(path) = dropped {
            let busy = self.shared.lock().unwrap().busy;
            if !busy {
                self.start_open_apk(path);
            }
        }

        let (runtime_ready, busy, engine, progress, status_line, logs, update) = {
            let state = self.shared.lock().unwrap();
            (
                state.runtime_ready,
                state.busy,
                state.engine.clone(),
                state.progress.clone(),
                state.status_line.clone(),
                state.logs.iter().cloned().collect::<Vec<_>>(),
                state.update.clone(),
            )
        };

        let panel = egui::Frame::new()
            .fill(GRAY_900)
            .inner_margin(egui::Margin::same(20));
        egui::CentralPanel::default().frame(panel).show(ctx, |ui| {
            ui.horizontal(|ui| {
                show_logo(ui, &self.logo, 46.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("TinyXDroid")
                                .size(24.0)
                                .strong()
                                .color(TEXT),
                        );
                        ui.label(
                            egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                .size(12.0)
                                .color(LIGHT_GREEN),
                        );
                    });
                    ui.label(
                        muted(&format!(
                            "Run Android apps (.apk) on {} — right-click an APK → Open with → TinyXDroid.",
                            platform_name()
                        )),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(ui, "Open runtime folder", true) {
                        open_folder(&self.paths.root);
                    }
                    if secondary_button(
                        ui,
                        "Check for updates",
                        !busy && !matches!(update, UpdateUi::Checking),
                    ) {
                        self.check_updates();
                    }
                });
            });
            ui.add_space(12.0);

            if let UpdateUi::Available(info) = &update {
                let mut start_update = false;
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(0x23, 0x38, 0x2B))
                    .stroke(egui::Stroke::new(1.0_f32, GREEN))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Update available — v{}",
                                        info.version
                                    ))
                                    .strong()
                                    .color(LIGHT_GREEN),
                                );
                                ui.label(muted(
                                    "A new version was published on GitHub. The update replaces this app automatically — no uninstall needed.",
                                ));
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if primary_button(ui, "Update now", !busy) {
                                        start_update = true;
                                    }
                                },
                            );
                        });
                    });
                if start_update {
                    self.start_update(info.clone());
                }
                ui.add_space(8.0);
            }

            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("status_grid")
                    .num_columns(2)
                    .spacing([18.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(muted("Runtime:"));
                        if runtime_ready {
                            ui.colored_label(LIGHT_GREEN, "Installed");
                        } else {
                            ui.colored_label(
                                WARN,
                                "Not installed (~3 GB download on first run)",
                            );
                        }
                        ui.end_row();

                        ui.label(muted("Android:"));
                        match &engine {
                            EngineStatus::Running { serial } => {
                                ui.colored_label(LIGHT_GREEN, format!("Running ({serial})"));
                            }
                            EngineStatus::Booting { serial } => {
                                ui.colored_label(WARN, format!("Booting ({serial})"));
                            }
                            EngineStatus::Stopped => {
                                ui.label("Stopped");
                            }
                        }
                        ui.end_row();

                        ui.label(muted("Updates:"));
                        match &update {
                            UpdateUi::Idle => {
                                ui.label("Not checked");
                            }
                            UpdateUi::Checking => {
                                ui.colored_label(LIGHT_GREEN, "Checking...");
                            }
                            UpdateUi::UpToDate => {
                                ui.colored_label(
                                    LIGHT_GREEN,
                                    format!("Up to date (v{})", env!("CARGO_PKG_VERSION")),
                                );
                            }
                            UpdateUi::Available(info) => {
                                ui.colored_label(
                                    LIGHT_GREEN,
                                    format!("v{} is available", info.version),
                                );
                            }
                            UpdateUi::Failed(err) => {
                                ui.colored_label(WARN, "Could not check for updates")
                                    .on_hover_text(err);
                            }
                        }
                        ui.end_row();
                    });
            });
            ui.add_space(10.0);

            ui.horizontal_wrapped(|ui| {
                if runtime_ready {
                    if primary_button(ui, "Open APK…", !busy) {
                        match pick_apk_dialog() {
                            Some(apk) => self.start_open_apk(apk),
                            None => {
                                #[cfg(not(any(windows, target_os = "macos")))]
                                self.shared.lock().unwrap().push_log(
                                    "File dialog is not available on this platform; pass an APK path as an argument: tinyxdroid run app.apk".into(),
                                );
                            }
                        }
                    }
                } else if primary_button(ui, "Install runtime (~3 GB)", !busy) {
                    self.start_setup();
                }

                if secondary_button(ui, "Start Android", !busy && runtime_ready) {
                    self.start_engine();
                }
                if secondary_button(ui, "Stop", !busy && runtime_ready) {
                    self.stop_engine();
                }
                if secondary_button(ui, "Register .apk association", !busy) {
                    self.register_association();
                }
            });

            if let Some(p) = &progress {
                ui.add_space(10.0);
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if p.total > 0 {
                        let frac = (p.done as f32 / p.total as f32).clamp(0.0, 1.0);
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .fill(PROGRESS_GREEN)
                                .animate(true)
                                .text(format!(
                                    "{} — {} / {} ({}%)",
                                    p.label,
                                    human_bytes(p.done),
                                    human_bytes(p.total),
                                    (frac * 100.0).round() as u32
                                )),
                        );
                    } else {
                        ui.add(
                            egui::ProgressBar::new(0.0)
                                .fill(PROGRESS_GREEN)
                                .animate(true)
                                .text(p.label.clone()),
                        );
                    }
                });
            }

            if !status_line.is_empty() {
                ui.add_space(8.0);
                let status_color = if status_line.starts_with("ERROR") {
                    ERROR
                } else {
                    TEXT
                };
                ui.colored_label(status_color, egui::RichText::new(&status_line).strong());
            }

            ui.add_space(10.0);
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Log").strong().color(LIGHT_GREEN));
                ui.add_space(4.0);
                let log_height = (ui.available_height() - 8.0).max(120.0);
                egui::ScrollArea::vertical()
                    .max_height(log_height)
                    .auto_shrink([false; 2])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if logs.is_empty() {
                            ui.colored_label(MUTED, "No log entries yet.");
                        }
                        for line in &logs {
                            ui.label(
                                egui::RichText::new(line)
                                    .monospace()
                                    .size(12.0)
                                    .color(TEXT),
                            );
                        }
                    });
            });
        });
    }
}

fn update_ui_from(result: anyhow::Result<Option<UpdateInfo>>) -> UpdateUi {
    match result {
        Ok(Some(info)) => UpdateUi::Available(info),
        Ok(None) => UpdateUi::UpToDate,
        Err(err) => UpdateUi::Failed(format!("{err:#}")),
    }
}

fn make_reporter(shared: Arc<Mutex<UiState>>, ctx: egui::Context) -> Reporter {
    Reporter::new(move |event| {
        {
            let mut state = shared.lock().unwrap();
            match event {
                Event::Log(line) => state.push_log(line),
                Event::Progress(p) => state.progress = p,
                Event::Engine(status) => state.engine = status,
            }
        }
        ctx.request_repaint();
    })
}

fn monitor_loop(paths: Paths, shared: Arc<Mutex<UiState>>, ctx: egui::Context) {
    loop {
        let runtime_ready = paths.runtime_installed();
        let engine = if runtime_ready {
            Engine::new(&paths).current_status()
        } else {
            EngineStatus::Stopped
        };
        {
            let mut state = shared.lock().unwrap();
            state.runtime_ready = runtime_ready;
            if state.engine != engine {
                state.engine = engine;
            }
        }
        ctx.request_repaint();
        std::thread::sleep(MONITOR_INTERVAL);
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn pick_apk_dialog() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Android Package (*.apk)", &["apk"])
        .set_title("Choose an APK file")
        .pick_file()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn pick_apk_dialog() -> Option<PathBuf> {
    None
}

// ---------------------------------------------------------------------------
// Installer & uninstaller (wizard tanpa admin)
// ---------------------------------------------------------------------------

struct InstallerApp {
    source_exe: PathBuf,
    initial_apk: Option<PathBuf>,
    paths: Paths,
    options: InstallOptions,
    download_now: bool,
    page: InstallerPage,
    busy: bool,
    result: Arc<Mutex<Option<Result<PathBuf, String>>>>,
    runtime_result: Arc<Mutex<Option<Result<(), String>>>>,
    progress: Arc<Mutex<Option<Progress>>>,
    runtime_log: Arc<Mutex<VecDeque<String>>>,
    error: Option<String>,
    installed_path: Option<PathBuf>,
    launch_after: bool,
    logo: egui::TextureHandle,
    ctx: egui::Context,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InstallerPage {
    Welcome,
    Options,
    Installing,
    Downloading,
    Done,
    Error,
}

pub fn run_installer(
    source_exe: PathBuf,
    initial_apk: Option<PathBuf>,
) -> anyhow::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([720.0, 600.0])
            .with_min_inner_size([620.0, 520.0])
            .with_title("TinyXDroid Setup")
            .with_icon(window_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "TinyXDroid Setup",
        options,
        Box::new(move |cc| {
            Ok(Box::new(InstallerApp::new(
                cc,
                source_exe,
                initial_apk,
            )))
        }),
    )
    .map_err(|err| anyhow::anyhow!("{err}"))
}

impl InstallerApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        source_exe: PathBuf,
        initial_apk: Option<PathBuf>,
    ) -> Self {
        Self::from_ctx(&cc.egui_ctx, source_exe, initial_apk)
    }

    fn from_ctx(
        ctx: &egui::Context,
        source_exe: PathBuf,
        initial_apk: Option<PathBuf>,
    ) -> Self {
        apply_theme(ctx);
        let logo = load_logo(ctx);
        Self {
            source_exe,
            initial_apk,
            paths: Paths::discover(),
            options: InstallOptions::default(),
            download_now: true,
            page: InstallerPage::Welcome,
            busy: false,
            result: Arc::new(Mutex::new(None)),
            runtime_result: Arc::new(Mutex::new(None)),
            progress: Arc::new(Mutex::new(None)),
            runtime_log: Arc::new(Mutex::new(VecDeque::new())),
            error: None,
            installed_path: None,
            launch_after: true,
            logo,
            ctx: ctx.clone(),
        }
    }

    fn start_install(&mut self, ctx: &egui::Context) {
        self.busy = true;
        self.page = InstallerPage::Installing;
        self.error = None;
        let source = self.source_exe.clone();
        let opts = self.options;
        let result = self.result.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = install::install(&source, opts).map_err(|e| format!("{e:#}"));
            *result.lock().unwrap() = Some(r);
            ctx.request_repaint();
        });
    }

    fn start_runtime_download(&mut self) {
        self.page = InstallerPage::Downloading;
        self.busy = true;
        self.error = None;
        {
            *self.progress.lock().unwrap() = None;
            self.runtime_log.lock().unwrap().clear();
        }
        let paths = self.paths.clone();
        let result = self.runtime_result.clone();
        let progress = self.progress.clone();
        let log = self.runtime_log.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let reporter = Reporter::new(move |ev| match ev {
                Event::Log(line) => {
                    let mut l = log.lock().unwrap();
                    while l.len() >= 80 {
                        l.pop_front();
                    }
                    l.push_back(line);
                }
                Event::Progress(p) => *progress.lock().unwrap() = p,
                Event::Engine(_) => {}
            });
            let r = actions::ensure_runtime_and_avd(&paths, &reporter)
                .map_err(|e| format!("{e:#}"));
            *result.lock().unwrap() = Some(r);
            ctx.request_repaint();
        });
    }

    fn poll_result(&mut self) {
        if !self.busy {
            return;
        }
        match self.page {
            InstallerPage::Installing => {
                let taken = self.result.lock().unwrap().take();
                if let Some(r) = taken {
                    match r {
                        Ok(path) => {
                            self.installed_path = Some(path);
                            if self.download_now && !self.paths.runtime_installed() {
                                self.start_runtime_download();
                            } else {
                                self.busy = false;
                                self.page = InstallerPage::Done;
                            }
                        }
                        Err(e) => {
                            self.busy = false;
                            self.error = Some(e);
                            self.page = InstallerPage::Error;
                        }
                    }
                }
            }
            InstallerPage::Downloading => {
                let taken = self.runtime_result.lock().unwrap().take();
                if let Some(r) = taken {
                    self.busy = false;
                    match r {
                        Ok(()) => self.page = InstallerPage::Done,
                        Err(e) => {
                            self.error = Some(e);
                            self.page = InstallerPage::Error;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn launch_and_close(&mut self, exe: &std::path::Path, ctx: &egui::Context) {
        if let Err(e) = spawn_tinyxdroid(exe, self.initial_apk.as_deref()) {
            self.error = Some(format!("Could not launch TinyXDroid: {e:#}"));
            self.page = InstallerPage::Error;
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn page_welcome(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let installed = install::is_installed();
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                show_logo(ui, &self.logo, 84.0);
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("Install TinyXDroid")
                            .size(24.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.label(muted(&format!(
                        "Version {} — no administrator rights required",
                        env!("CARGO_PKG_VERSION")
                    )));
                    ui.add_space(4.0);
                    ui.label(format!(
                        "Run Android apps (.apk) on {} using the official Android \
                         Emulator and Google APIs system image.",
                        platform_name()
                    ));
                });
            });
            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);
            for (title, desc) in [
                (
                    "Desktop & Start Menu shortcuts",
                    "Launch TinyXDroid from your Desktop or Start Menu.",
                ),
                (
                    ".apk file association",
                    "Open APK files from Explorer via Open with → TinyXDroid.",
                ),
                (
                    "Easy uninstall",
                    "Manage or remove TinyXDroid from Windows Settings → Apps.",
                ),
            ] {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(18.0, 22.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().circle_filled(rect.center(), 4.0, LIGHT_GREEN);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(title).strong().color(TEXT));
                        ui.label(muted(desc).size(12.0));
                    });
                });
            }
        });

        if installed {
            ui.add_space(10.0);
            let ver = install::installed_version().unwrap_or_else(|| "?".into());
            egui::Frame::new()
                .fill(egui::Color32::from_rgb(0x23, 0x38, 0x2B))
                .stroke(egui::Stroke::new(1.0_f32, GREEN))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "TinyXDroid v{ver} is already installed"
                            ))
                            .strong()
                            .color(LIGHT_GREEN),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if secondary_button(ui, "Open installed app", true) {
                                    let exe = install::install_exe();
                                    self.launch_and_close(&exe, ctx);
                                }
                            },
                        );
                    });
                    ui.label(muted(&format!(
                        "Installed at {}",
                        install::install_dir().display()
                    )));
                });
        }
    }

    fn page_options(&mut self, ui: &mut egui::Ui) {
        ui.label(
            egui::RichText::new("Choose installation options")
                .size(21.0)
                .strong()
                .color(TEXT),
        );
        ui.label(muted("Select what TinyXDroid should add to Windows."));
        ui.add_space(8.0);

        option_card(
            ui,
            &mut self.options.desktop_shortcut,
            "Desktop shortcut",
            "Adds TinyXDroid.lnk to your Desktop.",
        );
        option_card(
            ui,
            &mut self.options.start_menu_shortcut,
            "Start Menu shortcut",
            "Adds TinyXDroid to the Start Menu.",
        );
        option_card(
            ui,
            &mut self.options.file_association,
            ".apk file association",
            "Adds TinyXDroid to Open with for .apk files.",
        );

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new("Android runtime (~3 GB)").strong().color(TEXT));
            ui.add_space(2.0);
            ui.radio_value(
                &mut self.download_now,
                true,
                "Download runtime now during setup",
            );
            ui.radio_value(
                &mut self.download_now,
                false,
                "Download later, when TinyXDroid first runs",
            );
            ui.add_space(2.0);
            ui.label(muted(
                "The runtime (Platform-Tools, Emulator, and Android 17 system image) \
                 is downloaded from dl.google.com. About 12 GB of free disk space is \
                 needed after extraction.",
            ));
        });

        ui.add_space(4.0);
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(muted("Install location"));
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(install::install_dir().display().to_string())
                        .monospace()
                        .color(LIGHT_GREEN),
                );
            });
            ui.add_space(4.0);
            ui.label(muted(
                "An Uninstall entry is added to Settings → Apps and Control Panel.",
            ));
        });
    }

    fn page_installing(&mut self, ui: &mut egui::Ui) {
        ui.add_space(36.0);
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.add_space(24.0);
                ui.spinner();
                ui.add_space(14.0);
                ui.label(
                    egui::RichText::new("Installing TinyXDroid…")
                        .size(21.0)
                        .strong()
                        .color(LIGHT_GREEN),
                );
                ui.add_space(4.0);
                ui.label(muted(
                    "Copying application files, creating shortcuts, and registering \
                     the uninstaller.",
                ));
                ui.add_space(24.0);
            });
        });
    }

    fn page_downloading(&mut self, ui: &mut egui::Ui) {
        ui.add_space(36.0);
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.add_space(18.0);
                ui.spinner();
                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new("Downloading Android runtime…")
                        .size(21.0)
                        .strong()
                        .color(LIGHT_GREEN),
                );
                ui.add_space(4.0);
                ui.label(muted(
                    "Downloading Platform-Tools, Emulator, and the Android 17 system \
                     image. This can take a while (~3 GB). You can keep this window open.",
                ));
                ui.add_space(12.0);
                let progress = self.progress.lock().unwrap().clone();
                if let Some(p) = progress {
                    if p.total > 0 {
                        let frac = (p.done as f32 / p.total as f32).clamp(0.0, 1.0);
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .fill(PROGRESS_GREEN)
                                .animate(true)
                                .text(format!(
                                    "{} — {} / {} ({}%)",
                                    p.label,
                                    human_bytes(p.done),
                                    human_bytes(p.total),
                                    (frac * 100.0).round() as u32
                                )),
                        );
                    } else {
                        ui.add(
                            egui::ProgressBar::new(0.0)
                                .fill(PROGRESS_GREEN)
                                .animate(true)
                                .text(p.label),
                        );
                    }
                } else {
                    ui.add(
                        egui::ProgressBar::new(0.0)
                            .fill(PROGRESS_GREEN)
                            .animate(true)
                            .text("Preparing download..."),
                    );
                }
                let last_log = self.runtime_log.lock().unwrap().back().cloned();
                if let Some(line) = last_log {
                    ui.add_space(6.0);
                    ui.label(muted(&line).size(12.0));
                }
                ui.add_space(18.0);
            });
        });
    }

    fn page_done(&mut self, ui: &mut egui::Ui) {
        let dir = self
            .installed_path
            .as_deref()
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(install::install_dir);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(64.0, 64.0),
                    egui::Sense::hover(),
                );
                ui.painter().circle_filled(rect.center(), 30.0, LIGHT_GREEN);
                draw_check(ui.painter(), rect.center(), GREEN_TEXT, 2.2);
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("Installation complete")
                        .size(23.0)
                        .strong()
                        .color(TEXT),
                );
                ui.add_space(2.0);
                ui.label(muted(&format!(
                    "TinyXDroid v{} was installed successfully.",
                    env!("CARGO_PKG_VERSION")
                )));
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(dir.display().to_string())
                        .monospace()
                        .color(LIGHT_GREEN),
                );
            });
            ui.add_space(14.0);
            ui.separator();
            ui.add_space(8.0);
            let runtime_ready = self.paths.runtime_installed();
            let rows = [
                self.options.desktop_shortcut,
                self.options.start_menu_shortcut,
                self.options.file_association,
                true,
                runtime_ready,
            ];
            let labels = [
                "Desktop shortcut created",
                "Start Menu shortcut created",
                ".apk association registered",
                "Uninstall entry added to Settings → Apps",
                "Android runtime downloaded",
            ];
            for (enabled, label) in rows.into_iter().zip(labels) {
                if !enabled {
                    continue;
                }
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(20.0, 20.0),
                        egui::Sense::hover(),
                    );
                    draw_check(ui.painter(), rect.center(), LIGHT_GREEN, 1.0);
                    ui.label(label);
                });
            }
            if !runtime_ready {
                ui.add_space(4.0);
                ui.label(muted(
                    "The Android runtime will be downloaded the first time you open an \
                     APK or click Install runtime.",
                ));
            }
            ui.add_space(6.0);
            ui.checkbox(
                &mut self.launch_after,
                egui::RichText::new("Launch TinyXDroid now").strong(),
            );
        });
    }

    fn page_error(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new("Installation failed")
                    .size(21.0)
                    .strong()
                    .color(ERROR),
            );
            ui.add_space(6.0);
            ui.label(
                self.error
                    .as_deref()
                    .unwrap_or("An unexpected error occurred."),
            );
        });
    }

    /// Buttons pinned in the bottom panel, one set per wizard page.
    fn footer_buttons(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        match self.page {
            InstallerPage::Welcome => {
                let next_label = if install::is_installed() {
                    "Update / Reinstall"
                } else {
                    "Next"
                };
                if primary_button(ui, next_label, true) {
                    self.page = InstallerPage::Options;
                }
                if secondary_button(ui, "Cancel", true) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            InstallerPage::Options => {
                let label = if install::is_installed() {
                    "Update"
                } else {
                    "Install"
                };
                if primary_button(ui, label, !self.busy) {
                    self.start_install(ctx);
                }
                if secondary_button(ui, "Back", true) {
                    self.page = InstallerPage::Welcome;
                }
                if secondary_button(ui, "Cancel", true) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            InstallerPage::Done => {
                if primary_button(ui, "Finish", true) {
                    if self.launch_after {
                        let exe = self
                            .installed_path
                            .clone()
                            .unwrap_or_else(install::install_exe);
                        self.launch_and_close(&exe, ctx);
                    } else {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
            InstallerPage::Error => {
                if primary_button(ui, "Back", true) {
                    self.error = None;
                    self.page = InstallerPage::Options;
                }
                if secondary_button(ui, "Close", true) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            InstallerPage::Installing | InstallerPage::Downloading => {}
        }
    }
}

fn wizard_header(
    ui: &mut egui::Ui,
    logo: &egui::TextureHandle,
    subtitle: &str,
    current: usize,
) {
    ui.horizontal(|ui| {
        show_logo(ui, logo, 42.0);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("TinyXDroid")
                        .size(21.0)
                        .strong()
                        .color(TEXT),
                );
                ui.label(
                    egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .size(12.0)
                        .color(LIGHT_GREEN),
                );
            });
            ui.label(muted(subtitle).size(12.0));
        });
    });
    ui.add_space(12.0);
    step_indicator(ui, current);
    ui.add_space(10.0);
    ui.separator();
    ui.add_space(8.0);
}

fn step_indicator(ui: &mut egui::Ui, current: usize) {
    let steps = ["Welcome", "Options", "Install", "Finish"];
    ui.horizontal(|ui| {
        for (i, name) in steps.iter().enumerate() {
            let done = i < current;
            let active = i == current;
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
            let center = rect.center();
            let fill = if active || done { LIGHT_GREEN } else { GRAY_800 };
            let stroke = if active {
                egui::Stroke::new(2.0_f32, LIGHT_GREEN)
            } else {
                egui::Stroke::new(1.0_f32, GRAY_700)
            };
            ui.painter().circle(center, 12.0, fill, stroke);
            if done {
                draw_check(ui.painter(), center, GREEN_TEXT, 0.85);
            } else {
                ui.painter().text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    format!("{}", i + 1),
                    egui::FontId::proportional(13.0),
                    if active { GREEN_TEXT } else { MUTED },
                );
            }
            let color = if active {
                LIGHT_GREEN
            } else if done {
                TEXT
            } else {
                MUTED
            };
            ui.label(egui::RichText::new(*name).size(13.0).color(color));
            if i + 1 < steps.len() {
                ui.add_space(6.0);
                ui.label(egui::RichText::new("—").color(GRAY_700));
                ui.add_space(6.0);
            }
        }
    });
}

fn option_card(ui: &mut egui::Ui, value: &mut bool, title: &str, desc: &str) {
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.checkbox(value, egui::RichText::new(title).strong().color(TEXT));
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(26.0);
            ui.label(muted(desc).size(12.0));
        });
    });
}

fn footer(ui: &mut egui::Ui, buttons: impl FnOnce(&mut egui::Ui)) {
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            buttons(ui);
        });
        ui.add_space(10.0);
        ui.separator();
    });
}

impl eframe::App for InstallerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_result();
        if self.busy {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        self.draw_ui(ctx);
    }
}

impl InstallerApp {
    fn draw_ui(&mut self, ctx: &egui::Context) {
        let current = match self.page {
            InstallerPage::Welcome => 0,
            InstallerPage::Options => 1,
            InstallerPage::Installing | InstallerPage::Downloading | InstallerPage::Error => 2,
            InstallerPage::Done => 3,
        };
        let page = self.page;
        // Footer is a real bottom panel on the context, so it always stays
        // visible and the page body above it gets the remaining height and scrolls.
        if !matches!(page, InstallerPage::Installing | InstallerPage::Downloading) {
            let footer_frame = egui::Frame::new().fill(GRAY_900).inner_margin(egui::Margin {
                left: 22,
                right: 22,
                top: 8,
                bottom: 16,
            });
            egui::TopBottomPanel::bottom("installer_footer")
                .frame(footer_frame)
                .show_separator_line(false)
                .show(ctx, |ui| {
                    ui.separator();
                    ui.add_space(6.0);
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| self.footer_buttons(ui, ctx),
                    );
                });
        }
        let panel = egui::Frame::new()
            .fill(GRAY_900)
            .inner_margin(egui::Margin::same(22));
        egui::CentralPanel::default().frame(panel).show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    wizard_header(
                        ui,
                        &self.logo,
                        &format!("Android apps on {}", platform_name()),
                        current,
                    );
                    match self.page {
                        InstallerPage::Welcome => self.page_welcome(ui, ctx),
                        InstallerPage::Options => self.page_options(ui),
                        InstallerPage::Installing => self.page_installing(ui),
                        InstallerPage::Downloading => self.page_downloading(ui),
                        InstallerPage::Done => self.page_done(ui),
                        InstallerPage::Error => self.page_error(ui),
                    }
                });
        });
    }
}

// ---------------------------------------------------------------------------
// Uninstaller
// ---------------------------------------------------------------------------

struct UninstallerApp {
    paths: Paths,
    remove_runtime: bool,
    busy: bool,
    done: bool,
    result: Arc<Mutex<Option<Result<(), String>>>>,
    error: Option<String>,
    logo: egui::TextureHandle,
}

pub fn run_uninstaller(paths: Paths) -> anyhow::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([640.0, 480.0])
            .with_min_inner_size([560.0, 420.0])
            .with_title("Uninstall TinyXDroid")
            .with_icon(window_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "Uninstall TinyXDroid",
        options,
        Box::new(move |cc| {
            apply_theme(&cc.egui_ctx);
            let logo = load_logo(&cc.egui_ctx);
            Ok(Box::new(UninstallerApp {
                paths,
                remove_runtime: true,
                busy: false,
                done: false,
                result: Arc::new(Mutex::new(None)),
                error: None,
                logo,
            }))
        }),
    )
    .map_err(|err| anyhow::anyhow!("{err}"))
}

impl UninstallerApp {
    fn start_uninstall(&mut self, ctx: &egui::Context) {
        self.busy = true;
        self.error = None;
        let paths = self.paths.clone();
        let remove_runtime = self.remove_runtime;
        let result = self.result.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = install::uninstall(&paths, remove_runtime).map_err(|e| format!("{e:#}"));
            *result.lock().unwrap() = Some(r);
            ctx.request_repaint();
        });
    }

    fn poll_result(&mut self) {
        if !self.busy {
            return;
        }
        let taken = self.result.lock().unwrap().take();
        if let Some(r) = taken {
            self.busy = false;
            match r {
                Ok(()) => {
                    self.done = true;
                }
                Err(e) => self.error = Some(e),
            }
        }
    }
}

impl eframe::App for UninstallerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_result();
        if self.busy {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        let panel = egui::Frame::new()
            .fill(GRAY_900)
            .inner_margin(egui::Margin::same(22));
        egui::CentralPanel::default().frame(panel).show(ctx, |ui| {
            ui.horizontal(|ui| {
                show_logo(ui, &self.logo, 42.0);
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("Uninstall TinyXDroid")
                            .size(21.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.label(
                        muted(if cfg!(target_os = "macos") {
                            "Remove the app, .apk association, and optional runtime data."
                        } else {
                            "Remove the app, shortcuts, and registry entries."
                        })
                        .size(12.0),
                    );
                });
            });
            ui.add_space(12.0);
            ui.separator();
            ui.add_space(10.0);

            if self.done {
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.add_space(10.0);
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(58.0, 58.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().circle_filled(rect.center(), 27.0, LIGHT_GREEN);
                        draw_check(ui.painter(), rect.center(), GREEN_TEXT, 2.0);
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new("TinyXDroid was uninstalled")
                                .size(20.0)
                                .strong()
                                .color(TEXT),
                        );
                        ui.add_space(4.0);
                        ui.label(if cfg!(target_os = "macos") {
                            "The app bundle and .apk association have been removed."
                        } else {
                            "The app, shortcuts, .apk association, and Control Panel \
                             entry have been removed."
                        });
                        if self.remove_runtime {
                            ui.label("Android runtime and user data were also removed.");
                        }
                        ui.add_space(4.0);
                        ui.label(muted(
                            "Close this window to finish cleaning up the application folder.",
                        ));
                    });
                });
                footer(ui, |ui| {
                    if primary_button(ui, "Close", true) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                return;
            }

            if self.busy {
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.add_space(20.0);
                        ui.spinner();
                        ui.add_space(12.0);
                        ui.label(
                            egui::RichText::new("Removing TinyXDroid…")
                                .size(19.0)
                                .strong()
                                .color(LIGHT_GREEN),
                        );
                        ui.label(muted(
                            "Stopping the emulator/adb and deleting files...",
                        ));
                        ui.add_space(20.0);
                    });
                });
                return;
            }

            if let Some(err) = &self.error {
                egui::Frame::new()
                    .fill(DANGER_BG)
                    .stroke(egui::Stroke::new(1.0_f32, DANGER_BORDER))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.colored_label(ERROR, err);
                    });
                ui.add_space(8.0);
            }

            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label("The following will be removed:");
                ui.add_space(4.0);
                if cfg!(target_os = "macos") {
                    ui.label(format!(
                        "• Application bundle at {}",
                        install::install_dir().display()
                    ));
                    ui.label("• .apk file association");
                } else {
                    ui.label(format!(
                        "• Application files in {}",
                        install::install_dir().display()
                    ));
                    ui.label("• Desktop and Start Menu shortcuts");
                    ui.label("• .apk file association and registry entries");
                    ui.label("• Uninstall entry in Settings → Apps / Control Panel");
                }
            });
            ui.add_space(8.0);

            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.checkbox(
                    &mut self.remove_runtime,
                    egui::RichText::new(format!(
                        "Also remove Android runtime & user data ({}, ~10 GB)",
                        self.paths.root.display()
                    ))
                    .strong(),
                );
                if self.remove_runtime {
                    ui.label(muted(
                        "All apps installed inside the emulator and AVD settings will be lost.",
                    ));
                }
            });

            footer(ui, |ui| {
                if danger_button(ui, "Uninstall", true) {
                    self.start_uninstall(ctx);
                }
                if secondary_button(ui, "Cancel", true) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
    }
}

fn spawn_tinyxdroid(exe: &std::path::Path, apk: Option<&std::path::Path>) -> anyhow::Result<()> {
    use anyhow::Context;
    let mut cmd = crate::util::hidden_command(exe);
    if let Some(apk) = apk {
        cmd.arg(apk);
    }
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    cmd.spawn()
        .with_context(|| format!("could not start {}", exe.display()))?;
    Ok(())
}

#[cfg(test)]
mod installer_layout_tests {
    use super::*;

    fn collect_text(shape: &egui::Shape, out: &mut Vec<(String, egui::Pos2)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_owned(), t.pos)),
            egui::Shape::Vec(shapes) => {
                for s in shapes {
                    collect_text(s, out);
                }
            }
            _ => {}
        }
    }

    fn footer_labels_in_view(screen: egui::Vec2, page: InstallerPage) -> Vec<(String, egui::Pos2)> {
        let ctx = egui::Context::default();
        let mut app = InstallerApp::from_ctx(&ctx, PathBuf::new(), None);
        app.page = page;
        let mut texts = Vec::new();
        for _ in 0..3 {
            texts.clear();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), screen)),
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| app.draw_ui(ctx));
            for cs in &out.shapes {
                collect_text(&cs.shape, &mut texts);
            }
        }
        texts
    }

    #[test]
    fn options_buttons_are_inside_small_window() {
        for screen in [egui::vec2(720.0, 600.0), egui::vec2(620.0, 520.0)] {
            let texts = footer_labels_in_view(screen, InstallerPage::Options);
            for label in ["Install", "Back", "Cancel"] {
                let pos = texts
                    .iter()
                    .find(|(t, _)| t == label)
                    .map(|(_, p)| *p)
                    .unwrap_or_else(|| panic!("{label} missing at {screen:?}"));
                assert!(
                    pos.y > 0.0 && pos.y < screen.y - 10.0,
                    "{label} at y={} not inside 0..{} for {screen:?}",
                    pos.y,
                    screen.y
                );
            }
        }
    }

    #[test]
    fn options_body_scrolls_with_mouse_wheel() {
        for screen in [egui::vec2(720.0, 600.0), egui::vec2(620.0, 520.0)] {
            let ctx = egui::Context::default();
            let mut app = InstallerApp::from_ctx(&ctx, PathBuf::new(), None);
            app.page = InstallerPage::Options;
            let mut texts = Vec::new();
            for i in 0..16 {
                texts.clear();
                let mut events = vec![egui::Event::PointerMoved(egui::pos2(
                    screen.x * 0.5,
                    screen.y * 0.4,
                ))];
                if i >= 2 {
                    events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -120.0),
                        modifiers: egui::Modifiers::default(),
                    });
                }
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), screen)),
                    events,
                    ..Default::default()
                };
                let out = ctx.run(input, |ctx| app.draw_ui(ctx));
                for cs in &out.shapes {
                    collect_text(&cs.shape, &mut texts);
                }
            }
            let loc = texts
                .iter()
                .find(|(t, _)| t == "Install location")
                .map(|(_, p)| *p)
                .unwrap_or_else(|| {
                    panic!("options content did not scroll into view at {screen:?}")
                });
            assert!(
                loc.y > 0.0 && loc.y < screen.y,
                "Install location at y={} outside window at {screen:?}",
                loc.y
            );
            for label in ["Install", "Back", "Cancel"] {
                let pos = texts
                    .iter()
                    .find(|(t, _)| t == label)
                    .map(|(_, p)| *p)
                    .unwrap_or_else(|| panic!("{label} missing after scroll"));
                assert!(
                    pos.y > 0.0 && pos.y < screen.y - 10.0,
                    "{label} at y={} drifted after scroll at {screen:?}",
                    pos.y
                );
            }
        }
    }

    #[test]
    fn welcome_buttons_are_inside_small_window() {
        let screen = egui::vec2(620.0, 520.0);
        let texts = footer_labels_in_view(screen, InstallerPage::Welcome);
        for label in ["Next", "Cancel"] {
            let pos = texts
                .iter()
                .find(|(t, _)| t == label)
                .map(|(_, p)| *p)
                .unwrap_or_else(|| panic!("{label} missing"));
            assert!(pos.y > 0.0 && pos.y < screen.y - 10.0, "{label} at y={}", pos.y);
        }
    }
}
