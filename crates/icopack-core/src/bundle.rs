//! One-shot multiplatform bundle: ICO, ICNS, and flat PNGs from one render pass.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::optimize::Optimize;
use crate::progress::{Progress, Stage};
use crate::svg::SvgDocument;
use crate::{BUNDLE_PNG_SIZES, icns, ico, validate_icns_sizes, validate_ico_sizes};

/// What [`write!`] produced.
#[derive(Clone, Debug)]
pub struct BundleReport {
    /// `<base>.ico`.
    pub ico: PathBuf,
    /// `<base>.icns`.
    pub icns: PathBuf,
    /// `<base>-<size>.png` files.
    pub pngs: Vec<PathBuf>,
    /// Every rendered size, in ascending order.
    pub sizes: Vec<u32>,
    /// Sum of every written file.
    pub total_bytes: u64,
}

/// Render the SVG once per unique size and write a complete bundle.
pub fn write(
    svg: &SvgDocument,
    directory: &Path,
    base: &str,
    ico_sizes: &[u32],
    icns_sizes: &[u32],
    optimize: Optimize,
) -> Result<BundleReport> {
    return write_with(
        svg,
        directory,
        base,
        ico_sizes,
        icns_sizes,
        optimize,
        &mut Progress::quiet(),
    );
}

/// Render and write a bundle, reporting progress.
pub fn write_with(
    svg: &SvgDocument,
    directory: &Path,
    base: &str,
    ico_sizes: &[u32],
    icns_sizes: &[u32],
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<BundleReport> {
    let ico_sizes = crate::normalize_sizes(ico_sizes)?;
    validate_ico_sizes(&ico_sizes)?;
    let icns_sizes = crate::normalize_sizes(icns_sizes)?;
    validate_icns_sizes(&icns_sizes)?;
    let base = if base.is_empty() { "icon" } else { base };

    // One render per size, shared by every container and the flat PNGs.
    let mut sizes: BTreeSet<u32> = BUNDLE_PNG_SIZES.iter().copied().collect();
    sizes.extend(ico_sizes.iter().copied());
    sizes.extend(icns_sizes.iter().copied());
    let sizes: Vec<u32> = sizes.into_iter().collect();
    let artifacts = svg.render_pngs_with(&sizes, optimize, progress)?;
    let by_size: BTreeMap<u32, Vec<u8>> = artifacts
        .into_iter()
        .map(|artifact| (artifact.size, artifact.png))
        .collect();

    fs::create_dir_all(directory)
        .with_context(|| format!("creating directory {}", directory.display()))?;

    let writing_total = 2 + sizes.len() as u32;
    progress.update(
        Stage::Writing,
        0,
        Some(writing_total),
        format!("writing {}", directory.display()),
    );

    let ico_path = directory.join(format!("{base}.ico"));
    let ico_images: Vec<ico::IcoImage> = ico_sizes
        .iter()
        .map(|&size| {
            let png = by_size
                .get(&size)
                .with_context(|| format!("missing render for {size}px"))?;
            return Ok(ico::IcoImage {
                width: size,
                height: size,
                png: png.clone(),
            });
        })
        .collect::<Result<_>>()?;
    progress.check_cancelled()?;
    let ico_bytes = ico::write(&ico_path, &ico_images)?;
    progress.update(
        Stage::Writing,
        1,
        Some(writing_total),
        format!("wrote {}", ico_path.display()),
    );

    let icns_path = directory.join(format!("{base}.icns"));
    let icns_pngs: BTreeMap<u32, Vec<u8>> = icns_sizes
        .iter()
        .filter_map(|&size| by_size.get(&size).map(|png| (size, png.clone())))
        .collect();
    progress.check_cancelled()?;
    let icns_bytes = icns::write(&icns_path, &icns_pngs)?;
    progress.update(
        Stage::Writing,
        2,
        Some(writing_total),
        format!("wrote {}", icns_path.display()),
    );

    let mut pngs = Vec::with_capacity(sizes.len());
    let mut total_bytes = ico_bytes + icns_bytes;
    for (index, &size) in sizes.iter().enumerate() {
        progress.check_cancelled()?;
        let png = by_size
            .get(&size)
            .with_context(|| format!("missing render for {size}px"))?;
        let path = directory.join(format!("{base}-{size}.png"));
        total_bytes += crate::write_bytes(&path, png)?;
        progress.update(
            Stage::Writing,
            3 + index as u32,
            Some(writing_total),
            format!("wrote {}", path.display()),
        );
        pngs.push(path);
    }

    return Ok(BundleReport {
        ico: ico_path,
        icns: icns_path,
        pngs,
        sizes,
        total_bytes,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIMPLE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8" fill="#336699"/></svg>"##;

    #[test]
    fn writes_ico_icns_and_pngs() {
        let directory = crate::test_support::TempDir::new();
        let svg = SvgDocument::parse(SIMPLE.as_bytes()).unwrap();
        let report = write(
            &svg,
            directory.path(),
            "app",
            crate::ICO_DEFAULT_SIZES,
            crate::ICNS_DEFAULT_SIZES,
            Optimize::off(),
        )
        .unwrap();

        assert!(report.ico.exists());
        assert!(report.icns.exists());
        assert_eq!(report.pngs.len(), BUNDLE_PNG_SIZES.len());
        assert!(directory.path().join("app-1024.png").exists());
        assert_eq!(report.sizes, BUNDLE_PNG_SIZES.to_vec());

        let images = ico::read(&report.ico).unwrap();
        assert_eq!(images.len(), crate::ICO_DEFAULT_SIZES.len());
        assert_eq!(
            images.iter().map(|image| image.width).collect::<Vec<_>>(),
            crate::ICO_DEFAULT_SIZES
        );
    }
}
