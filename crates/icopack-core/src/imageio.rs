//! Decoding for non-PNG image inputs.
//!
//! Only the first frame of animated GIF/WebP inputs is used. JPEG has no alpha
//! channel, so it is expanded to opaque RGBA.

use std::fs;
use std::io::Cursor;
use std::path::Path;

use anyhow::{Context, Result, bail};
use gif::{ColorOutput, DecodeOptions};

use crate::pngio::{self, RgbaImage};

/// Input image formats accepted by the single-image paths.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl ImageFormat {
    /// Human-readable label.
    pub const fn label(self) -> &'static str {
        return match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Gif => "GIF",
            Self::Webp => "WebP",
        };
    }
}

/// One decoded image and whether its source was animated.
#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub image: RgbaImage,
    pub format: ImageFormat,
    pub animated: bool,
}

/// Sniff a supported image format from its leading bytes.
pub fn sniff(data: &[u8]) -> Option<ImageFormat> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(ImageFormat::Png);
    }
    if data.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some(ImageFormat::Jpeg);
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return Some(ImageFormat::Gif);
    }
    if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return Some(ImageFormat::Webp);
    }
    return None;
}

/// Decode an image file, detecting the format from its contents.
pub fn decode_path(path: &Path) -> Result<DecodedImage> {
    let data = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let format =
        sniff(&data).with_context(|| format!("{} is not a supported image", path.display()))?;
    return decode(&data, format).with_context(|| format!("decoding {}", path.display()));
}

/// Decode image bytes in a known format.
pub fn decode(data: &[u8], format: ImageFormat) -> Result<DecodedImage> {
    return match format {
        ImageFormat::Png => {
            let image = pngio::decode_png(data).context("decoding PNG")?;
            Ok(DecodedImage {
                image,
                format,
                animated: false,
            })
        }
        ImageFormat::Jpeg => decode_jpeg(data),
        ImageFormat::Gif => decode_gif(data),
        ImageFormat::Webp => decode_webp(data),
    };
}

fn decode_jpeg(data: &[u8]) -> Result<DecodedImage> {
    use zune_jpeg::JpegDecoder;
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;

    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    let pixels = decoder.decode().context("decoding JPEG")?;
    let info = decoder.info().context("JPEG has no image info")?;
    let width = u32::from(info.width);
    let height = u32::from(info.height);
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(3))
        .context("JPEG dimensions are too large")?;
    if pixels.len() != expected {
        bail!(
            "JPEG produced {} bytes, expected {expected} for {width}x{height} RGB",
            pixels.len()
        );
    }
    let mut rgba = Vec::with_capacity(expected / 3 * 4);
    for rgb in pixels.chunks(3) {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    return Ok(DecodedImage {
        image: RgbaImage::new(width, height, rgba)?,
        format: ImageFormat::Jpeg,
        animated: false,
    });
}

fn decode_gif(data: &[u8]) -> Result<DecodedImage> {
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::RGBA);
    let mut decoder = options
        .read_info(Cursor::new(data))
        .context("decoding GIF header")?;
    let width = u32::from(decoder.width());
    let height = u32::from(decoder.height());
    let frame = decoder
        .read_next_frame()
        .context("decoding GIF frame")?
        .context("GIF has no frames")?;
    let frame_width = u32::from(frame.width);
    let frame_height = u32::from(frame.height);
    let left = u32::from(frame.left);
    let top = u32::from(frame.top);
    let frame_buffer = frame.buffer.to_vec();
    let animated = decoder
        .next_frame_info()
        .context("checking GIF animation")?
        .is_some();
    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    for y in 0..frame_height {
        for x in 0..frame_width {
            let source = ((y * frame_width + x) * 4) as usize;
            let target_x = left + x;
            let target_y = top + y;
            if target_x >= width || target_y >= height {
                continue;
            }
            let target = ((target_y * width + target_x) * 4) as usize;
            rgba[target..target + 4].copy_from_slice(&frame_buffer[source..source + 4]);
        }
    }
    return Ok(DecodedImage {
        image: RgbaImage::new(width, height, rgba)?,
        format: ImageFormat::Gif,
        animated,
    });
}

fn decode_webp(data: &[u8]) -> Result<DecodedImage> {
    let mut decoder =
        image_webp::WebPDecoder::new(Cursor::new(data)).context("decoding WebP header")?;
    let (width, height) = decoder.dimensions();
    let animated = decoder.is_animated();
    let alpha = decoder.has_alpha();
    let size = decoder
        .output_buffer_size()
        .context("WebP dimensions are too large")?;
    let mut buffer = vec![0u8; size];
    decoder
        .read_image(&mut buffer)
        .context("decoding WebP image")?;
    let rgba = if alpha {
        buffer
    } else {
        let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
        for rgb in buffer.chunks(3) {
            rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
        rgba
    };
    return Ok(DecodedImage {
        image: RgbaImage::new(width, height, rgba)?,
        format: ImageFormat::Webp,
        animated,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_supported_images() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n"), Some(ImageFormat::Png));
        assert_eq!(sniff(&[0xff, 0xd8, 0xff]), Some(ImageFormat::Jpeg));
        assert_eq!(sniff(b"GIF89a"), Some(ImageFormat::Gif));
        assert_eq!(sniff(b"RIFF0000WEBP"), Some(ImageFormat::Webp));
        assert_eq!(sniff(b"not an image"), None);
    }

    #[test]
    fn decodes_small_formats() {
        let cases = [
            (
                include_bytes!("../tests/fixtures/one.gif").as_slice(),
                ImageFormat::Gif,
            ),
            (
                include_bytes!("../tests/fixtures/one.jpg").as_slice(),
                ImageFormat::Jpeg,
            ),
            (
                include_bytes!("../tests/fixtures/one.webp").as_slice(),
                ImageFormat::Webp,
            ),
        ];
        for (bytes, format) in cases {
            let decoded = decode(bytes, format).unwrap();
            assert_eq!((decoded.image.width, decoded.image.height), (1, 1));
            assert!(!decoded.animated);
        }
    }
}
