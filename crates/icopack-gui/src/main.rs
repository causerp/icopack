//! icopack GUI entry point.
//!
//! Hybrid dispatch mirrors discforge:
//! - no arguments, or `--gui` alone: open the window;
//! - `--gui` plus CLI arguments: open the window prefilled, do not run;
//! - arguments without `--gui`: behave exactly like the CLI.

// The codebase uses explicit `return` for early exits; this is a style choice.
#![allow(clippy::needless_return)]
// Release Windows builds are GUI binaries: do not open a console window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod config;
mod fonts;
mod i18n;
mod icons;
mod preview;
mod theme;
mod worker;

use std::ffi::OsString;
use std::path::PathBuf;

use clap::Parser;
use eframe::egui;
use icopack_cli::cli::{Cli, ConvertOptions};
use icopack_core::{RgbaImage, SvgDocument};

use app::{App, Prefill};
use config::Config;

const APP_ICON_SVG: &[u8] = include_bytes!("../../../assets/icon.svg");

fn main() -> eframe::Result<()> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let gui_flag = args.iter().any(|arg| arg == "--gui");
    if args.is_empty() || gui_flag {
        let cleaned: Vec<OsString> = args
            .iter()
            .filter(|arg| arg.as_os_str() != "--gui")
            .cloned()
            .collect();
        let prefill = match prefill_from_args(&cleaned) {
            Ok(prefill) => prefill,
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(2);
            }
        };
        return gui_main(prefill);
    }
    #[cfg(windows)]
    attach_parent_console();
    std::process::exit(cli_main(&args));
}

/// A release GUI binary has the Windows GUI subsystem, so it has no console
/// even when started from `cmd.exe`/PowerShell. Reattach to the parent console
/// before delegating to the CLI, otherwise help and diagnostics are lost.
#[cfg(windows)]
fn attach_parent_console() {
    use std::ffi::c_void;
    use std::fs::OpenOptions;
    use std::os::windows::io::AsRawHandle;

    type Handle = *mut c_void;

    const ATTACH_PARENT_PROCESS: u32 = 0xffff_ffff;
    const STD_OUTPUT_HANDLE: u32 = 0xffff_fff5;
    const STD_ERROR_HANDLE: u32 = 0xffff_fff4;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
        fn SetStdHandle(which: u32, handle: Handle) -> i32;
    }

    // If this fails, the process either has no parent console or is already
    // attached; in both cases leave the inherited handles alone.
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
        return;
    }

    for (which, name) in [
        (STD_OUTPUT_HANDLE, "CONOUT$"),
        (STD_ERROR_HANDLE, "CONOUT$"),
    ] {
        let Ok(file) = OpenOptions::new().write(true).open(name) else {
            continue;
        };
        // Keep the handle open for the process lifetime; Rust's stdio uses
        // whichever handle is current when it first writes.
        unsafe {
            SetStdHandle(which, file.as_raw_handle().cast());
        }
        std::mem::forget(file);
    }
}

/// GUI prefill parser: unlike the CLI parser, source and output are optional
/// so flags alone can populate the window.
#[derive(Debug, Parser)]
#[command(
    name = "icopack-gui",
    version,
    about = "GUI for icopack (pass --gui to open it with flags prefilled)"
)]
struct GuiCli {
    /// Input: .svg, .svgz, .ico, .png, .jpg, .jpeg, .gif, .webp, or a folder of PNGs
    #[arg(value_name = "INPUT")]
    input: Option<PathBuf>,

    /// Output: .ico, .icns, .png, or a folder
    #[arg(value_name = "OUTPUT")]
    output: Option<PathBuf>,

    #[command(flatten)]
    options: ConvertOptions,
}

fn prefill_from_args(args: &[OsString]) -> Result<Prefill, String> {
    if args.is_empty() {
        return Ok(Prefill::default());
    }
    let cli = <GuiCli as clap::Parser>::try_parse_from(
        std::iter::once(OsString::from("icopack-gui")).chain(args.iter().cloned()),
    )
    .map_err(|error| error.to_string())?;
    return Ok(Prefill {
        source: cli.input,
        output: cli.output,
        options: cli.options,
    });
}

fn cli_main(args: &[OsString]) -> i32 {
    let parsed = <Cli as clap::Parser>::try_parse_from(
        std::iter::once(OsString::from("icopack")).chain(args.iter().cloned()),
    );
    return match parsed {
        Ok(cli) => match icopack_cli::run::run(cli) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("error: {error:#}");
                1
            }
        },
        Err(error) => {
            let _ = error.print();
            if error.use_stderr() { 2 } else { 0 }
        }
    };
}

fn gui_main(prefill: Prefill) -> eframe::Result<()> {
    let config = Config::load();
    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id("icopack")
        .with_inner_size([1100.0, 760.0])
        .with_min_inner_size([900.0, 620.0]);
    if let Some(position) = config.window_position {
        viewport = viewport.with_position(position);
    }
    if let Some(icon) = app_icon_data() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    #[cfg(target_os = "linux")]
    let mut options = options;
    #[cfg(target_os = "linux")]
    {
        // winit 0.30 has no Wayland drag-and-drop. Prefer X11 when an X
        // display is available (including XWayland under Wayland).
        if std::env::var_os("DISPLAY").is_some() {
            options.event_loop_builder = Some(Box::new(|builder| {
                use winit::platform::x11::EventLoopBuilderExtX11;
                builder.with_x11();
            }));
        }
    }
    eframe::run_native(
        "icopack",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc, prefill)))),
    )
}

pub(crate) fn app_icon_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let image = render_app_icon(128).ok()?;
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [image.width as usize, image.height as usize],
        &image.data,
    );
    return Some(ctx.load_texture("icopack-header-icon", color, egui::TextureOptions::LINEAR));
}

fn app_icon_data() -> Option<egui::IconData> {
    let image = render_app_icon(256).ok()?;
    return Some(egui::IconData {
        rgba: image.data,
        width: image.width,
        height: image.height,
    });
}

fn render_app_icon(side: u32) -> Result<RgbaImage, String> {
    let svg = SvgDocument::parse(APP_ICON_SVG).map_err(|error| format!("{error:#}"))?;
    return svg.render_rgba(side).map_err(|error| format!("{error:#}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn args(items: &[&str]) -> Vec<OsString> {
        return items.iter().map(OsString::from).collect();
    }

    #[test]
    fn empty_args_open_an_empty_window() {
        let prefill = prefill_from_args(&[]).unwrap();
        assert!(prefill.source.is_none());
        assert!(prefill.output.is_none());
    }

    #[test]
    fn options_only_flags_also_prefill() {
        let prefill = prefill_from_args(&args(&[
            "--win-profile",
            "modern",
            "--mac-profile",
            "extended",
            "--fast",
        ]))
        .unwrap();
        assert!(prefill.source.is_none());
        assert!(prefill.output.is_none());
        assert_eq!(
            prefill.options.win_profile,
            Some(icopack_cli::profiles::WinProfile::Modern)
        );
        assert_eq!(
            prefill.options.mac_profile,
            Some(icopack_cli::profiles::MacProfile::Extended)
        );
        assert!(prefill.options.fast);
    }

    #[test]
    fn cli_args_prefill_source_output_and_options() {
        let prefill = prefill_from_args(&args(&[
            "icon.svg",
            "dist/",
            "--win-profile",
            "modern",
            "--sizes",
            "16,32",
            "--fast",
        ]))
        .unwrap();
        assert_eq!(prefill.source.unwrap(), PathBuf::from("icon.svg"));
        assert_eq!(prefill.output.unwrap(), PathBuf::from("dist/"));
        assert_eq!(
            prefill.options.win_profile,
            Some(icopack_cli::profiles::WinProfile::Modern)
        );
        assert_eq!(prefill.options.sizes, Some(vec![16, 32]));
        assert!(prefill.options.fast);
    }
}
