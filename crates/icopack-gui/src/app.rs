//! Main window: source, options, previews, plan, and progress.

use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use eframe::egui;
use egui_kit::theme::{SystemTheme, ThemeChoice, ThemePalette, ThemeRegistry};
use egui_kit::widgets::{
    Button, Checkbox, ComboItem, TextEdit, labeled_row, radio_value, select_combo, separator,
    spinner, text_edit_enter_committed,
};
use icopack_cli::cli::{Cli, ConvertOptions, ProgressMode};
use icopack_cli::profiles::{MacProfile, WinProfile};
use icopack_cli::run::{self, InputKind, OutputKind};
use icopack_core::format_bytes;
use icopack_core::progress::ProgressEvent;
use lucide_static_svg::Icon;

use crate::config::Config;
use crate::i18n::{I18n, Language};
use crate::preview::{self, PreviewTexture};
use crate::theme as theme_util;
use crate::worker::{self, EntryInfo, LoadJob, Loaded, LoadedSummary, PackEvent, PackJob};

const PREVIEW_MAX_SIDE: f32 = 420.0;

/// CLI arguments used to prefill the window.
#[derive(Default)]
pub struct Prefill {
    /// Initial source.
    pub source: Option<PathBuf>,
    /// Initial output.
    pub output: Option<PathBuf>,
    /// Shared conversion options.
    pub options: ConvertOptions,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum OptimizerChoice {
    Zopfli,
    Fast,
    Off,
}

impl OptimizerChoice {
    fn from_options(options: &ConvertOptions) -> Self {
        if options.zopfli {
            return Self::Zopfli;
        }
        if options.fast {
            return Self::Fast;
        }
        if options.no_optimize {
            return Self::Off;
        }
        return Self::Zopfli;
    }

    fn apply(self, options: &mut ConvertOptions) {
        options.zopfli = self == Self::Zopfli;
        options.fast = self == Self::Fast;
        options.no_optimize = self == Self::Off;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ThemeMode {
    System,
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FormatChoice {
    Ico,
    Icns,
    Png,
    Bundle,
    Extract,
    Repack,
    SinglePng,
}

impl FormatChoice {
    const fn key(self) -> &'static str {
        match self {
            Self::Ico => "ico",
            Self::Icns => "icns",
            Self::Png => "png",
            Self::Bundle => "bundle",
            Self::Extract => "extract",
            Self::Repack => "repack",
            Self::SinglePng => "single-png",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        return match key {
            "ico" => Some(Self::Ico),
            "icns" => Some(Self::Icns),
            "png" => Some(Self::Png),
            "bundle" => Some(Self::Bundle),
            "extract" => Some(Self::Extract),
            "repack" => Some(Self::Repack),
            "single-png" => Some(Self::SinglePng),
            _ => None,
        };
    }

    fn allowed(input: InputKind) -> &'static [Self] {
        return match input {
            InputKind::Svg => &[Self::Ico, Self::Icns, Self::Png, Self::Bundle],
            InputKind::Ico => &[Self::Extract, Self::Repack, Self::SinglePng],
            InputKind::Png | InputKind::Image => &[Self::Ico, Self::Png],
            InputKind::Dir => &[Self::Ico],
        };
    }

    fn i18n_key(self, input: InputKind) -> &'static str {
        return match (self, input) {
            (Self::Ico, InputKind::Svg) => "format.ico",
            (Self::Ico, InputKind::Png) => "format.png_to_ico",
            (Self::Ico, InputKind::Image) => "format.image_to_ico",
            (Self::Ico, InputKind::Dir) => "format.folder_to_ico",
            (Self::Icns, _) => "format.icns",
            (Self::Png, InputKind::Svg) => "format.png_single",
            (Self::Png, InputKind::Image) => "format.image_to_png",
            (Self::Png, _) => "format.png_reopt",
            (Self::Bundle, _) => "format.bundle",
            (Self::Extract, _) => "format.extract",
            (Self::Repack, _) => "format.repack",
            (Self::SinglePng, _) => "format.single_png",
            (Self::Ico, _) => "format.ico",
        };
    }

    const fn default_for(input: InputKind) -> Self {
        return match input {
            InputKind::Svg => Self::Ico,
            InputKind::Ico => Self::Extract,
            InputKind::Png | InputKind::Image | InputKind::Dir => Self::Ico,
        };
    }

    fn default_output(self, input_path: &Path, _input: InputKind) -> PathBuf {
        let stem = input_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| !stem.is_empty())
            .unwrap_or("icon");
        let parent = input_path.parent().unwrap_or_else(|| Path::new("."));
        return match self {
            Self::Ico => input_path.with_extension("ico"),
            Self::Icns => input_path.with_extension("icns"),
            Self::Png => input_path.with_extension("png"),
            Self::Bundle => parent.join(format!("{stem}-icons")),
            Self::Extract => parent.join(format!("{stem}-pngs")),
            Self::Repack => parent.join(format!("{stem}-repacked.ico")),
            Self::SinglePng => parent.join(format!("{stem}.png")),
        };
    }

    fn from_output(input: InputKind, path: &Path) -> Option<Self> {
        if path.is_dir() || path.extension().is_none() {
            return match input {
                InputKind::Svg => Some(Self::Bundle),
                InputKind::Ico => Some(Self::Extract),
                InputKind::Png | InputKind::Image | InputKind::Dir => None,
            };
        }
        return match (input, path.extension().and_then(|ext| ext.to_str())) {
            (InputKind::Svg, Some("ico")) => Some(Self::Ico),
            (InputKind::Svg, Some("icns")) => Some(Self::Icns),
            (InputKind::Svg, Some("png")) => Some(Self::Png),
            (InputKind::Ico, Some("ico")) => Some(Self::Repack),
            (InputKind::Ico, Some("png")) => Some(Self::SinglePng),
            (InputKind::Png | InputKind::Image, Some("ico")) => Some(Self::Ico),
            (InputKind::Png | InputKind::Image, Some("png")) => Some(Self::Png),
            _ => None,
        };
    }

    const fn primary_key(self, input: InputKind) -> &'static str {
        return match (self, input) {
            (Self::Png, InputKind::Png) => "button.optimize_png",
            (Self::Ico, _) => "button.pack_ico",
            (Self::Icns, _) => "button.pack_icns",
            (Self::Png, _) => "button.render_png",
            (Self::Bundle, _) => "button.pack_bundle",
            (Self::Extract, _) => "button.extract_pngs",
            (Self::Repack, _) => "button.repack_ico",
            (Self::SinglePng, _) => "button.extract_png",
        };
    }
}

struct ProgressView {
    event: ProgressEvent,
    last_time: Instant,
    last_done: u32,
    speed: f32,
}

impl ProgressView {
    fn new(event: ProgressEvent) -> Self {
        return Self {
            event,
            last_time: Instant::now(),
            last_done: 0,
            speed: 0.0,
        };
    }

    fn update(&mut self, event: ProgressEvent) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_time).as_secs_f32();
        if event.stage == self.event.stage && elapsed > 0.05 && event.done >= self.last_done {
            let delta = (event.done - self.last_done) as f32;
            self.speed = delta / elapsed;
            self.last_done = event.done;
            self.last_time = now;
        } else if event.stage != self.event.stage {
            self.speed = 0.0;
            self.last_done = 0;
            self.last_time = now;
        }
        self.event = event;
    }
}

pub struct App {
    ctx: egui::Context,
    config: Config,
    i18n: I18n,
    themes: ThemeRegistry,
    theme_choice: ThemeChoice,
    theme_family: String,
    system_theme: SystemTheme,
    palette: ThemePalette,
    app_icon: Option<egui::TextureHandle>,
    source: String,
    output: String,
    options: ConvertOptions,
    optimizer: OptimizerChoice,
    custom_sizes: String,
    sizes_error: Option<String>,
    input_kind: Option<InputKind>,
    format: FormatChoice,
    loaded: Option<Loaded>,
    previews: Vec<PreviewTexture>,
    selected_preview: usize,
    checkerboard: bool,
    load_job: Option<LoadJob>,
    pack_job: Option<PackJob>,
    progress: Option<ProgressView>,
    status: String,
    error: Option<String>,
    warnings: Vec<String>,
    report: Vec<String>,
    generation: u64,
    drop_hover: bool,
    last_window_position: Option<[f32; 2]>,
    window_position_dirty: bool,
    window_position_changed_at: Instant,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    x11_window: Option<u32>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    x11_frame_top: Option<i32>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, prefill: Prefill) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        crate::fonts::install(&cc.egui_ctx);

        let config = Config::load();
        let language = config.language().unwrap_or_else(Language::detect);
        let i18n = I18n::new(language);
        let themes = ThemeRegistry::default();
        let theme_choice = config.theme_choice();
        let system = SystemTheme::detect(&cc.egui_ctx);
        let theme_family = match &theme_choice {
            ThemeChoice::Theme(id) if themes.contains(id) => id.clone(),
            _ => config
                .theme_family
                .clone()
                .filter(|id| themes.contains(id))
                .unwrap_or_else(|| "fusion-light".to_owned()),
        };
        let initial_id = match &theme_choice {
            ThemeChoice::System => themes
                .entry_for_system(&theme_family, system)
                .id()
                .to_owned(),
            ThemeChoice::Theme(id) if themes.contains(id) => id.clone(),
            ThemeChoice::Theme(_) => "fusion-light".to_owned(),
        };
        let entry = themes
            .get(&initial_id)
            .or_else(|| themes.get("fusion-light"))
            .cloned()
            .expect("fusion-light is always registered");
        let palette = theme_util::apply_entry(&cc.egui_ctx, &entry);
        let app_icon = crate::app_icon_texture(&cc.egui_ctx);

        let mut options = ConvertOptions::default();
        config.apply_to_options(&mut options);
        merge_options(&mut options, &prefill.options);
        let optimizer = OptimizerChoice::from_options(&options);
        let custom_sizes = format_sizes(options.sizes.as_deref());

        let source = prefill
            .source
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let output = prefill
            .output
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();

        let mut app = Self {
            ctx: cc.egui_ctx.clone(),
            config,
            i18n,
            themes,
            theme_choice,
            theme_family,
            system_theme: system,
            palette,
            app_icon,
            source,
            output,
            options,
            optimizer,
            custom_sizes,
            sizes_error: None,
            input_kind: None,
            format: FormatChoice::Ico,
            loaded: None,
            previews: Vec::new(),
            selected_preview: 0,
            checkerboard: true,
            load_job: None,
            pack_job: None,
            progress: None,
            status: i18n.t("status.open_source").to_owned(),
            error: None,
            warnings: Vec::new(),
            report: Vec::new(),
            generation: 0,
            drop_hover: false,
            last_window_position: None,
            window_position_dirty: false,
            window_position_changed_at: Instant::now(),
            x11_window: {
                #[cfg(target_os = "linux")]
                {
                    x11_window(cc)
                }
                #[cfg(not(target_os = "linux"))]
                {
                    None
                }
            },
            x11_frame_top: None,
        };
        app.config.theme = Some(app.theme_choice.config_value().to_owned());
        app.config.theme_family = Some(app.theme_family.clone());
        app.config.language = Some(app.i18n.lang().code().to_owned());
        app.config.capture_options(&app.options);
        let _ = app.config.save();
        if !app.source.trim().is_empty() {
            app.start_load();
        }
        return app;
    }

    fn track_window_position(&mut self) {
        #[cfg(target_os = "linux")]
        {
            if self.x11_frame_top.is_none()
                && let Some(window) = self.x11_window
            {
                self.x11_frame_top = x11_frame_top(window);
                if self.x11_frame_top.is_some() {
                    self.ctx.request_repaint();
                }
            }
            // Do not persist an uncompensated position while the WM has not
            // published _NET_FRAME_EXTENTS yet.
            if self.x11_frame_top.is_none() {
                self.ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
        }

        let position = self.ctx.input(|input| {
            #[cfg(target_os = "macos")]
            {
                let rect = input.viewport().inner_rect?;
                return Some([rect.min.x, rect.min.y]);
            }
            #[cfg(not(target_os = "macos"))]
            {
                let rect = input.viewport().outer_rect?;
                let top = if cfg!(target_os = "linux") {
                    self.x11_frame_top.unwrap_or(0) as f32 / input.pixels_per_point()
                } else {
                    0.0
                };
                Some([rect.min.x, rect.min.y - top])
            }
        });
        let Some(position) = position else {
            return;
        };
        let position = [position[0].round(), position[1].round()];
        if self.last_window_position != Some(position) {
            self.last_window_position = Some(position);
            self.config.window_position = Some(position);
            self.window_position_dirty = true;
            self.window_position_changed_at = Instant::now();
            self.ctx.request_repaint_after(Duration::from_millis(500));
        } else if self.window_position_dirty
            && (self.window_position_changed_at.elapsed() >= Duration::from_millis(500)
                || self
                    .ctx
                    .input(|input| input.viewport().focused == Some(false)))
        {
            self.save_config();
            self.window_position_dirty = false;
        }
    }

    fn save_config(&mut self) {
        self.config.theme = Some(self.theme_choice.config_value().to_owned());
        self.config.theme_family = Some(self.theme_family.clone());
        self.config.language = Some(self.i18n.lang().code().to_owned());
        self.config.capture_options(&self.options);
        let _ = self.config.save();
    }

    fn resolved_theme_id(&self) -> String {
        return match &self.theme_choice {
            ThemeChoice::System => self
                .themes
                .entry_for_system(&self.theme_family, self.system_theme)
                .id()
                .to_owned(),
            ThemeChoice::Theme(id) => id.clone(),
        };
    }

    fn theme_mode(&self) -> ThemeMode {
        let ThemeChoice::Theme(id) = &self.theme_choice else {
            return ThemeMode::System;
        };
        return self
            .themes
            .get(id)
            .map(|entry| {
                if entry.palette().dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                }
            })
            .unwrap_or(ThemeMode::Light);
    }

    fn set_theme(&mut self, choice: ThemeChoice) {
        let system = SystemTheme::detect(&self.ctx);
        let (target_id, entry) = match &choice {
            ThemeChoice::System => {
                let entry = self
                    .themes
                    .entry_for_system(&self.theme_family, system)
                    .clone();
                (entry.id().to_owned(), entry)
            }
            ThemeChoice::Theme(id) => {
                let Some(entry) = self.themes.get(id).cloned() else {
                    return;
                };
                (id.clone(), entry)
            }
        };
        if let ThemeChoice::Theme(_) = &choice {
            self.theme_family = target_id;
        }
        self.theme_choice = choice;
        self.system_theme = system;
        self.palette = theme_util::apply_entry(&self.ctx, &entry);
        self.save_config();
    }

    fn sync_system_theme(&mut self) {
        if self.theme_choice != ThemeChoice::System {
            return;
        }
        let system = SystemTheme::detect(&self.ctx);
        if system == self.system_theme {
            return;
        }
        self.system_theme = system;
        let entry = self
            .themes
            .entry_for_system(&self.theme_family, system)
            .clone();
        self.palette = theme_util::apply_entry(&self.ctx, &entry);
    }

    fn set_language(&mut self, language: Language) {
        const STATUS_KEYS: &[&str] = &[
            "status.open_source",
            "status.reading",
            "status.packing",
            "status.cancelling",
            "status.done",
            "status.failed",
            "status.cancelled",
            "status.could_not_read",
        ];
        let status_key = STATUS_KEYS
            .iter()
            .copied()
            .find(|key| self.status == self.i18n.t(key));
        let old_summary = self
            .loaded
            .as_ref()
            .map(|loaded| loaded_summary(&self.i18n, loaded));
        let summary_is_status = old_summary.as_ref() == Some(&self.status);

        self.i18n.set_lang(language);
        if let Some(key) = status_key {
            self.status = self.i18n.t(key).to_owned();
        } else if summary_is_status && let Some(loaded) = &self.loaded {
            self.status = loaded_summary(&self.i18n, loaded);
        }
        self.save_config();
    }

    fn reset_options(&mut self) {
        self.options = ConvertOptions::default();
        self.optimizer = OptimizerChoice::from_options(&self.options);
        self.custom_sizes.clear();
        self.sizes_error = None;
        self.save_config();
    }

    fn start_load(&mut self) {
        let source = self.source.trim().to_owned();
        if source.is_empty() {
            self.error = Some(self.i18n.t("error.no_source").to_owned());
            return;
        }
        let path = PathBuf::from(&source);
        let kind = match run::detect_input(&path) {
            Ok(kind) => kind,
            Err(error) => {
                self.error = Some(format!("{error:#}"));
                self.status = self.i18n.t("status.could_not_read").to_owned();
                return;
            }
        };
        self.input_kind = Some(kind);
        if self.output.trim().is_empty() {
            self.format = FormatChoice::default_for(kind);
            self.output = FormatChoice::default_output(self.format, &path, kind)
                .display()
                .to_string();
        } else if let Some(format) = FormatChoice::from_output(kind, Path::new(self.output.trim()))
        {
            self.format = format;
        }
        self.loaded = None;
        self.previews.clear();
        self.selected_preview = 0;
        self.error = None;
        self.warnings.clear();
        self.report.clear();
        self.progress = None;
        self.status = self.i18n.t("status.reading").to_owned();
        self.load_job = Some(worker::start_load(path));
        self.ctx.request_repaint();
    }

    fn poll_load(&mut self) {
        let message = match self.load_job.as_ref().map(|job| job.rx.try_recv()) {
            None => return,
            Some(Ok(result)) => Some(Ok(result)),
            Some(Err(TryRecvError::Empty)) => return,
            Some(Err(TryRecvError::Disconnected)) => {
                Some(Err("The loader stopped unexpectedly.".to_owned()))
            }
        };
        self.load_job = None;
        match message {
            Some(Ok(worker::LoadResult::Loaded(loaded))) => {
                self.generation += 1;
                let generation = self.generation;
                self.previews = loaded
                    .previews
                    .iter()
                    .enumerate()
                    .map(|(index, preview)| {
                        preview::build_texture(
                            &self.ctx,
                            format!("icopack-{generation}-{index}-{}", preview.size),
                            &preview.image,
                        )
                    })
                    .collect();
                self.selected_preview = self.previews.len().saturating_sub(1);
                self.input_kind = Some(loaded.kind);
                self.warnings = loaded.warnings.clone();
                self.status = loaded_summary(&self.i18n, &loaded);
                if self.output.trim().is_empty() {
                    self.output = loaded.suggested_output.display().to_string();
                }
                self.format = FormatChoice::from_output(loaded.kind, Path::new(self.output.trim()))
                    .unwrap_or_else(|| FormatChoice::default_for(loaded.kind));
                self.loaded = Some(loaded);
                self.error = None;
                self.save_config();
            }
            Some(Ok(worker::LoadResult::Error(error))) => {
                self.error = Some(error);
                self.status = self.i18n.t("status.could_not_read").to_owned();
            }
            Some(Err(error)) => {
                self.error = Some(error);
                self.status = self.i18n.t("status.could_not_read").to_owned();
            }
            None => {}
        }
        self.ctx.request_repaint();
    }

    fn poll_pack(&mut self) {
        loop {
            let event = match self.pack_job.as_ref().map(|job| job.rx.try_recv()) {
                None => return,
                Some(Ok(event)) => event,
                Some(Err(TryRecvError::Empty)) => return,
                Some(Err(TryRecvError::Disconnected)) => {
                    self.pack_job = None;
                    self.progress = None;
                    self.error = Some("The pack worker stopped unexpectedly.".to_owned());
                    self.status = self.i18n.t("status.failed").to_owned();
                    return;
                }
            };
            match event {
                PackEvent::Progress(event) => {
                    if let Some(progress) = self.progress.as_mut() {
                        progress.update(event);
                    } else {
                        self.progress = Some(ProgressView::new(event));
                    }
                    self.ctx.request_repaint();
                }
                PackEvent::Warning(warning) => {
                    self.warnings.push(warning);
                }
                PackEvent::Finished(result) => {
                    self.pack_job = None;
                    self.progress = None;
                    match result {
                        Ok(report) => {
                            self.report = report.lines;
                            self.warnings.extend(report.warnings);
                            self.status = self.i18n.t("status.done").to_owned();
                            self.save_config();
                        }
                        Err(error) if error.contains("cancelled") => {
                            self.status = self.i18n.t("status.cancelled").to_owned();
                        }
                        Err(error) => {
                            self.error = Some(error);
                            self.status = self.i18n.t("status.failed").to_owned();
                        }
                    }
                    self.ctx.request_repaint();
                    return;
                }
            }
        }
    }

    fn handle_drop(&mut self) {
        self.drop_hover = self.ctx.input(|input| !input.raw.hovered_files.is_empty());
        let dropped = self.ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .next()
        });
        if let Some(path) = dropped {
            self.source = path.display().to_string();
            self.output.clear();
            self.start_load();
        }
    }

    fn picker_directory(&self) -> Option<PathBuf> {
        let path = PathBuf::from(self.config.last_picker_dir.as_deref()?);
        return path.is_dir().then_some(path);
    }

    fn remember_picker_path(&mut self, path: &Path) {
        let dir = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        self.config.last_picker_dir = Some(dir.display().to_string());
        self.save_config();
    }

    fn open_dialog(&mut self) {
        let mut dialog =
            rfd::FileDialog::new().add_filter("Icons and images", &["svg", "svgz", "ico", "png"]);
        if let Some(dir) = self.picker_directory() {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.source = path.display().to_string();
            self.output.clear();
            self.remember_picker_path(&path);
            self.start_load();
        }
    }

    fn open_folder_dialog(&mut self) {
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = self.picker_directory() {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_folder() {
            self.source = path.display().to_string();
            self.output.clear();
            self.remember_picker_path(&path);
            self.start_load();
        }
    }

    fn browse_output(&mut self) {
        let kind = self.output_kind().unwrap_or(OutputKind::Ico);
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = self.picker_directory() {
            dialog = dialog.set_directory(dir);
        }
        let picked = if matches!(kind, OutputKind::Dir) {
            dialog.pick_folder()
        } else {
            dialog
                .set_file_name(
                    Path::new(self.output.trim())
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("icopack-output"),
                )
                .save_file()
        };
        if let Some(path) = picked {
            self.output = path.display().to_string();
            self.remember_picker_path(&path);
        }
    }

    fn set_format(&mut self, format: FormatChoice) {
        self.format = format;
        if let Some(kind) = self.input_kind {
            let source = self.source.trim();
            if !source.is_empty() {
                self.output = format
                    .default_output(Path::new(source), kind)
                    .display()
                    .to_string();
            }
        }
    }

    fn output_kind(&self) -> Result<OutputKind, String> {
        let output = self.output.trim();
        if output.is_empty() {
            return Err(self.i18n.t("error.no_output").to_owned());
        }
        return run::classify_output(Path::new(output)).map_err(|error| format!("{error:#}"));
    }

    fn parse_custom_sizes(&mut self) {
        match parse_sizes(&self.custom_sizes) {
            Ok(sizes) => {
                self.options.sizes = sizes;
                self.sizes_error = None;
                self.save_config();
            }
            Err(error) => {
                self.sizes_error = Some(error);
            }
        }
    }

    fn selected_sizes(&self) -> Result<Vec<u32>, String> {
        if self.sizes_error.is_some() {
            return Err(self.sizes_error.clone().unwrap_or_default());
        }
        let Some(input) = self.input_kind else {
            return Ok(Vec::new());
        };
        if input != InputKind::Svg {
            return Ok(self
                .loaded
                .as_ref()
                .map(|loaded| loaded.entries.iter().map(|entry| entry.width).collect())
                .unwrap_or_default());
        }
        let kind = self.output_kind()?;
        return match kind {
            OutputKind::Ico | OutputKind::Dir => self
                .options
                .ico_sizes()
                .map_err(|error| format!("{error:#}")),
            OutputKind::Icns => self
                .options
                .icns_sizes()
                .map_err(|error| format!("{error:#}")),
            OutputKind::Png => Ok(self
                .options
                .size
                .map(|size| vec![size])
                .unwrap_or_else(|| vec![1024])),
        };
    }

    fn plan(&self) -> Result<Vec<String>, String> {
        let input = self
            .input_kind
            .ok_or_else(|| self.i18n.t("error.open_source").to_owned())?;
        let output = self.output.trim();
        if output.is_empty() {
            return Err(self.i18n.t("error.no_output").to_owned());
        }
        let kind = self.output_kind()?;
        let mut lines = Vec::new();
        match (input, kind) {
            (InputKind::Svg, OutputKind::Ico) => {
                let sizes = self
                    .options
                    .ico_sizes()
                    .map_err(|error| format!("{error:#}"))?;
                lines.push(format!("{output} · {} entries", sizes.len()));
                lines.push(format!(
                    "{}: {}",
                    self.i18n.t("plan.sizes"),
                    join_sizes(&sizes)
                ));
            }
            (InputKind::Svg, OutputKind::Icns) => {
                let sizes = self
                    .options
                    .icns_sizes()
                    .map_err(|error| format!("{error:#}"))?;
                lines.push(format!("{output} · {} sizes", sizes.len()));
                lines.push(format!(
                    "{}: {}",
                    self.i18n.t("plan.sizes"),
                    join_sizes(&sizes)
                ));
            }
            (InputKind::Svg, OutputKind::Png) => {
                let size = self.options.size.unwrap_or(1024);
                if size == 0 {
                    return Err(self.i18n.t("error.png_size").to_owned());
                }
                lines.push(format!("{output} · {size}x{size}"));
            }
            (InputKind::Svg, OutputKind::Dir) => {
                let ico = self
                    .options
                    .ico_sizes()
                    .map_err(|error| format!("{error:#}"))?;
                let icns = self
                    .options
                    .bundle_icns_sizes()
                    .map_err(|error| format!("{error:#}"))?;
                let mut pngs = ico.clone();
                pngs.extend_from_slice(icopack_core::BUNDLE_PNG_SIZES);
                pngs.extend_from_slice(&icns);
                pngs.sort_unstable();
                pngs.dedup();
                lines.push(format!("{output}/icon.ico · {} entries", ico.len()));
                lines.push(format!("{output}/icon.icns · {} sizes", icns.len()));
                lines.push(format!("{output}/icon-<size>.png · {} files", pngs.len()));
                lines.push(format!(
                    "{}: {}",
                    self.i18n.t("plan.png_sizes"),
                    join_sizes(&pngs)
                ));
            }
            (InputKind::Ico, OutputKind::Dir) => {
                let entries = self
                    .loaded
                    .as_ref()
                    .map(|loaded| loaded.entries.len())
                    .unwrap_or(0);
                lines.push(format!("{output}/ · {entries} PNGs"));
                lines.push(self.i18n.t("plan.names").to_owned());
            }
            (InputKind::Ico, OutputKind::Ico) => {
                let entries = self
                    .loaded
                    .as_ref()
                    .map(|loaded| loaded.entries.len())
                    .unwrap_or(0);
                lines.push(format!("{output} · repack {entries} entries"));
            }
            (InputKind::Ico, OutputKind::Png) => {
                let count = self
                    .loaded
                    .as_ref()
                    .map(|loaded| loaded.entries.len())
                    .unwrap_or(0);
                if count != 1 {
                    return Err(self
                        .i18n
                        .t("error.ico_multi")
                        .replace("{count}", &count.to_string()));
                }
                lines.push(format!("{output} · single entry"));
            }
            (InputKind::Png, OutputKind::Ico) => {
                lines.push(format!("{output} · 1 entry from the PNG size"));
            }
            (InputKind::Png, OutputKind::Png) => {
                lines.push(format!("{output} · re-optimize PNG"));
            }
            (InputKind::Image, OutputKind::Ico) => {
                lines.push(format!("{output} · 1 entry from the image size"));
            }
            (InputKind::Image, OutputKind::Png) => {
                lines.push(format!("{output} · convert image to PNG"));
            }
            (InputKind::Dir, OutputKind::Ico) => {
                let entries = self
                    .loaded
                    .as_ref()
                    .map(|loaded| loaded.entries.len())
                    .unwrap_or(0);
                lines.push(format!("{output} · pack {entries} entries"));
                lines.push(self.i18n.t("plan.pixels").to_owned());
            }
            _ => {
                return Err(self
                    .i18n
                    .t("error.cannot_convert")
                    .replace("{input}", input.label())
                    .replace("{output}", kind.label()));
            }
        }
        return Ok(lines);
    }

    fn effective_options(&self) -> ConvertOptions {
        let mut options = self.options.clone();
        let kind = self.output_kind().ok();
        if !matches!(self.input_kind, Some(InputKind::Svg)) {
            options.sizes = None;
            options.win_profile = None;
            options.mac_profile = None;
            options.size = None;
        }
        if matches!(kind, Some(OutputKind::Png)) {
            options.sizes = None;
            options.win_profile = None;
            options.mac_profile = None;
        } else {
            options.size = None;
        }
        if !matches!(kind, Some(OutputKind::Png)) && !matches!(kind, Some(OutputKind::Dir)) {
            if !matches!(kind, Some(OutputKind::Ico)) {
                options.win_profile = None;
            }
            if !matches!(kind, Some(OutputKind::Icns)) {
                options.mac_profile = None;
            }
        }
        return options;
    }

    fn cli_command(&self) -> String {
        let options = self.effective_options();
        let mut parts = vec!["icopack".to_owned()];
        parts.push(shell_quote(self.source.trim()));
        if !self.output.trim().is_empty() {
            parts.push(shell_quote(self.output.trim()));
        }
        if let Some(sizes) = &options.sizes {
            parts.push("--sizes".to_owned());
            parts.push(join_sizes(sizes));
        }
        if let Some(profile) = options.win_profile {
            parts.push("--win-profile".to_owned());
            parts.push(profile.config_value().to_owned());
        }
        if let Some(profile) = options.mac_profile {
            parts.push("--mac-profile".to_owned());
            parts.push(profile.config_value().to_owned());
        }
        if options.zopfli {
            parts.push("--zopfli".to_owned());
        } else if options.fast {
            parts.push("--fast".to_owned());
        } else if options.no_optimize {
            parts.push("--no-optimize".to_owned());
        }
        if let Some(size) = options.size {
            parts.push("--size".to_owned());
            parts.push(size.to_string());
        }
        return parts.join(" ");
    }

    fn primary_label(&self) -> String {
        let Some(input) = self.input_kind else {
            return self.i18n.t("button.pack_ico").to_owned();
        };
        let format =
            FormatChoice::from_output(input, Path::new(self.output.trim())).unwrap_or(self.format);
        return self.i18n.t(format.primary_key(input)).to_owned();
    }

    fn can_start(&self) -> bool {
        return self.load_job.is_none()
            && self.pack_job.is_none()
            && self.input_kind.is_some()
            && !self.source.trim().is_empty()
            && !self.output.trim().is_empty()
            && self.sizes_error.is_none()
            && self.plan().is_ok();
    }

    fn start_pack(&mut self) {
        if !self.can_start() {
            return;
        }
        let cli = Cli {
            input: PathBuf::from(self.source.trim()),
            output: Some(PathBuf::from(self.output.trim())),
            options: self.effective_options(),
            progress: ProgressMode::Never,
        };
        self.pack_job = Some(worker::start_pack(cli, self.ctx.clone()));
        self.progress = None;
        self.report.clear();
        self.error = None;
        self.warnings.clear();
        self.status = self.i18n.t("status.packing").to_owned();
        self.ctx.request_repaint();
    }

    fn cancel_pack(&mut self) {
        if let Some(job) = &self.pack_job {
            job.cancel.cancel();
            self.status = self.i18n.t("status.cancelling").to_owned();
        }
    }

    fn render_header(&mut self, ui: &mut egui::Ui) {
        let i18n = self.i18n;
        let muted_color = self.palette.muted_text(self.palette.panel);
        ui.horizontal(|ui| {
            if let Some(icon) = &self.app_icon {
                ui.add(egui::Image::new((icon.id(), egui::vec2(32.0, 32.0))));
            }
            ui.heading("icopack");
            ui.label(egui::RichText::new("1.0.0").color(muted_color));
            ui.add_space(8.0);
            ui.add_sized(
                [240.0, 20.0],
                egui::Label::new(egui::RichText::new(i18n.t("app.tagline")).color(muted_color))
                    .truncate(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Keep controls off the right edge.
                ui.add_space(12.0);

                let current_language = self.i18n.lang().code();
                let languages: Vec<ComboItem> = Language::ALL
                    .iter()
                    .map(|language| ComboItem::item(language.code(), language.label()))
                    .collect();
                if let Some(value) =
                    select_combo(ui, "language", current_language, &languages, 150.0, true)
                    && let Some(language) = Language::from_config(&value)
                    && language != self.i18n.lang()
                {
                    self.set_language(language);
                }

                let current_theme = self.resolved_theme_id();
                let mut themes = Vec::new();
                {
                    let sections = self.themes.sections();
                    for entry in &sections.fixed {
                        themes.push(ComboItem::item(entry.id(), entry.label()));
                    }
                    themes.push(ComboItem::header(i18n.t("theme.dark_group")));
                    for entry in &sections.dark {
                        themes.push(ComboItem::item(entry.id(), entry.label()));
                    }
                    themes.push(ComboItem::header(i18n.t("theme.light_group")));
                    for entry in &sections.light {
                        themes.push(ComboItem::item(entry.id(), entry.label()));
                    }
                }
                if let Some(value) = select_combo(ui, "theme", &current_theme, &themes, 180.0, true)
                {
                    let choice = ThemeChoice::from_config(&value);
                    let system = SystemTheme::detect(&self.ctx);
                    let valid = choice.resolve(&self.themes, system).is_some();
                    if valid && choice != self.theme_choice {
                        self.set_theme(choice);
                    }
                }

                let mode = self.theme_mode();
                let (glyph, label) = match mode {
                    ThemeMode::System => (Icon::Monitor, i18n.t("theme.system")),
                    ThemeMode::Dark => (Icon::Moon, i18n.t("theme.dark_group")),
                    ThemeMode::Light => (Icon::Sun, i18n.t("theme.light_group")),
                };
                let tooltip = format!("{}: {label}", i18n.t("theme.label"));
                let icon_color = self.palette.readable_text(self.palette.panel);
                if ui
                    .add_sized(
                        [28.0, 24.0],
                        Button::image(crate::icons::button_icon(glyph, icon_color, 16.0)),
                    )
                    .on_hover_text(tooltip)
                    .clicked()
                {
                    let family = self.theme_family.clone();
                    let next = match mode {
                        ThemeMode::System => {
                            ThemeChoice::theme(self.themes.entry_for_side(&family, true).id())
                        }
                        ThemeMode::Dark => {
                            ThemeChoice::theme(self.themes.entry_for_side(&family, false).id())
                        }
                        ThemeMode::Light => ThemeChoice::System,
                    };
                    self.set_theme(next);
                }
            });
        });
        ui.add_space(4.0);
        separator(ui);
    }

    fn render_empty(&mut self, ui: &mut egui::Ui) {
        let i18n = self.i18n;
        let muted_color = self.palette.muted_text(self.palette.panel);
        ui.add_space(48.0);
        egui::Frame::group(ui.style())
            .inner_margin(24.0)
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(36.0);
                    if let Some(icon) = &self.app_icon {
                        ui.add(egui::Image::new((icon.id(), egui::vec2(72.0, 72.0))));
                        ui.add_space(8.0);
                    }
                    ui.heading(i18n.t("empty.title"));
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(i18n.t("empty.hint")).color(muted_color));
                    ui.add_space(16.0);
                    let gap = ui.spacing().item_spacing.x;
                    ui.allocate_ui_with_layout(
                        egui::vec2(348.0 + gap, 32.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            if fixed_button(ui, i18n.t("action.open_file"), 170.0).clicked() {
                                self.open_dialog();
                            }
                            if fixed_button(ui, i18n.t("action.open_folder"), 170.0).clicked() {
                                self.open_folder_dialog();
                            }
                        },
                    );
                    ui.add_space(36.0);
                });
            });
        if let Some(error) = &self.error {
            ui.add_space(8.0);
            ui.colored_label(egui::Color32::from_rgb(190, 64, 48), error);
        }
        if self.drop_hover {
            ui.add_space(8.0);
            ui.colored_label(self.palette.selection, i18n.t("empty.drop_hint"));
        }
    }

    fn render_left(&mut self, ui: &mut egui::Ui) {
        let i18n = self.i18n;
        let muted_color = self.palette.muted_text(self.palette.panel);
        fixed_labeled_row(ui, i18n.t("label.source"), |ui| {
            let field_width =
                (ui.available_width() - FIELD_BUTTON_WIDTH - ui.spacing().item_spacing.x - 8.0)
                    .max(80.0);
            let response = ui
                .allocate_ui_with_layout(
                    egui::vec2(field_width, 32.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add(
                            TextEdit::singleline(&mut self.source)
                                .desired_width(field_width)
                                .hint_text(i18n.t("hint.source")),
                        )
                    },
                )
                .inner;
            if text_edit_enter_committed(ui, &response) {
                self.start_load();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if fixed_button(ui, i18n.t("action.change"), FIELD_BUTTON_WIDTH).clicked() {
                    self.open_dialog();
                }
            });
        });
        if self.load_job.is_some() {
            ui.horizontal(|ui| {
                spinner(ui);
                ui.label(i18n.t("status.reading"));
            });
        } else if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::from_rgb(190, 64, 48), error);
        } else if let Some(loaded) = &self.loaded {
            ui.label(egui::RichText::new(loaded_summary(&i18n, loaded)).color(muted_color));
        }
        ui.add_space(4.0);
        separator(ui);

        if let Some(input) = self.input_kind {
            let current = self.format.key();
            let items: Vec<ComboItem> = FormatChoice::allowed(input)
                .iter()
                .map(|format| ComboItem::item(format.key(), i18n.t(format.i18n_key(input))))
                .collect();
            labeled_row(ui, i18n.t("label.output_type"), |ui| {
                if let Some(value) =
                    select_combo(ui, "icopack-format", current, &items, 260.0, false)
                    && let Some(format) = FormatChoice::from_key(&value)
                    && format != self.format
                {
                    self.set_format(format);
                }
            });
        }

        fixed_labeled_row(ui, i18n.t("label.output"), |ui| {
            let field_width =
                (ui.available_width() - FIELD_BUTTON_WIDTH - ui.spacing().item_spacing.x - 8.0)
                    .max(80.0);
            let response = ui
                .allocate_ui_with_layout(
                    egui::vec2(field_width, 32.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add(
                            TextEdit::singleline(&mut self.output)
                                .desired_width(field_width)
                                .hint_text(i18n.t("hint.output")),
                        )
                    },
                )
                .inner;
            if response.changed()
                && let Some(input) = self.input_kind
                && let Some(format) =
                    FormatChoice::from_output(input, Path::new(self.output.trim()))
            {
                self.format = format;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if fixed_button(ui, i18n.t("action.browse"), FIELD_BUTTON_WIDTH).clicked() {
                    self.browse_output();
                }
            });
        });

        ui.add_space(4.0);
        separator(ui);

        let output_kind = self.output_kind().ok();
        if matches!(output_kind, Some(OutputKind::Png))
            && matches!(self.input_kind, Some(InputKind::Svg))
        {
            let mut size = self.options.size.unwrap_or(1024);
            labeled_row(ui, i18n.t("label.png_size"), |ui| {
                if ui
                    .add_sized(
                        [90.0, 24.0],
                        egui::DragValue::new(&mut size).range(1..=4096),
                    )
                    .changed()
                {
                    self.options.size = Some(size);
                    self.save_config();
                }
            });
        } else if input_needs_sizes(self.input_kind) {
            ui.label(
                self.palette
                    .strong_text(i18n.t("label.sizes"), self.palette.panel, 14.0),
            );
            if matches!(output_kind, Some(OutputKind::Ico) | Some(OutputKind::Dir)) {
                self.render_win_profile(ui, i18n);
            }
            if matches!(output_kind, Some(OutputKind::Icns) | Some(OutputKind::Dir)) {
                self.render_mac_profile(ui, i18n);
            }
            if self.options.sizes.is_some() {
                labeled_row(ui, i18n.t("label.custom"), |ui| {
                    let response = ui.add(
                        TextEdit::singleline(&mut self.custom_sizes)
                            .hint_text(i18n.t("hint.custom"))
                            .desired_width(ui.available_width()),
                    );
                    if response.changed() {
                        self.parse_custom_sizes();
                    }
                });
            }
            if let Some(error) = &self.sizes_error {
                ui.colored_label(egui::Color32::from_rgb(190, 64, 48), error);
            } else if let Ok(sizes) = self.selected_sizes()
                && !sizes.is_empty()
            {
                ui.label(
                    egui::RichText::new(format!(
                        "{}: {}",
                        i18n.t("label.selected"),
                        join_sizes(&sizes)
                    ))
                    .color(muted_color),
                );
            }
        } else if let Some(loaded) = &self.loaded {
            let sizes: Vec<String> = loaded
                .entries
                .iter()
                .map(|entry| format!("{}x{}", entry.width, entry.height))
                .collect();
            ui.label(egui::RichText::new(i18n.t("plan.pixels")).color(muted_color));
            ui.label(
                egui::RichText::new(sizes.join(", "))
                    .small()
                    .color(muted_color),
            );
        }

        ui.add_space(4.0);
        separator(ui);
        ui.label(
            self.palette
                .strong_text(i18n.t("label.optimization"), self.palette.panel, 14.0),
        );
        let old = self.optimizer;
        ui.horizontal_wrapped(|ui| {
            fixed_radio(
                ui,
                &mut self.optimizer,
                OptimizerChoice::Zopfli,
                i18n.t("optimizer.zopfli"),
                110.0,
            );
            fixed_radio(
                ui,
                &mut self.optimizer,
                OptimizerChoice::Fast,
                i18n.t("optimizer.fast"),
                110.0,
            );
            fixed_radio(
                ui,
                &mut self.optimizer,
                OptimizerChoice::Off,
                i18n.t("optimizer.off"),
                110.0,
            );
        });
        if self.optimizer != old {
            self.optimizer.apply(&mut self.options);
            self.save_config();
        }
        ui.label(
            egui::RichText::new(i18n.t("optimizer.note"))
                .small()
                .color(muted_color),
        );

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if fixed_button(ui, i18n.t("action.reset_defaults"), 150.0).clicked() {
                self.reset_options();
            }
            if fixed_button(ui, i18n.t("action.copy_cli"), 150.0).clicked() {
                let command = self.cli_command();
                ui.ctx().copy_text(command);
                self.status = i18n.t("status.copied").to_owned();
            }
            if fixed_button(ui, i18n.t("action.drop_another"), 170.0).clicked() {
                self.open_dialog();
            }
        });
        if self.drop_hover {
            ui.colored_label(self.palette.selection, i18n.t("empty.drop_hint"));
        }
    }

    fn render_win_profile(&mut self, ui: &mut egui::Ui, i18n: I18n) {
        let current = if self.options.sizes.is_some() {
            "custom"
        } else {
            self.options.win_profile.unwrap_or_default().config_value()
        };
        let mut items: Vec<ComboItem> = WinProfile::ALL
            .iter()
            .map(|profile| {
                ComboItem::item(profile.config_value(), i18n.t(win_profile_key(*profile)))
            })
            .collect();
        items.push(ComboItem::item("custom", i18n.t("profile.custom")));
        labeled_row(ui, i18n.t("label.windows_sizes"), |ui| {
            if let Some(value) = select_combo(ui, "win-profile", current, &items, 260.0, false) {
                self.apply_win_profile(&value);
            }
        });
    }

    fn render_mac_profile(&mut self, ui: &mut egui::Ui, i18n: I18n) {
        let current = if self.options.sizes.is_some() {
            "custom"
        } else {
            self.options.mac_profile.unwrap_or_default().config_value()
        };
        let mut items: Vec<ComboItem> = MacProfile::ALL
            .iter()
            .map(|profile| {
                ComboItem::item(profile.config_value(), i18n.t(mac_profile_key(*profile)))
            })
            .collect();
        items.push(ComboItem::item("custom", i18n.t("profile.custom")));
        labeled_row(ui, i18n.t("label.mac_sizes"), |ui| {
            if let Some(value) = select_combo(ui, "mac-profile", current, &items, 260.0, false) {
                self.apply_mac_profile(&value);
            }
        });
    }

    fn apply_win_profile(&mut self, value: &str) {
        if value == "custom" {
            if self.options.sizes.is_none() {
                let sizes = self.options.win_profile.unwrap_or_default().sizes();
                self.options.sizes = Some(sizes.to_vec());
                self.custom_sizes = join_sizes(sizes);
            }
        } else if let Some(profile) = WinProfile::from_config(value) {
            self.options.win_profile = Some(profile);
            self.options.sizes = None;
            self.custom_sizes.clear();
        }
        self.save_config();
    }

    fn apply_mac_profile(&mut self, value: &str) {
        if value == "custom" {
            if self.options.sizes.is_none() {
                let sizes = self.options.mac_profile.unwrap_or_default().sizes();
                self.options.sizes = Some(sizes.to_vec());
                self.custom_sizes = join_sizes(sizes);
            }
        } else if let Some(profile) = MacProfile::from_config(value) {
            self.options.mac_profile = Some(profile);
            self.options.sizes = None;
            self.custom_sizes.clear();
        }
        self.save_config();
    }

    fn render_right(&mut self, ui: &mut egui::Ui) {
        let i18n = self.i18n;
        let muted_color = self.palette.muted_text(self.palette.panel);
        ui.heading(i18n.t("label.preview"));
        if self.previews.is_empty() {
            ui.label(egui::RichText::new(i18n.t("status.no_preview")).color(muted_color));
            return;
        }

        let index = self.selected_preview.min(self.previews.len() - 1);
        let preview = &self.previews[index];
        let max_side = (ui.available_width() - 12.0).clamp(240.0, PREVIEW_MAX_SIDE);
        ui.vertical_centered(|ui| {
            let (_, drawn) = preview::draw_preview(ui, preview, max_side, self.checkerboard);
            let label = if preview.width == drawn.x as u32 && preview.height == drawn.y as u32 {
                format!("{}×{} · 1:1", preview.width, preview.height)
            } else {
                format!(
                    "{}×{} → {}×{} · {}",
                    preview.width,
                    preview.height,
                    drawn.x.round() as u32,
                    drawn.y.round() as u32,
                    i18n.t("label.fit")
                )
            };
            ui.label(egui::RichText::new(label).color(muted_color));
        });

        let mut selected = self.selected_preview;
        ui.horizontal_wrapped(|ui| {
            for (index, preview) in self.previews.iter().enumerate() {
                ui.vertical(|ui| {
                    if preview::draw_thumbnail(ui, preview, 44.0, self.checkerboard).clicked() {
                        selected = index;
                    }
                    ui.label(
                        egui::RichText::new(preview.size.to_string())
                            .small()
                            .color(muted_color),
                    );
                });
            }
        });
        self.selected_preview = selected;

        ui.horizontal(|ui| {
            fixed_checkbox(
                ui,
                &mut self.checkerboard,
                i18n.t("label.checkerboard"),
                160.0,
            );
            ui.label(
                egui::RichText::new(i18n.t("status.preview_note"))
                    .small()
                    .color(muted_color),
            );
        });

        ui.add_space(4.0);
        separator(ui);
        match self.plan() {
            Ok(lines) => {
                ui.label(
                    self.palette
                        .strong_text(i18n.t("label.plan"), self.palette.panel, 14.0),
                );
                for line in &lines {
                    ui.label(line);
                }
            }
            Err(error) => {
                ui.colored_label(egui::Color32::from_rgb(190, 64, 48), error);
            }
        }

        if !self.warnings.is_empty() {
            ui.add_space(4.0);
            for warning in &self.warnings {
                ui.colored_label(
                    egui_kit::theme::warning_color(self.palette.bg, self.palette.panel),
                    format!("{}: {warning}", i18n.t("label.warning")),
                );
            }
        }

        if let Some(loaded) = &self.loaded
            && !loaded.entries.is_empty()
        {
            ui.add_space(4.0);
            separator(ui);
            ui.label(
                self.palette
                    .strong_text(i18n.t("label.entries"), self.palette.panel, 14.0),
            );
            egui::ScrollArea::vertical()
                .max_height(160.0)
                .show(ui, |ui| {
                    egui::Grid::new("icopack-entries")
                        .num_columns(3)
                        .striped(true)
                        .show(ui, |ui| {
                            ui.label(self.palette.strong_text(
                                i18n.t("label.size"),
                                self.palette.panel,
                                14.0,
                            ));
                            ui.label(self.palette.strong_text(
                                i18n.t("label.bytes"),
                                self.palette.panel,
                                14.0,
                            ));
                            ui.label(self.palette.strong_text(
                                i18n.t("label.source"),
                                self.palette.panel,
                                14.0,
                            ));
                            ui.end_row();
                            for entry in &loaded.entries {
                                ui.label(entry_label(entry));
                                ui.label(
                                    entry
                                        .bytes
                                        .map(format_bytes)
                                        .unwrap_or_else(|| "—".to_owned()),
                                );
                                ui.label(&entry.source);
                                ui.end_row();
                            }
                        });
                });
        }

        if !self.report.is_empty() {
            ui.add_space(4.0);
            separator(ui);
            ui.label(
                self.palette
                    .strong_text(i18n.t("label.result"), self.palette.panel, 14.0),
            );
            for line in &self.report {
                ui.label(egui::RichText::new(line).small());
            }
        }
    }

    fn render_status(&mut self, ui: &mut egui::Ui) {
        let i18n = self.i18n;
        let packing = self.pack_job.is_some();
        let loading = self.load_job.is_some();
        let mut cancel_clicked = false;
        let mut start_clicked = false;
        let can_start = self.can_start();
        let primary = self.primary_label();
        let status = self.status.clone();

        let progress_data = if packing {
            match &self.progress {
                Some(progress) => {
                    let fraction = progress.event.fraction().unwrap_or(0.0);
                    let text = format!(
                        "{}: {}",
                        progress.event.stage.as_str(),
                        progress.event.label
                    );
                    let detail = match progress.event.total {
                        Some(total) => format!(
                            "{}/{} · {:.1}/s",
                            progress.event.done.min(total),
                            total,
                            progress.speed
                        ),
                        None => format!("{} · {:.1}/s", progress.event.done, progress.speed),
                    };
                    Some((fraction, text, detail))
                }
                None => Some((0.0, i18n.t("status.starting").to_owned(), String::new())),
            }
        } else {
            None
        };

        ui.horizontal(|ui| {
            ui.set_min_height(28.0);

            // Reserve this slot in every mode so the status/progress area and
            // the action button never move when a spinner appears.
            ui.allocate_ui_with_layout(
                egui::vec2(18.0, 28.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    if packing || loading {
                        spinner(ui);
                    }
                },
            );

            let button_width = 170.0;
            let content_width = (ui.available_width() - button_width - 20.0).max(120.0);
            if let Some((fraction, text, detail)) = progress_data {
                let old_extreme_bg = ui.visuals().extreme_bg_color;
                ui.visuals_mut().extreme_bg_color = self.palette.button;
                let response = ui.add_sized(
                    [content_width, 20.0],
                    egui::ProgressBar::new(fraction)
                        .show_percentage()
                        .text(text),
                );
                ui.visuals_mut().extreme_bg_color = old_extreme_bg;
                if !detail.is_empty() {
                    response.on_hover_text(detail);
                }
            } else {
                ui.add_sized(
                    [content_width, 20.0],
                    egui::Label::new(self.palette.strong_text(
                        status.as_str(),
                        self.palette.panel,
                        14.0,
                    ))
                    .truncate(),
                );
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(12.0);
                let button_text = if packing {
                    i18n.t("action.cancel").to_owned()
                } else {
                    primary
                };
                let response = fixed_button_enabled(ui, &button_text, 170.0, packing || can_start);
                if response.clicked() {
                    if packing {
                        cancel_clicked = true;
                    } else {
                        start_clicked = true;
                    }
                }
            });
        });

        if cancel_clicked {
            self.cancel_pack();
        }
        if start_clicked {
            self.start_pack();
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // A quick close can beat the debounced position save.
        self.save_config();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.track_window_position();
        self.handle_drop();
        self.poll_load();
        self.poll_pack();
        self.sync_system_theme();
        if self.load_job.is_some() || self.pack_job.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }

        egui::Panel::bottom("icopack-status")
            .frame(egui::Frame::central_panel(ui.style()))
            .show(ui, |ui| {
                self.render_status(ui);
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(ui.style()))
            .show(ui, |ui| {
                self.render_header(ui);
                if self.loaded.is_none() {
                    self.render_empty(ui);
                } else {
                    ui.horizontal_top(|ui| {
                        let width = (ui.available_width() * 0.54).max(440.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(width, ui.available_height()),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| self.render_left(ui),
                        );
                        ui.separator();
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), ui.available_height()),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                egui::ScrollArea::vertical()
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| self.render_right(ui));
                            },
                        );
                    });
                }
            });
    }
}

fn loaded_summary(i18n: &I18n, loaded: &Loaded) -> String {
    return summary_text(i18n, &loaded.summary);
}

fn summary_text(i18n: &I18n, summary: &LoadedSummary) -> String {
    return match summary {
        LoadedSummary::Svg { width, height } => i18n
            .t("summary.svg")
            .replace("{width}", &width.to_string())
            .replace("{height}", &height.to_string()),
        LoadedSummary::Ico { entries } => i18n
            .t("summary.ico")
            .replace("{count}", &entries.to_string()),
        LoadedSummary::Png { width, height } => i18n
            .t("summary.png")
            .replace("{width}", &width.to_string())
            .replace("{height}", &height.to_string()),
        LoadedSummary::Image {
            format,
            width,
            height,
        } => i18n
            .t("summary.image")
            .replace("{format}", format)
            .replace("{width}", &width.to_string())
            .replace("{height}", &height.to_string()),
        LoadedSummary::Folder { entries } => i18n
            .t("summary.folder")
            .replace("{count}", &entries.to_string()),
    };
}

#[cfg(target_os = "linux")]
fn x11_window(cc: &eframe::CreationContext<'_>) -> Option<u32> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = cc.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Xlib(handle) => Some(handle.window as u32),
        RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn x11_frame_top(window: u32) -> Option<i32> {
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
    let (conn, _) = x11rb::connect(None).ok()?;
    let atom = conn
        .intern_atom(false, b"_NET_FRAME_EXTENTS")
        .ok()?
        .reply()
        .ok()?
        .atom;
    let property = conn
        .get_property(false, window, atom, AtomEnum::CARDINAL, 0, 4)
        .ok()?
        .reply()
        .ok()?;
    let values: Vec<u32> = property.value32()?.collect();
    // _NET_FRAME_EXTENTS = left, right, top, bottom
    values.get(2).map(|value| *value as i32)
}

fn win_profile_key(profile: WinProfile) -> &'static str {
    return match profile {
        WinProfile::Minimal => "profile.win.minimal",
        WinProfile::Classic => "profile.win.classic",
        WinProfile::Compact => "profile.win.compact",
        WinProfile::EightGrid => "profile.win.8-grid",
        WinProfile::Modern => "profile.win.modern",
    };
}

fn mac_profile_key(profile: MacProfile) -> &'static str {
    return match profile {
        MacProfile::AppIcon => "profile.mac.app",
        MacProfile::Extended => "profile.mac.extended",
        MacProfile::Menu => "profile.mac.menu",
    };
}

fn truncate_to_width(ui: &egui::Ui, text: &str, max_width: f32) -> String {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let measure = |candidate: &str| {
        ui.painter()
            .layout_no_wrap(candidate.to_owned(), font.clone(), egui::Color32::WHITE)
            .size()
            .x
    };
    if max_width <= 0.0 || measure(text) <= max_width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut low = 0;
    let mut high = chars.len();
    while low < high {
        let mid = (low + high).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        if measure(&candidate) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let mut result: String = chars[..low].iter().collect();
    result.push('…');
    return result;
}

const FIELD_LABEL_WIDTH: f32 = 70.0;
const FIELD_BUTTON_WIDTH: f32 = 120.0;

fn fixed_labeled_row(ui: &mut egui::Ui, label: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        egui::vec2(width, 32.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(FIELD_LABEL_WIDTH, 32.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add_sized(
                        [FIELD_LABEL_WIDTH, 20.0],
                        egui::Label::new(label).selectable(false).truncate(),
                    )
                    .on_hover_text(label);
                },
            );
            add_contents(ui);
        },
    );
}

fn fixed_button(ui: &mut egui::Ui, text: &str, width: f32) -> egui::Response {
    let shown = truncate_to_width(ui, text, width - ui.spacing().button_padding.x * 2.0 - 4.0);
    return ui
        .add_sized([width, 32.0], Button::new(shown))
        .on_hover_text(text);
}

fn fixed_button_enabled(
    ui: &mut egui::Ui,
    text: &str,
    width: f32,
    enabled: bool,
) -> egui::Response {
    let shown = truncate_to_width(ui, text, width - ui.spacing().button_padding.x * 2.0 - 4.0);
    return ui
        .add_enabled_ui(enabled, |ui| {
            ui.add_sized([width, 32.0], Button::new(shown))
        })
        .inner
        .on_hover_text(text);
}

fn fixed_checkbox(ui: &mut egui::Ui, checked: &mut bool, text: &str, width: f32) -> egui::Response {
    let shown = truncate_to_width(ui, text, width - 24.0);
    return ui
        .allocate_ui_with_layout(
            egui::vec2(width, 24.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| ui.add(Checkbox::new(checked, shown)),
        )
        .inner
        .on_hover_text(text);
}

fn fixed_radio<Value: PartialEq>(
    ui: &mut egui::Ui,
    current: &mut Value,
    alternative: Value,
    text: &str,
    width: f32,
) -> egui::Response {
    let shown = truncate_to_width(ui, text, width - 24.0);
    return ui
        .allocate_ui_with_layout(
            egui::vec2(width, 24.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| radio_value(ui, current, alternative, shown),
        )
        .inner
        .on_hover_text(text);
}

fn input_needs_sizes(input: Option<InputKind>) -> bool {
    return matches!(input, Some(InputKind::Svg));
}

fn entry_label(entry: &EntryInfo) -> String {
    return format!("{}×{}", entry.width, entry.height);
}

fn parse_sizes(text: &str) -> Result<Option<Vec<u32>>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut sizes = Vec::new();
    for part in trimmed.split([',', ' ', ';']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let size = part
            .parse::<u32>()
            .map_err(|_| format!("invalid size '{part}'"))?;
        if size == 0 {
            return Err("sizes must be greater than 0".to_owned());
        }
        sizes.push(size);
    }
    if sizes.is_empty() {
        return Ok(None);
    }
    sizes.sort_unstable();
    sizes.dedup();
    return Ok(Some(sizes));
}

fn format_sizes(sizes: Option<&[u32]>) -> String {
    return sizes.map(join_sizes).unwrap_or_default();
}

fn join_sizes(sizes: &[u32]) -> String {
    return sizes
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
}

fn merge_options(target: &mut ConvertOptions, source: &ConvertOptions) {
    if source.sizes.is_some() {
        target.sizes = source.sizes.clone();
    }
    if source.size.is_some() {
        target.size = source.size;
    }
    if source.win_profile.is_some() {
        target.win_profile = source.win_profile;
    }
    if source.mac_profile.is_some() {
        target.mac_profile = source.mac_profile;
    }
    if source.zopfli || source.fast || source.no_optimize {
        target.zopfli = source.zopfli;
        target.fast = source.fast;
        target.no_optimize = source.no_optimize;
    }
}

fn shell_quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_owned();
    }
    if value
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || "/._-".contains(ch))
    {
        return value.to_owned();
    }
    return format!("'{}'", value.replace('\'', "'\\''"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_custom_sizes() {
        assert_eq!(parse_sizes("16, 32 48").unwrap(), Some(vec![16, 32, 48]));
        assert_eq!(parse_sizes("").unwrap(), None);
        assert!(parse_sizes("16,nope").is_err());
    }

    #[test]
    fn cli_options_override_config_defaults() {
        let mut target = ConvertOptions {
            win_profile: Some(WinProfile::Compact),
            fast: true,
            ..Default::default()
        };
        let source = ConvertOptions {
            win_profile: Some(WinProfile::Modern),
            zopfli: true,
            ..Default::default()
        };
        merge_options(&mut target, &source);
        assert_eq!(target.win_profile, Some(WinProfile::Modern));
        assert!(target.zopfli);
        assert!(!target.fast);
    }

    #[test]
    fn optimizer_roundtrips() {
        let mut options = ConvertOptions::default();
        OptimizerChoice::Fast.apply(&mut options);
        assert!(options.fast);
        assert_eq!(
            OptimizerChoice::from_options(&options),
            OptimizerChoice::Fast
        );
        OptimizerChoice::Off.apply(&mut options);
        assert!(options.no_optimize);
        assert_eq!(
            OptimizerChoice::from_options(&options),
            OptimizerChoice::Off
        );
    }

    #[test]
    fn formats_are_input_specific() {
        assert_eq!(FormatChoice::default_for(InputKind::Svg), FormatChoice::Ico);
        assert_eq!(
            FormatChoice::default_for(InputKind::Ico),
            FormatChoice::Extract
        );
        assert!(FormatChoice::allowed(InputKind::Dir).contains(&FormatChoice::Ico));
    }

    #[test]
    fn summaries_follow_the_language() {
        let summary = LoadedSummary::Svg {
            width: 128,
            height: 128,
        };
        let en = I18n::new(Language::EnUs);
        let de = I18n::new(Language::DeDe);
        let zh = I18n::new(Language::ZhCn);
        assert_eq!(summary_text(&en, &summary), "SVG · 128×128 px");
        assert!(summary_text(&de, &summary).starts_with("SVG · 128×128 px"));
        assert!(summary_text(&zh, &summary).starts_with("SVG · 128×128 px"));
    }

    #[test]
    fn shell_quote_handles_spaces() {
        assert_eq!(shell_quote("dist/icon.ico"), "dist/icon.ico");
        assert_eq!(shell_quote("my icons/"), "'my icons/'");
    }
}
