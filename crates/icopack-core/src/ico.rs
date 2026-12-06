//! Windows ICO writing, reading, extraction, and folder packing.
//!
//! The container is written by hand so optimized PNG bytes are embedded
//! verbatim. Reading goes through the `ico` crate, which also understands BMP
//! entries produced by other tools.

use std::collections::BTreeSet;
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::folder;
use crate::optimize::Optimize;
use crate::progress::{Progress, Stage};
use crate::{ICO_MAX_SIZE, format_bytes, write_bytes};

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const RESOURCE_TYPE_ICON: u16 = 1;
const ICONDIR_ENTRY_LEN: u32 = 16;

/// One image in an ICO file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IcoImage {
    /// Width in pixels, 1..=256.
    pub width: u32,
    /// Height in pixels, 1..=256.
    pub height: u32,
    /// PNG bytes embedded verbatim.
    pub png: Vec<u8>,
}

/// A PNG written by [`extract`].
#[derive(Clone, Debug)]
pub struct ExtractedPng {
    /// Destination path.
    pub path: PathBuf,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Optimized file size.
    pub bytes: u64,
}

/// Result of extracting an ICO into a folder.
#[derive(Clone, Debug, Default)]
pub struct ExtractReport {
    /// One entry per image, sorted by size.
    pub files: Vec<ExtractedPng>,
    /// Sum of the written PNG sizes.
    pub total_bytes: u64,
}

/// One image packed into an ICO.
#[derive(Clone, Debug)]
pub struct PackedEntry {
    /// Entry width after fitting.
    pub width: u32,
    /// Entry height after fitting.
    pub height: u32,
    /// Source image.
    pub source: PathBuf,
    /// Optimized PNG size.
    pub bytes: u64,
}

/// Result of packing a folder, a single image, or an existing ICO.
#[derive(Clone, Debug, Default)]
pub struct PackReport {
    /// Entries in the written ICO, sorted by size.
    pub entries: Vec<PackedEntry>,
    /// Non-fatal substitutions and downscales.
    pub warnings: Vec<String>,
    /// Size of the written ICO file.
    pub file_bytes: u64,
}

/// Write an ICO file. Creates parent directories and overwrites existing files.
pub fn write(path: &Path, images: &[IcoImage]) -> Result<u64> {
    ensure!(!images.is_empty(), "refusing to write an empty ICO");
    ensure!(
        images.len() <= u16::MAX as usize,
        "an ICO cannot hold more than {} images",
        u16::MAX
    );

    let mut out = Vec::with_capacity(6 + ICONDIR_ENTRY_LEN as usize * images.len());
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&RESOURCE_TYPE_ICON.to_le_bytes());
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());

    let mut offset = 6 + ICONDIR_ENTRY_LEN
        .checked_mul(images.len() as u32)
        .context("ICO directory is too large")?;
    for image in images {
        ensure!(
            image.width >= 1 && image.width <= ICO_MAX_SIZE,
            "ICO width {} is outside 1..={ICO_MAX_SIZE}",
            image.width
        );
        ensure!(
            image.height >= 1 && image.height <= ICO_MAX_SIZE,
            "ICO height {} is outside 1..={ICO_MAX_SIZE}",
            image.height
        );
        ensure!(
            image.png.starts_with(PNG_SIGNATURE),
            "ICO entry for {}x{} is not a PNG",
            image.width,
            image.height
        );

        // A dimension byte of zero means 256.
        out.push(if image.width == ICO_MAX_SIZE {
            0
        } else {
            image.width as u8
        });
        out.push(if image.height == ICO_MAX_SIZE {
            0
        } else {
            image.height as u8
        });
        out.push(0); // palette size
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // color planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        let size = u32::try_from(image.png.len()).context("ICO entry exceeds 4 GiB")?;
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset = offset.checked_add(size).context("ICO file exceeds 4 GiB")?;
    }

    for image in images {
        out.extend_from_slice(&image.png);
    }
    return write_bytes(path, &out);
}

/// Read every image in an ICO.
///
/// PNG entries are returned verbatim; BMP entries from older tools are decoded
/// and converted to PNG. Run [`Optimize::process`] to recompress them.
pub fn read(path: &Path) -> Result<Vec<IcoImage>> {
    let file = fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let directory = ico::IconDir::read(BufReader::new(file))
        .with_context(|| format!("reading ICO {}", path.display()))?;

    let mut images = Vec::with_capacity(directory.entries().len());
    for entry in directory.entries() {
        if entry.is_png() {
            // Keep optimized PNG bytes verbatim. Decoding here would reject
            // palette PNGs that oxipng legitimately produces, and would throw
            // away the compressed bytes we want to preserve.
            images.push(IcoImage {
                width: entry.width(),
                height: entry.height(),
                png: entry.data().to_vec(),
            });
            continue;
        }

        // BMP entries come from older tools. Decode them to RGBA and store a
        // simple PNG so the rest of the pipeline has one representation.
        let image = entry.decode().with_context(|| {
            format!(
                "decoding {}x{} entry in {}",
                entry.width(),
                entry.height(),
                path.display()
            )
        })?;
        let width = image.width();
        let height = image.height();
        let mut png = Vec::new();
        image
            .write_png(&mut png)
            .with_context(|| format!("re-encoding the {width}x{height} entry as PNG"))?;
        images.push(IcoImage { width, height, png });
    }

    ensure!(!images.is_empty(), "{} contains no images", path.display());
    images.sort_by_key(|image| (image.width, image.height));
    return Ok(images);
}

/// Extract every ICO entry into `directory` as `<stem>-<W>x<H>.png`.
pub fn extract(path: &Path, directory: &Path, optimize: Optimize) -> Result<ExtractReport> {
    return extract_with(path, directory, optimize, &mut Progress::quiet());
}

/// Extract every ICO entry, reporting progress.
pub fn extract_with(
    path: &Path,
    directory: &Path,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<ExtractReport> {
    progress.update(
        Stage::Reading,
        0,
        None,
        format!("reading {}", path.display()),
    );
    let images = read(path)?;
    progress.update(
        Stage::Reading,
        1,
        Some(1),
        format!("read {} entries", images.len()),
    );
    fs::create_dir_all(directory)
        .with_context(|| format!("creating directory {}", directory.display()))?;

    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("icon");
    let mut used = BTreeSet::new();
    let mut files = Vec::with_capacity(images.len());
    let mut total_bytes = 0;
    let total = images.len() as u32;

    for (index, image) in images.into_iter().enumerate() {
        progress.check_cancelled()?;
        progress.update(
            Stage::Optimizing,
            index as u32,
            Some(total),
            format!("optimizing {}x{}", image.width, image.height),
        );
        let png = optimize.process_with_cancel(&image.png, progress.cancel_token())?;
        let base = format!("{stem}-{}x{}", image.width, image.height);
        let name = unique_name(&mut used, &base);
        let destination = directory.join(name);
        progress.update(
            Stage::Writing,
            index as u32,
            Some(total),
            format!("writing {}", destination.display()),
        );
        let bytes = write_bytes(&destination, &png)?;
        total_bytes += bytes;
        files.push(ExtractedPng {
            path: destination,
            width: image.width,
            height: image.height,
            bytes,
        });
        progress.update(
            Stage::Writing,
            index as u32 + 1,
            Some(total),
            format!("wrote {index} of {total}"),
        );
    }

    return Ok(ExtractReport { files, total_bytes });
}

fn unique_name(used: &mut BTreeSet<String>, base: &str) -> String {
    let mut index = 1;
    loop {
        let name = if index == 1 {
            format!("{base}.png")
        } else {
            format!("{base}-{index}.png")
        };
        if used.insert(name.clone()) {
            return name;
        }
        index += 1;
    }
}

/// Pack every PNG in a folder into an ICO.
///
/// Sizes come from the decoded pixels. Larger images are downscaled to the ICO
/// limit; non-square images are centered on a transparent square. When two
/// files resolve to the same size, the later filename wins.
pub fn pack_folder(directory: &Path, output: &Path, optimize: Optimize) -> Result<PackReport> {
    return pack_folder_with(directory, output, optimize, &mut Progress::quiet());
}

/// Pack every PNG in a folder into an ICO, reporting progress.
pub fn pack_folder_with(
    directory: &Path,
    output: &Path,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<PackReport> {
    let scan = folder::scan(directory, optimize, progress)?;
    let images: Vec<IcoImage> = scan
        .entries
        .iter()
        .map(|entry| entry.image.clone())
        .collect();
    progress.update(
        Stage::Writing,
        0,
        Some(1),
        format!("writing {}", output.display()),
    );
    let file_bytes = write(output, &images)?;
    progress.update(Stage::Writing, 1, Some(1), "wrote ICO");
    let entries = scan
        .entries
        .into_iter()
        .map(|entry| PackedEntry {
            width: entry.image.width,
            height: entry.image.height,
            source: entry.source,
            bytes: entry.image.png.len() as u64,
        })
        .collect();
    return Ok(PackReport {
        entries,
        warnings: scan.warnings,
        file_bytes,
    });
}

/// Pack one PNG into a single-entry ICO.
pub fn pack_image(input: &Path, output: &Path, optimize: Optimize) -> Result<PackReport> {
    return pack_image_with(input, output, optimize, &mut Progress::quiet());
}

/// Pack one PNG into a single-entry ICO, reporting progress.
pub fn pack_image_with(
    input: &Path,
    output: &Path,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<PackReport> {
    progress.update(
        Stage::Reading,
        0,
        None,
        format!("reading {}", input.display()),
    );
    let decoded = crate::imageio::decode_path(input)?;
    progress.update(Stage::Optimizing, 0, Some(1), "preparing ICO entry");
    let (entry, warning) =
        folder::square_entry(&decoded.image, input, optimize, progress.cancel_token())?;
    let mut warnings: Vec<String> = warning.into_iter().collect();
    if decoded.animated {
        warnings.push(format!(
            "{} is animated; using the first frame",
            input.display()
        ));
    }
    let bytes = entry.png.len() as u64;
    let width = entry.width;
    let height = entry.height;
    progress.update(
        Stage::Writing,
        0,
        Some(1),
        format!("writing {}", output.display()),
    );
    let file_bytes = write(output, &[entry])?;
    progress.update(Stage::Writing, 1, Some(1), "wrote ICO");
    return Ok(PackReport {
        entries: vec![PackedEntry {
            width,
            height,
            source: input.to_path_buf(),
            bytes,
        }],
        warnings,
        file_bytes,
    });
}

/// Decode, re-optimize, and write an existing ICO without changing its sizes.
pub fn repack(input: &Path, output: &Path, optimize: Optimize) -> Result<PackReport> {
    return repack_with(input, output, optimize, &mut Progress::quiet());
}

/// Decode, re-optimize, and write an existing ICO, reporting progress.
pub fn repack_with(
    input: &Path,
    output: &Path,
    optimize: Optimize,
    progress: &mut Progress,
) -> Result<PackReport> {
    progress.update(
        Stage::Reading,
        0,
        None,
        format!("reading {}", input.display()),
    );
    let images = read(input)?;
    let total = images.len() as u32;
    let mut entries = Vec::with_capacity(images.len());
    let mut written = Vec::with_capacity(images.len());
    for (index, image) in images.into_iter().enumerate() {
        progress.check_cancelled()?;
        progress.update(
            Stage::Optimizing,
            index as u32,
            Some(total),
            format!("optimizing {}x{}", image.width, image.height),
        );
        let png = optimize.process_with_cancel(&image.png, progress.cancel_token())?;
        entries.push(PackedEntry {
            width: image.width,
            height: image.height,
            source: input.to_path_buf(),
            bytes: png.len() as u64,
        });
        written.push(IcoImage {
            width: image.width,
            height: image.height,
            png,
        });
    }
    progress.update(
        Stage::Writing,
        0,
        Some(1),
        format!("writing {}", output.display()),
    );
    let file_bytes = write(output, &written)?;
    progress.update(Stage::Writing, 1, Some(1), "wrote ICO");
    return Ok(PackReport {
        entries,
        warnings: Vec::new(),
        file_bytes,
    });
}

/// Human-readable summary used by the CLI.
pub fn describe(report: &PackReport) -> String {
    return format!(
        "{} entries, {}",
        report.entries.len(),
        format_bytes(report.file_bytes)
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pngio;
    use crate::pngio::RgbaImage;

    fn solid(width: u32, height: u32, color: [u8; 4]) -> RgbaImage {
        let data = color
            .iter()
            .copied()
            .cycle()
            .take((width * height * 4) as usize)
            .collect();
        return RgbaImage::new(width, height, data).unwrap();
    }

    fn png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        return pngio::encode_rgba(&solid(width, height, color)).unwrap();
    }

    #[test]
    fn write_then_read_preserves_sizes() {
        let directory = crate::test_support::TempDir::new();
        let path = directory.path().join("test.ico");
        let images = vec![
            IcoImage {
                width: 16,
                height: 16,
                png: png(16, 16, [255, 0, 0, 255]),
            },
            IcoImage {
                width: 32,
                height: 32,
                png: png(32, 32, [0, 0, 255, 255]),
            },
        ];
        write(&path, &images).unwrap();
        let read_back = read(&path).unwrap();
        assert_eq!(
            read_back
                .iter()
                .map(|image| (image.width, image.height))
                .collect::<Vec<_>>(),
            vec![(16, 16), (32, 32)]
        );
        assert!(
            read_back
                .iter()
                .all(|image| image.png.starts_with(PNG_SIGNATURE))
        );
    }

    /// A 2-color indexed PNG, the shape oxipng produces for flat artwork.
    fn indexed_png() -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, 16, 16);
            encoder.set_color(png::ColorType::Indexed);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_palette(vec![255, 0, 0, 0, 0, 255]);
            encoder.set_trns(vec![255, 255]);
            let mut writer = encoder.write_header().unwrap();
            let indices: Vec<u8> = (0..16 * 16).map(|index| (index % 2) as u8).collect();
            writer.write_image_data(&indices).unwrap();
        }
        return out;
    }

    #[test]
    fn reads_palette_png_entries_without_decoding_them() {
        let png = indexed_png();
        assert_eq!(png[25], 3, "expected an indexed PNG (color type 3)");

        let directory = crate::test_support::TempDir::new();
        let path = directory.path().join("flat.ico");
        write(
            &path,
            &[IcoImage {
                width: 16,
                height: 16,
                png: png.clone(),
            }],
        )
        .unwrap();

        let images = read(&path).unwrap();
        assert_eq!(images.len(), 1);
        assert_eq!((images[0].width, images[0].height), (16, 16));
        assert_eq!(images[0].png, png);

        let extracted = directory.path().join("pngs");
        extract(&path, &extracted, Optimize::off()).unwrap();
        let decoded =
            crate::pngio::decode_png(&std::fs::read(extracted.join("flat-16x16.png")).unwrap())
                .unwrap();
        assert_eq!((decoded.width, decoded.height), (16, 16));
    }

    #[test]
    fn extract_names_files_by_actual_pixels() {
        let directory = crate::test_support::TempDir::new();
        let source = directory.path().join("myicon.ico");
        write(
            &source,
            &[IcoImage {
                width: 24,
                height: 24,
                png: png(24, 24, [0, 255, 0, 255]),
            }],
        )
        .unwrap();
        let extracted = directory.path().join("pngs");
        let report = extract(&source, &extracted, Optimize::off()).unwrap();
        assert_eq!(report.files.len(), 1);
        assert_eq!(
            report.files[0].path.file_name().unwrap(),
            "myicon-24x24.png"
        );
        assert!(report.files[0].path.exists());
    }

    #[test]
    fn pack_uses_pixels_not_the_filename() {
        let directory = crate::test_support::TempDir::new();
        let source = directory.path().join("lies-about-16.png");
        fs::write(&source, png(32, 32, [10, 20, 30, 255])).unwrap();
        let output = directory.path().join("out.ico");
        let report = pack_folder(directory.path(), &output, Optimize::off()).unwrap();
        assert_eq!(report.entries.len(), 1);
        assert_eq!(
            (report.entries[0].width, report.entries[0].height),
            (32, 32)
        );
        let images = read(&output).unwrap();
        assert_eq!((images[0].width, images[0].height), (32, 32));
    }

    #[test]
    fn pack_downsizes_to_the_ico_limit() {
        let directory = crate::test_support::TempDir::new();
        let source = directory.path().join("huge.png");
        fs::write(&source, png(300, 100, [0, 0, 0, 255])).unwrap();
        let output = directory.path().join("out.ico");
        let report = pack_folder(directory.path(), &output, Optimize::off()).unwrap();
        assert_eq!(
            (report.entries[0].width, report.entries[0].height),
            (256, 256)
        );
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains("downscaled"));
    }

    #[test]
    fn duplicate_sizes_keep_the_later_file_and_warn() {
        let directory = crate::test_support::TempDir::new();
        fs::write(directory.path().join("a.png"), png(16, 16, [1, 1, 1, 255])).unwrap();
        fs::write(directory.path().join("b.png"), png(16, 16, [2, 2, 2, 255])).unwrap();
        let output = directory.path().join("out.ico");
        let report = pack_folder(directory.path(), &output, Optimize::off()).unwrap();
        assert_eq!(report.entries.len(), 1);
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains("a.png"));
        assert!(report.warnings[0].contains("b.png"));
    }
}
