//! SVG parsing and rasterization.
//!
//! The document is parsed once and rendered at every requested size. System
//! fonts are loaded so `<text>` works (the project icon relies on it).

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg;

use crate::optimize::Optimize;
use crate::pngio::{self, RgbaImage};
use crate::progress::{Progress, Stage};

/// One rendered size, ready to embed in a container.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PngArtifact {
    /// Square side length in pixels.
    pub size: u32,
    /// Optimized PNG bytes.
    pub png: Vec<u8>,
}

/// A parsed SVG document.
pub struct SvgDocument {
    tree: usvg::Tree,
}

impl SvgDocument {
    /// Parse SVG bytes.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut options = usvg::Options::default();
        configure_fonts(&mut options);
        let tree = usvg::Tree::from_data(data, &options).context("parsing SVG")?;
        return Ok(Self { tree });
    }

    /// Read and parse an SVG file.
    pub fn from_path(path: &Path) -> Result<Self> {
        let data = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        return Self::parse(&data).with_context(|| format!("parsing {}", path.display()));
    }

    /// The intrinsic SVG size in user units.
    pub fn size(&self) -> (f32, f32) {
        let size = self.tree.size();
        return (size.width(), size.height());
    }

    /// Render into a transparent `side` x `side` canvas, fitting and centering
    /// the artwork.
    pub fn render_rgba(&self, side: u32) -> Result<RgbaImage> {
        ensure!(side > 0, "render size must be greater than 0");
        let (width, height) = self.size();
        ensure!(
            width > 0.0 && height > 0.0,
            "SVG has a zero width or height"
        );

        let mut pixmap = Pixmap::new(side, side).context("could not allocate render pixmap")?;
        let target = side as f32;
        let scale = (target / width).min(target / height);
        let dx = (target - width * scale) / 2.0;
        let dy = (target - height * scale) / 2.0;
        let transform = Transform::from_scale(scale, scale).post_translate(dx, dy);
        resvg::render(&self.tree, transform, &mut pixmap.as_mut());
        return Ok(RgbaImage::from_pixmap(&pixmap));
    }

    /// Render and optimize one PNG.
    pub fn render_png(&self, side: u32, optimize: Optimize) -> Result<Vec<u8>> {
        return self.render_png_with(side, optimize, &mut Progress::quiet());
    }

    /// Render and optimize one PNG, reporting progress.
    pub fn render_png_with(
        &self,
        side: u32,
        optimize: Optimize,
        progress: &mut Progress,
    ) -> Result<Vec<u8>> {
        progress.check_cancelled()?;
        progress.update(
            Stage::Rendering,
            0,
            Some(1),
            format!("rendering {side}x{side}"),
        );
        let image = self.render_rgba(side)?;
        progress.update(
            Stage::Rendering,
            1,
            Some(1),
            format!("rendered {side}x{side}"),
        );
        progress.check_cancelled()?;
        progress.update(
            Stage::Optimizing,
            0,
            Some(1),
            format!("optimizing {side}x{side} ({})", optimize.mode().label()),
        );
        let png = pngio::encode_rgba(&image)?;
        let png = optimize.process_with_cancel(&png, progress.cancel_token())?;
        progress.update(
            Stage::Optimizing,
            1,
            Some(1),
            format!("optimized {side}x{side}"),
        );
        return Ok(png);
    }

    /// Render and optimize a set of PNGs, sorted and deduplicated by size.
    pub fn render_pngs(&self, sizes: &[u32], optimize: Optimize) -> Result<Vec<PngArtifact>> {
        return self.render_pngs_with(sizes, optimize, &mut Progress::quiet());
    }

    /// Render and optimize a set of PNGs, reporting progress.
    pub fn render_pngs_with(
        &self,
        sizes: &[u32],
        optimize: Optimize,
        progress: &mut Progress,
    ) -> Result<Vec<PngArtifact>> {
        let sizes = crate::normalize_sizes(sizes)?;
        let total = sizes.len() as u32;
        let mut artifacts = Vec::with_capacity(sizes.len());
        for (index, size) in sizes.iter().copied().enumerate() {
            progress.check_cancelled()?;
            progress.update(
                Stage::Rendering,
                index as u32,
                Some(total),
                format!("rendering {size}x{size}"),
            );
            let image = self.render_rgba(size)?;
            progress.update(
                Stage::Rendering,
                index as u32 + 1,
                Some(total),
                format!("rendered {size}x{size}"),
            );
            progress.check_cancelled()?;
            progress.update(
                Stage::Optimizing,
                index as u32,
                Some(total),
                format!("optimizing {size}x{size} ({})", optimize.mode().label()),
            );
            let png = pngio::encode_rgba(&image)?;
            let png = optimize.process_with_cancel(&png, progress.cancel_token())?;
            progress.update(
                Stage::Optimizing,
                index as u32 + 1,
                Some(total),
                format!("optimized {size}x{size}"),
            );
            artifacts.push(PngArtifact { size, png });
        }
        return Ok(artifacts);
    }
}

/// Load system fonts and make the generic CSS families resolve on systems
/// where fontconfig is unavailable or incomplete.
///
/// `fontdb` defaults generic families to Windows font names ("Arial",
/// "Times New Roman", ...). On a minimal Linux container those faces do not
/// exist, so an SVG using `sans-serif` would silently lose its text. Resolve
/// each generic family to a real installed face instead.
fn configure_fonts(options: &mut usvg::Options<'_>) {
    let db = options.fontdb_mut();
    db.load_system_fonts();

    let families: HashSet<String> = db
        .faces()
        .flat_map(|face| face.families.iter().map(|(name, _)| name.clone()))
        .collect();

    let mut default_family = "sans-serif".to_owned();
    if let Some(name) = pick_family(
        &families,
        &[
            "Arial",
            "Helvetica",
            "DejaVu Sans",
            "Liberation Sans",
            "Noto Sans",
            "Segoe UI",
            "Roboto",
            "Ubuntu",
        ],
    ) {
        db.set_sans_serif_family(name);
        default_family = name.to_owned();
    }
    if let Some(name) = pick_family(
        &families,
        &[
            "Times New Roman",
            "Times",
            "DejaVu Serif",
            "Liberation Serif",
            "Noto Serif",
            "Georgia",
        ],
    ) {
        db.set_serif_family(name);
    }
    if let Some(name) = pick_family(
        &families,
        &[
            "Courier New",
            "Courier",
            "DejaVu Sans Mono",
            "Liberation Mono",
            "Noto Sans Mono",
            "Consolas",
            "Menlo",
        ],
    ) {
        db.set_monospace_family(name);
    }

    // Icons are not documents: a sans-serif default is more useful than
    // "Times New Roman" when an SVG omits font-family. Prefer a concrete
    // installed family so the default resolves even without fontconfig.
    options.font_family = default_family;
}

fn pick_family<'a>(families: &HashSet<String>, candidates: &[&'a str]) -> Option<&'a str> {
    return candidates
        .iter()
        .copied()
        .find(|name| families.contains(*name));
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED_SQUARE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#ff0000"/></svg>"##;
    const WIDE_RED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"><rect width="20" height="10" fill="#ff0000"/></svg>"##;

    #[test]
    fn renders_a_solid_square() {
        let svg = SvgDocument::parse(RED_SQUARE.as_bytes()).unwrap();
        let image = svg.render_rgba(8).unwrap();
        assert_eq!((image.width, image.height), (8, 8));
        for pixel in image.data.as_chunks::<4>().0 {
            assert_eq!(pixel, &[255, 0, 0, 255]);
        }
    }

    #[test]
    fn centers_non_square_artwork_with_transparent_padding() {
        let svg = SvgDocument::parse(WIDE_RED.as_bytes()).unwrap();
        let image = svg.render_rgba(20).unwrap();
        assert_eq!((image.width, image.height), (20, 20));
        // The top row is padding.
        assert_eq!(image.data[..4][3], 0);
        // The middle row is artwork.
        let middle = &image.data[(10 * 20 + 10) * 4..][..4];
        assert_eq!(middle, &[255, 0, 0, 255]);
    }
}
