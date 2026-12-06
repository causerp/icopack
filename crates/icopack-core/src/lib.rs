//! Core rendering and icon-format engine for `icopack`.
//!
//! This crate deliberately knows nothing about `clap` or `egui`: the CLI and
//! the planned GUI both build a [`SvgDocument`], pick sizes, and write the same
//! plain data structures.

// The codebase uses explicit `return` for early exits; this is a style choice.
#![allow(clippy::needless_return)]

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

pub mod bundle;
pub mod folder;
pub mod icns;
pub mod ico;
pub mod imageio;
pub mod optimize;
pub mod pngio;
pub mod progress;
pub mod svg;

#[cfg(test)]
mod test_support;

pub use optimize::{Optimize, OptimizeMode};
pub use pngio::RgbaImage;
pub use progress::{
    CancelToken, Cancelled, NoopSink, Progress, ProgressEvent, ProgressSink, Stage,
};
pub use svg::SvgDocument;

/// Sizes written to an ICO when the caller does not choose.
///
/// These cover the common Windows shell, taskbar, Alt-Tab, and high-DPI
/// entries without carrying every intermediate size.
pub const ICO_DEFAULT_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];

/// The complete macOS app-icon set. Each size is stored once and reused for
/// the matching `@2x` slot where one exists.
pub const ICNS_DEFAULT_SIZES: &[u32] = &[16, 32, 64, 128, 256, 512, 1024];

/// PNG sizes written by the directory bundle. This is the union of the usual
/// Linux hicolor sizes and the larger sizes needed by macOS/web flows.
pub const BUNDLE_PNG_SIZES: &[u32] = &[16, 22, 24, 32, 48, 64, 96, 128, 256, 512, 1024];

/// Default side length for a single PNG output.
pub const PNG_DEFAULT_SIZE: u32 = 1024;

/// The ICO format cannot describe a dimension larger than this.
pub const ICO_MAX_SIZE: u32 = 256;

/// ICNS pixel sizes that have a standard PNG-capable OSType mapping.
pub const ICNS_SUPPORTED_SIZES: &[u32] = &[16, 18, 24, 32, 36, 48, 64, 128, 256, 512, 1024];

/// Remove duplicates and sort icon sizes, rejecting zero.
pub fn normalize_sizes(sizes: &[u32]) -> Result<Vec<u32>> {
    ensure!(!sizes.is_empty(), "no icon sizes were given");
    for &size in sizes {
        ensure!(size > 0, "icon sizes must be greater than 0");
    }
    return Ok(sizes
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect());
}

/// Write bytes to a file, creating the parent directory when needed.
pub fn write_bytes(path: &Path, bytes: &[u8]) -> Result<u64> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("creating directory {}", parent.display()))?;
    }
    fs::write(path, bytes).with_context(|| format!("writing {}", path.display()))?;
    return Ok(bytes.len() as u64);
}

/// Format a byte count in binary units.
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    let value = bytes as f64;
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    if value < MIB {
        return format!("{:.1} KiB", value / KIB);
    }
    return format!("{:.1} MiB", value / MIB);
}

/// Validate that an ICO size set is within the format limit.
pub fn validate_ico_sizes(sizes: &[u32]) -> Result<()> {
    for &size in sizes {
        if size > ICO_MAX_SIZE {
            bail!("ICO supports sizes from 1 to {ICO_MAX_SIZE} px; {size} px is too large");
        }
    }
    return Ok(());
}

/// Validate that every requested size has an ICNS mapping.
pub fn validate_icns_sizes(sizes: &[u32]) -> Result<()> {
    for &size in sizes {
        if !ICNS_SUPPORTED_SIZES.contains(&size) {
            bail!(
                "ICNS has no slot for {size} px; supported sizes are {}",
                ICNS_SUPPORTED_SIZES
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    return Ok(());
}
