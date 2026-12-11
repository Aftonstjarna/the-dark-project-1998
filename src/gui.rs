use crate::builder::{build_tdp_kpf, BuildConfig, BuildOptions};
use crate::detect::{
    detect_remaster_install, detect_tdp_install, inspect_remaster_dir, inspect_tdp_dir,
    RemasterInstallInfo, TdpInstallInfo,
};
use crate::ffmpeg::{download_ffmpeg, find_ffmpeg};
use eframe::egui;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

enum WorkerEvent {
    Progress(f32, String),
    FfmpegDownloaded(PathBuf),
    Done(String),
    Error(String),
}

struct SharedState {
    busy: bool,
    progress: f32,
    logs: Vec<String>,
    events: Vec<WorkerEvent>,
}

pub struct ConverterApp {
    tdp_path: String,
    remaster_path: String,
    ffmpeg_path: String,
    tdp_info: TdpInstallInfo,
    rem_info: RemasterInstallInfo,
    ffmpeg_found: Option<PathBuf>,
    options: BuildOptions,
    shared: Arc<Mutex<SharedState>>,
}

impl ConverterApp {
    pub fn new() -> Self {
        let tdp_path = detect_tdp_install()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let remaster_path = detect_remaster_install()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let ffmpeg_found = find_ffmpeg(None);
        let ffmpeg_path = ffmpeg_found
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();

        let tdp_info = inspect_tdp_dir(PathBuf::from(&tdp_path).as_path());
        let rem_info = inspect_remaster_dir(PathBuf::from(&remaster_path).as_path());

        Self {
            tdp_path,
            remaster_path,
            ffmpeg_path,
            tdp_info,
            rem_info,
            ffmpeg_found,
            options: BuildOptions::default(),
            shared: Arc::new(Mutex::new(SharedState {
                busy: false,
                progress: 0.0,
                logs: Vec::new(),
                events: Vec::new(),
            })),
        }
    }

    fn refresh_status(&mut self) {
        self.tdp_info = inspect_tdp_dir(PathBuf::from(self.tdp_path.trim()).as_path());
        self.rem_info = inspect_remaster_dir(PathBuf::from(self.remaster_path.trim()).as_path());
        let ff_ov = if self.ffmpeg_path.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(self.ffmpeg_path.trim()))
        };
        self.ffmpeg_found = find_ffmpeg(ff_ov.as_deref());
    }

    fn start_ffmpeg_download(&self, ctx: egui::Context) {
        let shared = Arc::clone(&self.shared);
        {
            let mut s = shared.lock().unwrap();
            s.busy = true;
            s.logs.push("Downloading ffmpeg...".into());
        }
        std::thread::spawn(move || {
            let res = download_ffmpeg(|msg| {
                let mut s = shared.lock().unwrap();
                s.events.push(WorkerEvent::Progress(0.05, msg.to_string()));
                ctx.request_repaint();
            });
            let mut s = shared.lock().unwrap();
            match res {
                Ok(p) => s.events.push(WorkerEvent::FfmpegDownloaded(p)),
                Err(e) => s.events.push(WorkerEvent::Error(e)),
            }
            ctx.request_repaint();
        });
    }

    fn start_install(&self, ctx: egui::Context) {
        let rem = PathBuf::from(self.remaster_path.trim());
        let cfg = BuildConfig {
            tdp_dir: PathBuf::from(self.tdp_path.trim()),
            remaster_dir: rem.clone(),
            output_kpf: rem.join("fms").join("thief_tdp.kpf"),
            ffmpeg_path: self.ffmpeg_found.clone(),
            options: self.options.clone(),
        };
        let shared = Arc::clone(&self.shared);
        {
            let mut s = shared.lock().unwrap();
            s.busy = true;
            s.progress = 0.0;
            s.logs.clear();
            s.logs.push("Starting conversion...".into());
        }
        std::thread::spawn(move || {
            let res = build_tdp_kpf(&cfg, |frac, msg| {
                let mut s = shared.lock().unwrap();
                s.events.push(WorkerEvent::Progress(frac, msg.to_string()));
                ctx.request_repaint();
            });
            let mut s = shared.lock().unwrap();
            match res {
                Ok(rep) => s.events.push(WorkerEvent::Done(format!(
                    "Conversion complete ({} files, {:.1} MB).",
                    rep.total_entries,
                    rep.total_bytes as f64 / (1024.0 * 1024.0)
                ))),
                Err(e) => s.events.push(WorkerEvent::Error(e)),
            }
            ctx.request_repaint();
        });
    }

    fn drain_worker_events(&mut self) -> bool {
        let mut need_refresh = false;
        let mut s = self.shared.lock().unwrap();
        let evs = std::mem::take(&mut s.events);
        for ev in evs {
            match ev {
                WorkerEvent::Progress(p, m) => {
                    s.progress = p;
                    s.logs.push(m);
                }
                WorkerEvent::FfmpegDownloaded(p) => {
                    self.ffmpeg_path = p.to_string_lossy().into_owned();
                    s.logs.push(format!("ffmpeg ready: {}", self.ffmpeg_path));
                    s.busy = false;
                    need_refresh = true;
                }
                WorkerEvent::Done(m) => {
                    s.progress = 1.0;
                    s.logs.push(m);
                    s.busy = false;
                }
                WorkerEvent::Error(e) => {
                    s.logs.push(format!("Error: {}", e));
                    s.busy = false;
                }
            }
        }
        need_refresh
    }

    fn path_picker_row(
        ui: &mut egui::Ui,
        label: &str,
        path: &mut String,
        valid: bool,
        status_text: &str,
        busy: bool,
    ) -> bool {
        ui.label(label);
        let mut changed = ui
            .add_enabled(!busy, egui::TextEdit::singleline(path).desired_width(410.0))
            .changed();
        if ui.add_enabled(!busy, egui::Button::new("Browse...")).clicked() {
            if let Some(p) = rfd::FileDialog::new().pick_folder() {
                *path = p.to_string_lossy().into_owned();
                changed = true;
            }
        }
        ui.end_row();

        ui.label("");
        if valid {
            ui.weak(status_text);
        } else if !status_text.is_empty() {
            ui.colored_label(egui::Color32::from_rgb(235, 110, 110), status_text);
        } else {
            ui.label("");
        }
        ui.label("");
        ui.end_row();
        changed
    }

    fn render_ffmpeg_row(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        ui.horizontal(|ui| {
            ui.label("Cutscene converter (ffmpeg):");
            match &self.ffmpeg_found {
                Some(p) => {
                    ui.weak(p.display().to_string());
                    if ui.add_enabled(!busy, egui::Button::new("Change...")).clicked() {
                        if let Some(picked) = rfd::FileDialog::new().pick_file() {
                            self.ffmpeg_path = picked.to_string_lossy().into_owned();
                            self.refresh_status();
                        }
                    }
                }
                None => {
                    if self.options.skip_movies {
                        ui.weak("Not found (cutscenes skipped)");
                    } else {
                        ui.colored_label(
                            egui::Color32::from_rgb(230, 175, 65),
                            "Not found (needed for cutscenes)",
                        );
                    }
                    if ui.add_enabled(!busy, egui::Button::new("Download")).clicked() {
                        self.start_ffmpeg_download(ctx.clone());
                    }
                    if ui.add_enabled(!busy, egui::Button::new("Browse...")).clicked() {
                        if let Some(picked) = rfd::FileDialog::new().pick_file() {
                            self.ffmpeg_path = picked.to_string_lossy().into_owned();
                            self.refresh_status();
                        }
                    }
                }
            }
        });
    }

    fn render_options_section(&mut self, ui: &mut egui::Ui, busy: bool) {
        egui::CollapsingHeader::new("Advanced options")
            .default_open(false)
            .show(ui, |ui| {
                let opts = &mut self.options;
                ui.add_enabled(
                    !busy,
                    egui::Checkbox::new(
                        &mut opts.include_tfix,
                        "Include GOG/TFix mission & gamesys patches",
                    ),
                );
                ui.add_enabled(
                    !busy,
                    egui::Checkbox::new(
                        &mut opts.all_movies,
                        "Convert all 20 original AVI cutscenes (default: 5 OG-distinct only)",
                    ),
                );
                ui.add_enabled(
                    !busy,
                    egui::Checkbox::new(
                        &mut opts.skip_movies,
                        "Skip cutscene and briefing video conversion",
                    ),
                );
                ui.add_enabled(
                    !busy,
                    egui::Checkbox::new(
                        &mut opts.unshadow_tier1,
                        "Unshadow Remaster fonts, UI strings & book layouts (Tier 1)",
                    ),
                );
                ui.add_enabled(
                    !busy,
                    egui::Checkbox::new(
                        &mut opts.unshadow_tier2,
                        "Unshadow Remaster HD models (Tier 2)",
                    ),
                );
                ui.add_enabled(
                    !busy,
                    egui::Checkbox::new(
                        &mut opts.clean_tier3,
                        "Strip authoring junk & exact duplicates (Tier 3)",
                    ),
                );
            });
    }
}

impl eframe::App for ConverterApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.drain_worker_events() {
            self.refresh_status();
        }

        let busy = self.shared.lock().unwrap().busy;

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Thief: The Dark Project (1998) for Thief Remastered");
            ui.weak("Packages the original 13-mission 1998 campaign into your Remastered fms/ folder.");
            ui.add_space(10.0);

            let mut need_refresh = false;
            egui::Grid::new("paths_grid")
                .num_columns(3)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    need_refresh |= Self::path_picker_row(
                        ui,
                        "Original Thief Folder:",
                        &mut self.tdp_path,
                        self.tdp_info.valid,
                        &self.tdp_info.status_text,
                        busy,
                    );
                    need_refresh |= Self::path_picker_row(
                        ui,
                        "Remastered Folder:",
                        &mut self.remaster_path,
                        self.rem_info.valid,
                        &self.rem_info.status_text,
                        busy,
                    );
                });
            if need_refresh {
                self.refresh_status();
            }

            ui.add_space(10.0);
            self.render_ffmpeg_row(ui, ctx, busy);

            ui.add_space(10.0);
            self.render_options_section(ui, busy);

            ui.add_space(12.0);
            let can_install = !busy
                && self.tdp_info.valid
                && self.rem_info.valid
                && (self.options.skip_movies || self.ffmpeg_found.is_some());

            ui.horizontal(|ui| {
                let button_label = if busy {
                    "Converting..."
                } else {
                    "Install Original TDP"
                };
                if ui
                    .add_enabled(can_install, egui::Button::new(button_label))
                    .clicked()
                {
                    self.start_install(ctx.clone());
                }
                if !can_install
                    && !busy
                    && self.tdp_info.valid
                    && self.rem_info.valid
                    && !self.options.skip_movies
                    && self.ffmpeg_found.is_none()
                {
                    ui.weak("Download or locate ffmpeg, or skip videos in Advanced options.");
                }
            });

            let s = self.shared.lock().unwrap();
            let show_progress = busy || s.progress > 0.0;
            let show_logs = busy || !s.logs.is_empty();
            if show_progress || show_logs {
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);
            }
            if show_progress {
                ui.add(egui::ProgressBar::new(s.progress).show_percentage());
                ui.add_space(4.0);
            }
            if show_logs {
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &s.logs {
                            ui.monospace(line);
                        }
                    });
            }
        });
    }
}

pub fn run_gui() -> Result<(), String> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([670.0, 440.0])
            .with_min_inner_size([560.0, 350.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Thief: The Dark Project (1998) Remastered Converter",
        opts,
        Box::new(|_cc| Ok(Box::new(ConverterApp::new()))),
    )
    .map_err(|e| format!("GUI error: {}", e))
}
