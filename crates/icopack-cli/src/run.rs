//! Input/output detection, option validation, and command routing.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use icopack_core::ico::{self, IcoImage};
use icopack_core::optimize::Optimize;
use icopack_core::progress::{Progress, ProgressEvent, ProgressSink, Stage};
use icopack_core::svg::SvgDocument;
use icopack_core::{
    CancelToken, PNG_DEFAULT_SIZE, bundle, icns, imageio, pngio, validate_icns_sizes,
    validate_ico_sizes, write_bytes,
};
use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};

use crate::cli::{Cli, ConvertOptions, ProgressMode};

/// What kind of thing the input path is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputKind {
    Svg,
    Ico,
    Png,
    Image,
    Dir,
}

impl InputKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Svg => "SVG",
            Self::Ico => "ICO",
            Self::Png => "PNG",
            Self::Image => "image",
            Self::Dir => "folder",
        }
    }
}

/// What the output path asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputKind {
    Ico,
    Icns,
    Png,
    Dir,
}

impl OutputKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ico => ".ico",
            Self::Icns => ".icns",
            Self::Png => ".png",
            Self::Dir => "folder",
        }
    }
}

/// Output produced by one command. The CLI prints it; the GUI displays it.
#[derive(Clone, Debug, Default)]
pub struct CommandReport {
    /// Normal output lines.
    pub lines: Vec<String>,
    /// Non-fatal warnings.
    pub warnings: Vec<String>,
}

/// Run one command, printing its report.
pub fn run(cli: Cli) -> Result<()> {
    let mode = cli.progress;
    let mut progress = Progress::new(Box::new(CliProgress::new(mode)), CancelToken::new());
    let report = execute(&cli, &mut progress)?;
    for line in &report.lines {
        println!("{line}");
    }
    for warning in &report.warnings {
        eprintln!("warning: {warning}");
    }
    return Ok(());
}

/// Execute one command and return its report without printing it.
///
/// This is the entry point the GUI worker uses, so CLI and GUI share routing,
/// validation, progress stages, and warnings.
pub fn execute(cli: &Cli, progress: &mut Progress) -> Result<CommandReport> {
    let input_kind = detect_input(&cli.input)?;
    let output = cli
        .output
        .clone()
        .unwrap_or_else(|| default_output(&cli.input, input_kind));
    let output_kind = classify_output(&output)?;
    validate_options(cli, input_kind, output_kind)?;
    let optimize = cli.options.optimize();

    return match (input_kind, output_kind) {
        (InputKind::Svg, OutputKind::Ico) => {
            svg_to_ico(&cli.input, &output, &cli.options, optimize, progress)
        }
        (InputKind::Svg, OutputKind::Icns) => {
            svg_to_icns(&cli.input, &output, &cli.options, optimize, progress)
        }
        (InputKind::Svg, OutputKind::Png) => svg_to_png(
            &cli.input,
            &output,
            cli.options.size.unwrap_or(PNG_DEFAULT_SIZE),
            optimize,
            progress,
        ),
        (InputKind::Svg, OutputKind::Dir) => {
            bundle(&cli.input, &output, &cli.options, optimize, progress)
        }
        (InputKind::Ico, OutputKind::Dir) => extract(&cli.input, &output, optimize, progress),
        (InputKind::Ico, OutputKind::Ico) => repack(&cli.input, &output, optimize, progress),
        (InputKind::Ico, OutputKind::Png) => ico_to_png(&cli.input, &output, optimize, progress),
        (InputKind::Png, OutputKind::Ico) => pack_image(&cli.input, &output, optimize, progress),
        (InputKind::Png, OutputKind::Png) => optimize_png(&cli.input, &output, optimize, progress),
        (InputKind::Image, OutputKind::Ico) => pack_image(&cli.input, &output, optimize, progress),
        (InputKind::Image, OutputKind::Png) => {
            image_to_png(&cli.input, &output, optimize, progress)
        }
        (InputKind::Dir, OutputKind::Ico) => pack_folder(&cli.input, &output, optimize, progress),
        (input, output) => bail!(
            "cannot convert {} input to {} output; run `icopack --help` for the supported combinations",
            input.label(),
            output.label()
        ),
    };
}

/// Terminal progress bar sink.
struct CliProgress {
    enabled: bool,
    force: bool,
    bar: Option<ProgressBar>,
    last_total: Option<u32>,
    last_stage: Option<Stage>,
}

impl CliProgress {
    fn new(mode: ProgressMode) -> Self {
        let enabled = match mode {
            ProgressMode::Auto => std::io::stderr().is_terminal(),
            ProgressMode::Always => true,
            ProgressMode::Never => false,
        };
        return Self {
            enabled,
            force: mode == ProgressMode::Always,
            bar: None,
            last_total: None,
            last_stage: None,
        };
    }

    fn bar_style() -> ProgressStyle {
        return ProgressStyle::with_template(
            "{msg} [{wide_bar:.cyan/blue}] {percent}% ({pos}/{len})",
        )
        .expect("valid progress template")
        .progress_chars("=>-");
    }

    fn spinner_style() -> ProgressStyle {
        return ProgressStyle::with_template("{spinner:.cyan} {msg} ({pos})")
            .expect("valid spinner template")
            .tick_chars("|/-\\ ");
    }
}

impl ProgressSink for CliProgress {
    fn update(&mut self, event: &ProgressEvent) {
        if !self.enabled {
            return;
        }
        let bar = self.bar.get_or_insert_with(|| {
            if self.force {
                ProgressBar::with_draw_target(
                    None,
                    ProgressDrawTarget::term_like_with_hz(
                        Box::new(console::Term::buffered_stderr()),
                        20,
                    ),
                )
            } else {
                ProgressBar::new(0)
            }
        });
        if self.last_total != event.total || self.last_stage != Some(event.stage) {
            match event.total.filter(|total| *total > 0) {
                Some(total) => {
                    bar.set_position(0);
                    bar.set_style(Self::bar_style());
                    bar.set_length(u64::from(total));
                }
                None => {
                    bar.set_style(Self::spinner_style());
                }
            }
            self.last_total = event.total;
            self.last_stage = Some(event.stage);
        }
        bar.set_message(format!("{}: {}", event.stage.as_str(), event.label));
        bar.set_position(u64::from(event.done));
        if event.total.is_none() {
            bar.tick();
        }
    }

    fn warning(&mut self, message: &str) {
        if let Some(bar) = &self.bar {
            bar.suspend(|| eprintln!("warning: {message}"));
        } else {
            eprintln!("warning: {message}");
        }
    }
}

impl Drop for CliProgress {
    fn drop(&mut self) {
        if let Some(bar) = self.bar.take() {
            bar.finish_and_clear();
        }
    }
}

/// Sniff the input by magic bytes, then fall back to the extension.
pub fn detect_input(path: &Path) -> Result<InputKind> {
    let metadata =
        fs::metadata(path).with_context(|| format!("cannot access {}", path.display()))?;
    if metadata.is_dir() {
        return Ok(InputKind::Dir);
    }
    ensure!(
        metadata.is_file(),
        "{} is neither a file nor a folder",
        path.display()
    );

    let mut file = fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut head = [0u8; 1024];
    let read = file
        .read(&mut head)
        .with_context(|| format!("reading {}", path.display()))?;
    let head = &head[..read];

    if let Some(format) = imageio::sniff(head) {
        return Ok(match format {
            imageio::ImageFormat::Png => InputKind::Png,
            _ => InputKind::Image,
        });
    }
    if head.len() >= 6 && head[..4] == [0, 0, 1, 0] {
        return Ok(InputKind::Ico);
    }
    if head.len() >= 6 && head[..4] == [0, 0, 2, 0] {
        bail!(
            "{} is a Windows cursor (.cur); only icons are supported",
            path.display()
        );
    }
    if head.starts_with(&[0x1f, 0x8b]) {
        return Ok(InputKind::Svg);
    }
    if head
        .windows(4)
        .any(|window| window.eq_ignore_ascii_case(b"<svg"))
    {
        return Ok(InputKind::Svg);
    }

    return match path
        .extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("svg" | "svgz") => Ok(InputKind::Svg),
        Some("ico") => Ok(InputKind::Ico),
        Some("png") => Ok(InputKind::Png),
        Some("jpg" | "jpeg") => Ok(InputKind::Image),
        Some("gif") => Ok(InputKind::Image),
        Some("webp") => Ok(InputKind::Image),
        Some(other) => bail!(
            "cannot read {}: unknown input type .{other} (expected .svg, .svgz, .ico, .png, .jpg, .jpeg, .gif, .webp, or a folder)",
            path.display()
        ),
        None => bail!(
            "cannot read {}: unknown input type (expected .svg, .svgz, .ico, .png, .jpg, .jpeg, .gif, .webp, or a folder)",
            path.display()
        ),
    };
}

/// Decide whether the output is a file format or a folder.
pub fn classify_output(path: &Path) -> Result<OutputKind> {
    if path.is_dir() {
        return Ok(OutputKind::Dir);
    }
    let text = path.to_string_lossy();
    if text.ends_with('/') || text.ends_with('\\') {
        return Ok(OutputKind::Dir);
    }

    let extension = path
        .extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase);
    return match extension.as_deref() {
        Some("ico") => Ok(OutputKind::Ico),
        Some("icns") => Ok(OutputKind::Icns),
        Some("png") => Ok(OutputKind::Png),
        Some(other) => {
            bail!("unsupported output extension .{other}; use .ico, .icns, .png, or a folder")
        }
        None if path.exists() => bail!(
            "{} has no extension; use .ico, .icns, .png, or a folder path",
            path.display()
        ),
        None => Ok(OutputKind::Dir),
    };
}

/// Pick the default output for an input when the user omitted it.
pub fn default_output(input: &Path, kind: InputKind) -> PathBuf {
    return match kind {
        InputKind::Svg | InputKind::Png | InputKind::Image | InputKind::Dir => {
            input.with_extension("ico")
        }
        InputKind::Ico => input.with_extension(""),
    };
}

fn validate_options(cli: &Cli, input: InputKind, output: OutputKind) -> Result<()> {
    if cli.options.win_profile.is_some() {
        ensure!(
            input == InputKind::Svg && matches!(output, OutputKind::Ico | OutputKind::Dir),
            "--win-profile only applies to .ico or bundle output"
        );
    }
    if cli.options.mac_profile.is_some() {
        ensure!(
            input == InputKind::Svg && matches!(output, OutputKind::Icns | OutputKind::Dir),
            "--mac-profile only applies to .icns or bundle output"
        );
    }

    if let Some(size) = cli.options.size {
        ensure!(size > 0, "--size must be greater than 0");
        ensure!(
            input == InputKind::Svg && output == OutputKind::Png,
            "--size only applies to SVG -> .png output; use --sizes for icons and bundles"
        );
    }

    if let Some(sizes) = &cli.options.sizes {
        ensure!(!sizes.is_empty(), "--sizes must not be empty");
        ensure!(
            sizes.iter().all(|&size| size > 0),
            "--sizes values must be greater than 0"
        );
        match (input, output) {
            (InputKind::Svg, OutputKind::Ico | OutputKind::Dir) => validate_ico_sizes(sizes)?,
            (InputKind::Svg, OutputKind::Icns) => validate_icns_sizes(sizes)?,
            (InputKind::Svg, OutputKind::Png) => {
                bail!("--sizes is for icon or bundle output; use --size for a single PNG")
            }
            _ => bail!(
                "--sizes only applies to SVG input; sizes for folders and ICOs come from the image pixels"
            ),
        }
    }
    return Ok(());
}

fn svg_to_ico(
    input: &Path,
    output: &Path,
    options: &ConvertOptions,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<CommandReport> {
    let sizes = options.ico_sizes()?;
    let svg = SvgDocument::from_path(input)?;
    let artifacts = svg.render_pngs_with(&sizes, optimize, progress)?;
    let images: Vec<IcoImage> = artifacts
        .into_iter()
        .map(|artifact| IcoImage {
            width: artifact.size,
            height: artifact.size,
            png: artifact.png,
        })
        .collect();
    let count = images.len();
    progress.check_cancelled()?;
    progress.update(
        Stage::Writing,
        0,
        Some(1),
        format!("writing {}", output.display()),
    );
    let bytes = ico::write(output, &images)?;
    progress.update(Stage::Writing, 1, Some(1), "wrote ICO");
    let mut report = CommandReport::default();
    report.lines.push(format!(
        "wrote {} ({count} sizes, {}, {})",
        output.display(),
        icopack_core::format_bytes(bytes),
        optimize.mode().label()
    ));
    report
        .lines
        .push(format!("  sizes: {}", join_sizes(&sizes)));
    return Ok(report);
}

fn svg_to_icns(
    input: &Path,
    output: &Path,
    options: &ConvertOptions,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<CommandReport> {
    let sizes = options.icns_sizes()?;
    let svg = SvgDocument::from_path(input)?;
    let artifacts = svg.render_pngs_with(&sizes, optimize, progress)?;
    let pngs: BTreeMap<u32, Vec<u8>> = artifacts
        .into_iter()
        .map(|artifact| (artifact.size, artifact.png))
        .collect();
    let count = pngs.len();
    progress.check_cancelled()?;
    progress.update(
        Stage::Writing,
        0,
        Some(1),
        format!("writing {}", output.display()),
    );
    let bytes = icns::write(output, &pngs)?;
    progress.update(Stage::Writing, 1, Some(1), "wrote ICNS");
    let mut report = CommandReport::default();
    report.lines.push(format!(
        "wrote {} ({count} sizes, {}, {})",
        output.display(),
        icopack_core::format_bytes(bytes),
        optimize.mode().label()
    ));
    report
        .lines
        .push(format!("  sizes: {}", join_sizes(&sizes)));
    return Ok(report);
}

fn svg_to_png(
    input: &Path,
    output: &Path,
    size: u32,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<CommandReport> {
    ensure!(size > 0, "--size must be greater than 0");
    let svg = SvgDocument::from_path(input)?;
    let png = svg.render_png_with(size, optimize, progress)?;
    progress.check_cancelled()?;
    progress.update(
        Stage::Writing,
        0,
        Some(1),
        format!("writing {}", output.display()),
    );
    let bytes = write_bytes(output, &png)?;
    progress.update(Stage::Writing, 1, Some(1), "wrote PNG");
    let mut report = CommandReport::default();
    report.lines.push(format!(
        "wrote {} ({size}x{size}, {}, {})",
        output.display(),
        icopack_core::format_bytes(bytes),
        optimize.mode().label()
    ));
    return Ok(report);
}

fn bundle(
    input: &Path,
    output: &Path,
    options: &ConvertOptions,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<CommandReport> {
    let base = input
        .file_stem()
        .and_then(OsStr::to_str)
        .filter(|stem| !stem.is_empty())
        .unwrap_or("icon");
    let svg = SvgDocument::from_path(input)?;
    let ico_sizes = options.ico_sizes()?;
    let icns_sizes = options.bundle_icns_sizes()?;
    let bundle_report = bundle::write_with(
        &svg,
        output,
        base,
        &ico_sizes,
        &icns_sizes,
        optimize,
        progress,
    )?;
    let total_files = bundle_report.pngs.len() + 2;
    let mut report = CommandReport::default();
    report.lines.push(format!(
        "wrote {} ({total_files} files, {}, {})",
        output.display(),
        icopack_core::format_bytes(bundle_report.total_bytes),
        optimize.mode().label()
    ));
    report
        .lines
        .push(format!("  {}", bundle_report.ico.display()));
    report
        .lines
        .push(format!("  {}", bundle_report.icns.display()));
    report.lines.push(format!(
        "  {} PNGs ({})",
        bundle_report.pngs.len(),
        join_sizes(&bundle_report.sizes)
    ));
    return Ok(report);
}

fn extract(
    input: &Path,
    output: &Path,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<CommandReport> {
    let extract_report = ico::extract_with(input, output, optimize, progress)?;
    let mut report = CommandReport::default();
    report.lines.push(format!(
        "extracted {} PNGs into {} ({}, {})",
        extract_report.files.len(),
        output.display(),
        icopack_core::format_bytes(extract_report.total_bytes),
        optimize.mode().label()
    ));
    for file in &extract_report.files {
        report.lines.push(format!(
            "  {:>3}x{:<3} {:>9}  {}",
            file.width,
            file.height,
            icopack_core::format_bytes(file.bytes),
            file.path
                .file_name()
                .map(OsStr::to_string_lossy)
                .unwrap_or_default()
        ));
    }
    return Ok(report);
}

fn pack_folder(
    input: &Path,
    output: &Path,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<CommandReport> {
    let pack_report = ico::pack_folder_with(input, output, optimize, progress)?;
    return Ok(pack_report_lines(output, &pack_report, optimize));
}

fn pack_image(
    input: &Path,
    output: &Path,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<CommandReport> {
    let pack_report = ico::pack_image_with(input, output, optimize, progress)?;
    return Ok(pack_report_lines(output, &pack_report, optimize));
}

fn repack(
    input: &Path,
    output: &Path,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<CommandReport> {
    let pack_report = ico::repack_with(input, output, optimize, progress)?;
    return Ok(pack_report_lines(output, &pack_report, optimize));
}

fn ico_to_png(
    input: &Path,
    output: &Path,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<CommandReport> {
    progress.update(
        Stage::Reading,
        0,
        None,
        format!("reading {}", input.display()),
    );
    let images = ico::read(input)?;
    ensure!(
        images.len() == 1,
        "{} contains {} images; extract to a folder instead (for example `icopack {} png/`)",
        input.display(),
        images.len(),
        input.display()
    );
    let image = &images[0];
    progress.update(Stage::Optimizing, 0, Some(1), "optimizing PNG");
    let png = optimize.process_with_cancel(&image.png, progress.cancel_token())?;
    progress.update(
        Stage::Writing,
        0,
        Some(1),
        format!("writing {}", output.display()),
    );
    let bytes = write_bytes(output, &png)?;
    progress.update(Stage::Writing, 1, Some(1), "wrote PNG");
    let mut report = CommandReport::default();
    report.lines.push(format!(
        "wrote {} ({}x{}, {}, {})",
        output.display(),
        image.width,
        image.height,
        icopack_core::format_bytes(bytes),
        optimize.mode().label()
    ));
    return Ok(report);
}

fn image_to_png(
    input: &Path,
    output: &Path,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<CommandReport> {
    progress.update(
        Stage::Reading,
        0,
        None,
        format!("reading {}", input.display()),
    );
    let decoded = imageio::decode_path(input)?;
    progress.update(Stage::Optimizing, 0, Some(1), "converting image to PNG");
    let png = pngio::encode_rgba(&decoded.image)?;
    let optimized = optimize.process_with_cancel(&png, progress.cancel_token())?;
    progress.update(
        Stage::Writing,
        0,
        Some(1),
        format!("writing {}", output.display()),
    );
    let bytes = write_bytes(output, &optimized)?;
    progress.update(Stage::Writing, 1, Some(1), "wrote PNG");
    let mut report = CommandReport::default();
    report.lines.push(format!(
        "wrote {} ({}x{}, {}, {})",
        output.display(),
        decoded.image.width,
        decoded.image.height,
        icopack_core::format_bytes(bytes),
        optimize.mode().label()
    ));
    if decoded.animated {
        report.warnings.push(format!(
            "{} is animated; used the first frame",
            input.display()
        ));
    }
    return Ok(report);
}

fn optimize_png(
    input: &Path,
    output: &Path,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<CommandReport> {
    progress.update(
        Stage::Reading,
        0,
        None,
        format!("reading {}", input.display()),
    );
    let data = fs::read(input).with_context(|| format!("reading {}", input.display()))?;
    progress.update(Stage::Optimizing, 0, Some(1), "optimizing PNG");
    let optimized = optimize.process_with_cancel(&data, progress.cancel_token())?;
    progress.update(
        Stage::Writing,
        0,
        Some(1),
        format!("writing {}", output.display()),
    );
    let bytes = write_bytes(output, &optimized)?;
    progress.update(Stage::Writing, 1, Some(1), "wrote PNG");
    let mut report = CommandReport::default();
    report.lines.push(format!(
        "wrote {} ({} -> {}, {})",
        output.display(),
        icopack_core::format_bytes(data.len() as u64),
        icopack_core::format_bytes(bytes),
        optimize.mode().label()
    ));
    return Ok(report);
}

fn pack_report_lines(output: &Path, report: &ico::PackReport, optimize: Optimize) -> CommandReport {
    let mut result = CommandReport::default();
    result.warnings.extend(report.warnings.iter().cloned());
    result.lines.push(format!(
        "wrote {} ({} entries, {}, {})",
        output.display(),
        report.entries.len(),
        icopack_core::format_bytes(report.file_bytes),
        optimize.mode().label()
    ));
    for entry in &report.entries {
        result.lines.push(format!(
            "  {:>3}x{:<3} {:>9}  <- {}",
            entry.width,
            entry.height,
            icopack_core::format_bytes(entry.bytes),
            entry
                .source
                .file_name()
                .map(OsStr::to_string_lossy)
                .unwrap_or_default()
        ));
    }
    return result;
}

fn join_sizes(sizes: &[u32]) -> String {
    return sizes
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_outputs_are_predictable() {
        assert_eq!(
            default_output(Path::new("assets/icon.svg"), InputKind::Svg),
            PathBuf::from("assets/icon.ico")
        );
        assert_eq!(
            default_output(Path::new("assets/icon.ico"), InputKind::Ico),
            PathBuf::from("assets/icon")
        );
        assert_eq!(
            default_output(Path::new("assets/icons"), InputKind::Dir),
            PathBuf::from("assets/icons.ico")
        );
        assert_eq!(
            default_output(Path::new("assets/icons/"), InputKind::Dir),
            PathBuf::from("assets/icons.ico")
        );
    }

    #[test]
    fn output_kind_uses_extension_or_folder_shape() {
        assert_eq!(
            classify_output(Path::new("out.ico")).unwrap(),
            OutputKind::Ico
        );
        assert_eq!(
            classify_output(Path::new("out.icns")).unwrap(),
            OutputKind::Icns
        );
        assert_eq!(
            classify_output(Path::new("out.png")).unwrap(),
            OutputKind::Png
        );
        assert_eq!(classify_output(Path::new("out")).unwrap(), OutputKind::Dir);
        assert_eq!(classify_output(Path::new("out/")).unwrap(), OutputKind::Dir);
        assert!(classify_output(Path::new("out.jpg")).is_err());
    }

    #[test]
    fn detects_input_by_content_even_with_a_wrong_extension() {
        let directory = crate::test_support::TempDir::new();
        let path = directory.path().join("actually-a-svg.png");
        fs::write(
            &path,
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>"#,
        )
        .unwrap();
        assert_eq!(detect_input(&path).unwrap(), InputKind::Svg);
    }

    #[test]
    fn detects_svgz_by_extension_and_gzip_magic() {
        let directory = crate::test_support::TempDir::new();
        let by_extension = directory.path().join("icon.svgz");
        fs::write(&by_extension, b"not a real gzip body").unwrap();
        assert_eq!(detect_input(&by_extension).unwrap(), InputKind::Svg);

        let by_magic = directory.path().join("compressed.data");
        fs::write(&by_magic, [0x1f, 0x8b, 0x08, 0x00]).unwrap();
        assert_eq!(detect_input(&by_magic).unwrap(), InputKind::Svg);
    }

    #[test]
    fn detects_raster_image_formats() {
        let directory = crate::test_support::TempDir::new();
        let cases: [(&str, &[u8]); 3] = [
            ("photo.jpg", &[0xff, 0xd8, 0xff, 0xe0]),
            ("anim.gif", b"GIF89a"),
            ("photo.webp", b"RIFF0000WEBP"),
        ];
        for (name, bytes) in cases {
            let path = directory.path().join(name);
            fs::write(&path, bytes).unwrap();
            assert_eq!(detect_input(&path).unwrap(), InputKind::Image, "{name}");
        }
    }

    #[test]
    fn size_option_is_rejected_for_icons() {
        let cli = Cli {
            input: PathBuf::from("icon.svg"),
            output: Some(PathBuf::from("icon.ico")),
            progress: crate::cli::ProgressMode::Auto,
            options: crate::cli::ConvertOptions {
                sizes: None,
                size: Some(512),
                win_profile: None,
                mac_profile: None,
                zopfli: false,
                fast: false,
                no_optimize: false,
            },
        };
        assert!(validate_options(&cli, InputKind::Svg, OutputKind::Ico).is_err());
    }

    #[test]
    fn size_option_is_rejected_for_non_svg_png_output() {
        let cli = Cli {
            input: PathBuf::from("icon.png"),
            output: Some(PathBuf::from("out.png")),
            progress: crate::cli::ProgressMode::Auto,
            options: crate::cli::ConvertOptions {
                sizes: None,
                size: Some(512),
                win_profile: None,
                mac_profile: None,
                zopfli: false,
                fast: false,
                no_optimize: false,
            },
        };
        assert!(validate_options(&cli, InputKind::Png, OutputKind::Png).is_err());
    }

    #[test]
    fn win_profile_requires_ico_or_bundle_output() {
        let cli = Cli {
            input: PathBuf::from("icon.svg"),
            output: Some(PathBuf::from("icon.icns")),
            progress: crate::cli::ProgressMode::Auto,
            options: crate::cli::ConvertOptions {
                sizes: None,
                size: None,
                win_profile: Some(crate::profiles::WinProfile::Modern),
                mac_profile: None,
                zopfli: false,
                fast: false,
                no_optimize: false,
            },
        };
        assert!(validate_options(&cli, InputKind::Svg, OutputKind::Icns).is_err());
    }

    #[test]
    fn mac_profile_requires_icns_or_bundle_output() {
        let cli = Cli {
            input: PathBuf::from("icon.svg"),
            output: Some(PathBuf::from("icon.ico")),
            progress: crate::cli::ProgressMode::Auto,
            options: crate::cli::ConvertOptions {
                sizes: None,
                size: None,
                win_profile: None,
                mac_profile: Some(crate::profiles::MacProfile::Extended),
                zopfli: false,
                fast: false,
                no_optimize: false,
            },
        };
        assert!(validate_options(&cli, InputKind::Svg, OutputKind::Ico).is_err());
    }

    #[test]
    fn sizes_are_rejected_for_folder_input() {
        let cli = Cli {
            input: PathBuf::from("pngs"),
            output: Some(PathBuf::from("icon.ico")),
            progress: crate::cli::ProgressMode::Auto,
            options: crate::cli::ConvertOptions {
                sizes: Some(vec![16, 32]),
                size: None,
                win_profile: None,
                mac_profile: None,
                zopfli: false,
                fast: false,
                no_optimize: false,
            },
        };
        assert!(validate_options(&cli, InputKind::Dir, OutputKind::Ico).is_err());
    }
}
