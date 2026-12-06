//! Background loading, packing, and progress plumbing for the GUI.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use eframe::egui;
use icopack_cli::cli::Cli;
use icopack_cli::run::{self, CommandReport, InputKind};
use icopack_core::progress::{CancelToken, Progress, ProgressEvent, ProgressSink};
use icopack_core::{Optimize, RgbaImage, SvgDocument, folder, ico, imageio, pngio};

/// Sizes rendered for the preview grid. The plan can contain larger sizes.
pub const PREVIEW_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];

/// One preview image plus its nominal icon size.
#[derive(Clone)]
pub struct PreviewImage {
    /// Nominal size in pixels.
    pub size: u32,
    /// Decoded straight-alpha RGBA.
    pub image: RgbaImage,
}

/// One entry in the output/entry list.
#[derive(Clone, Debug)]
pub struct EntryInfo {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Encoded size, when known.
    pub bytes: Option<u64>,
    /// Source label.
    pub source: String,
}

/// Structured source summary so it can be rebuilt in the active language.
#[derive(Clone, Debug)]
pub enum LoadedSummary {
    Svg {
        width: u32,
        height: u32,
    },
    Ico {
        entries: usize,
    },
    Png {
        width: u32,
        height: u32,
    },
    Image {
        format: String,
        width: u32,
        height: u32,
    },
    Folder {
        entries: usize,
    },
}

/// Everything the UI needs after a source has been read.
#[derive(Clone)]
pub struct Loaded {
    /// Detected input kind.
    pub kind: InputKind,
    /// Structured summary line.
    pub summary: LoadedSummary,
    /// Preview images.
    pub previews: Vec<PreviewImage>,
    /// Entries discovered in an ICO, folder, or PNG.
    pub entries: Vec<EntryInfo>,
    /// Non-fatal warnings from scanning.
    pub warnings: Vec<String>,
    /// Best default output path.
    pub suggested_output: PathBuf,
}

/// Result delivered by the loader thread.
pub enum LoadResult {
    /// Source loaded successfully.
    Loaded(Loaded),
    /// Source could not be loaded.
    Error(String),
}

/// A running loader.
pub struct LoadJob {
    /// Result channel.
    pub rx: Receiver<LoadResult>,
}

/// Start reading a source on a worker thread.
pub fn start_load(path: PathBuf) -> LoadJob {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let result = match load(&path) {
            Ok(loaded) => LoadResult::Loaded(loaded),
            Err(error) => LoadResult::Error(error),
        };
        let _ = tx.send(result);
    });
    return LoadJob { rx };
}

fn load(path: &PathBuf) -> Result<Loaded, String> {
    let kind = run::detect_input(path).map_err(|error| format!("{error:#}"))?;
    let suggested_output = run::default_output(path, kind);
    let mut previews = Vec::new();
    let mut entries = Vec::new();
    let mut warnings = Vec::new();
    let summary = match kind {
        InputKind::Svg => {
            let svg = SvgDocument::from_path(path).map_err(|error| format!("{error:#}"))?;
            let (width, height) = svg.size();
            for &size in PREVIEW_SIZES {
                let image = svg
                    .render_rgba(size)
                    .map_err(|error| format!("{error:#}"))?;
                previews.push(PreviewImage { size, image });
            }
            LoadedSummary::Svg {
                width: width.round() as u32,
                height: height.round() as u32,
            }
        }
        InputKind::Ico => {
            let images = ico::read(path).map_err(|error| format!("{error:#}"))?;
            for image in &images {
                let decoded =
                    pngio::decode_png(&image.png).map_err(|error| format!("{error:#}"))?;
                previews.push(PreviewImage {
                    size: image.width.max(image.height),
                    image: decoded,
                });
                entries.push(EntryInfo {
                    width: image.width,
                    height: image.height,
                    bytes: Some(image.png.len() as u64),
                    source: format!("{}x{} entry", image.width, image.height),
                });
            }
            LoadedSummary::Ico {
                entries: images.len(),
            }
        }
        InputKind::Png => {
            let data = fs::read(path).map_err(|error| format!("{error:#}"))?;
            let image = pngio::decode_png(&data).map_err(|error| format!("{error:#}"))?;
            let size = image.width.max(image.height);
            entries.push(EntryInfo {
                width: image.width,
                height: image.height,
                bytes: Some(data.len() as u64),
                source: "PNG".to_owned(),
            });
            previews.push(PreviewImage { size, image });
            LoadedSummary::Png {
                width: entries[0].width,
                height: entries[0].height,
            }
        }
        InputKind::Image => {
            let decoded = imageio::decode_path(path).map_err(|error| format!("{error:#}"))?;
            let size = decoded.image.width.max(decoded.image.height);
            let bytes = fs::metadata(path).map(|meta| meta.len()).ok();
            entries.push(EntryInfo {
                width: decoded.image.width,
                height: decoded.image.height,
                bytes,
                source: decoded.format.label().to_owned(),
            });
            if decoded.animated {
                warnings.push(format!(
                    "{} is animated; using the first frame",
                    path.display()
                ));
            }
            previews.push(PreviewImage {
                size,
                image: decoded.image.clone(),
            });
            LoadedSummary::Image {
                format: decoded.format.label().to_owned(),
                width: decoded.image.width,
                height: decoded.image.height,
            }
        }
        InputKind::Dir => {
            let scan = folder::scan(path, Optimize::off(), &mut Progress::quiet())
                .map_err(|error| format!("{error:#}"))?;
            for entry in &scan.entries {
                let decoded =
                    pngio::decode_png(&entry.image.png).map_err(|error| format!("{error:#}"))?;
                previews.push(PreviewImage {
                    size: entry.image.width.max(entry.image.height),
                    image: decoded,
                });
                entries.push(EntryInfo {
                    width: entry.image.width,
                    height: entry.image.height,
                    bytes: Some(entry.image.png.len() as u64),
                    source: entry
                        .source
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| entry.source.display().to_string()),
                });
            }
            warnings = scan.warnings;
            LoadedSummary::Folder {
                entries: scan.entries.len(),
            }
        }
    };
    return Ok(Loaded {
        kind,
        summary,
        previews,
        entries,
        warnings,
        suggested_output,
    });
}

/// Event sent from the packing worker.
#[derive(Debug)]
pub enum PackEvent {
    /// Progress update.
    Progress(ProgressEvent),
    /// Non-fatal warning.
    Warning(String),
    /// Final result.
    Finished(Result<CommandReport, String>),
}

/// A running pack job.
pub struct PackJob {
    /// Event channel.
    pub rx: Receiver<PackEvent>,
    /// Cancellation token.
    pub cancel: CancelToken,
}

/// Start a pack/conversion on a worker thread with progress and cancellation.
pub fn start_pack(cli: Cli, ctx: egui::Context) -> PackJob {
    let (tx, rx) = mpsc::channel();
    let cancel = CancelToken::new();
    let worker_cancel = cancel.clone();
    thread::spawn(move || {
        let sink = ChannelSink {
            tx: tx.clone(),
            ctx,
        };
        let mut progress = Progress::new(Box::new(sink), worker_cancel);
        let result = run::execute(&cli, &mut progress).map_err(|error| format!("{error:#}"));
        let _ = tx.send(PackEvent::Finished(result));
    });
    return PackJob { rx, cancel };
}

struct ChannelSink {
    tx: Sender<PackEvent>,
    ctx: egui::Context,
}

impl ProgressSink for ChannelSink {
    fn update(&mut self, event: &ProgressEvent) {
        let _ = self.tx.send(PackEvent::Progress(event.clone()));
        self.ctx.request_repaint();
    }

    fn warning(&mut self, message: &str) {
        let _ = self.tx.send(PackEvent::Warning(message.to_owned()));
        self.ctx.request_repaint();
    }
}
