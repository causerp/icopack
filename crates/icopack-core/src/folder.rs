//! Shared folder scanning for `folder -> ICO` packing and GUI previews.
//!
//! The pixel dimensions decide the icon size, never the filename.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use crate::ICO_MAX_SIZE;
use crate::ico::IcoImage;
use crate::optimize::Optimize;
use crate::pngio::{self, RgbaImage};
use crate::progress::{CancelToken, Progress, Stage};

/// One PNG prepared for an ICO entry.
#[derive(Clone, Debug)]
pub struct ScannedPng {
    /// Source file.
    pub source: PathBuf,
    /// Square entry and its optimized PNG bytes.
    pub image: IcoImage,
}

/// Result of scanning a folder.
#[derive(Clone, Debug, Default)]
pub struct FolderScan {
    /// Entries sorted by size.
    pub entries: Vec<ScannedPng>,
    /// Downscale and duplicate-size warnings.
    pub warnings: Vec<String>,
}

/// Scan every top-level PNG in a folder and prepare ICO entries.
///
/// Images larger than 256 px are downscaled with a warning. Non-square images
/// are centered on a transparent square. When two files resolve to one size,
/// the later sorted filename wins and both names are reported.
pub fn scan(directory: &Path, optimize: Optimize, progress: &mut Progress) -> Result<FolderScan> {
    ensure!(
        directory.is_dir(),
        "{} is not a folder",
        directory.display()
    );
    progress.update(
        Stage::Reading,
        0,
        None,
        format!("scanning {}", directory.display()),
    );

    let mut paths = Vec::new();
    for entry in fs::read_dir(directory)
        .with_context(|| format!("reading folder {}", directory.display()))?
    {
        let entry =
            entry.with_context(|| format!("reading an entry in {}", directory.display()))?;
        let path = entry.path();
        if path.is_file() && has_png_extension(&path) {
            paths.push(path);
        }
    }
    paths.sort();

    if paths.is_empty() {
        bail!(
            "no .png files found in {}; ICO packing currently accepts PNG images",
            directory.display()
        );
    }

    let total = paths.len() as u32;
    let mut by_size: BTreeMap<u32, (PathBuf, IcoImage)> = BTreeMap::new();
    let mut warnings = Vec::new();
    for (index, path) in paths.into_iter().enumerate() {
        progress.check_cancelled()?;
        progress.update(
            Stage::Optimizing,
            index as u32,
            Some(total),
            format!("preparing {}", path.display()),
        );
        let data = fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        let image =
            pngio::decode_png(&data).with_context(|| format!("decoding {}", path.display()))?;
        let (entry, warning) = square_entry(&image, &path, optimize, progress.cancel_token())?;
        if let Some(warning) = warning {
            warnings.push(warning);
        }
        let (width, height) = (entry.width, entry.height);
        if let Some((previous, _)) = by_size.insert(width, (path.clone(), entry)) {
            warnings.push(format!(
                "{} and {} both resolve to {width}x{height}; keeping the latter",
                previous.display(),
                path.display()
            ));
        }
        progress.update(
            Stage::Optimizing,
            index as u32 + 1,
            Some(total),
            format!("prepared {}", path.display()),
        );
    }

    let entries = by_size
        .into_values()
        .map(|(source, image)| ScannedPng { source, image })
        .collect();
    progress.update(
        Stage::Reading,
        total,
        Some(total),
        format!("found {} PNGs", total),
    );
    return Ok(FolderScan { entries, warnings });
}

/// Convert one decoded image into a square ICO entry.
pub(crate) fn square_entry(
    image: &RgbaImage,
    source: &Path,
    optimize: Optimize,
    cancel: &CancelToken,
) -> Result<(IcoImage, Option<String>)> {
    let original = image.width.max(image.height);
    let side = image.square_side(ICO_MAX_SIZE);
    let warning = if original > ICO_MAX_SIZE {
        Some(format!(
            "{} is {}x{}; downscaled to {side}x{side} (ICO maximum is {ICO_MAX_SIZE})",
            source.display(),
            image.width,
            image.height
        ))
    } else {
        None
    };
    let square = image.fit_square(side)?;
    let png = pngio::encode_rgba(&square)?;
    let png = optimize.process_with_cancel(&png, cancel)?;
    return Ok((
        IcoImage {
            width: side,
            height: side,
            png,
        },
        warning,
    ));
}

fn has_png_extension(path: &Path) -> bool {
    return path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("png"));
}
