//! Straight-alpha RGBA images, PNG encoding/decoding, and square fitting.

use std::io::Cursor;

use anyhow::{Context, Result, bail, ensure};
use resvg::tiny_skia::{FilterQuality, IntSize, Pixmap, PixmapPaint, Transform};

/// An 8-bit straight-alpha RGBA image in row-major order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RgbaImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes of straight (non-premultiplied) RGBA.
    pub data: Vec<u8>,
}

impl RgbaImage {
    /// Build an image, validating the buffer length.
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Result<Self> {
        ensure!(width > 0 && height > 0, "image dimensions must be non-zero");
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .context("image dimensions are too large")?;
        ensure!(
            data.len() == expected,
            "RGBA buffer has {} bytes, expected {expected} for {width}x{height}",
            data.len()
        );
        return Ok(Self {
            width,
            height,
            data,
        });
    }

    /// Convert a tiny-skia pixmap's premultiplied data to straight RGBA.
    pub fn from_pixmap(pixmap: &Pixmap) -> Self {
        let mut data = Vec::with_capacity(pixmap.data().len());
        for pixel in pixmap.pixels() {
            let color = pixel.demultiply();
            data.extend_from_slice(&[color.red(), color.green(), color.blue(), color.alpha()]);
        }
        return Self {
            width: pixmap.width(),
            height: pixmap.height(),
            data,
        };
    }

    /// Convert to a tiny-skia pixmap, premultiplying alpha as tiny-skia expects.
    pub fn to_pixmap(&self) -> Result<Pixmap> {
        let size = IntSize::from_wh(self.width, self.height)
            .context("image dimensions are too large for tiny-skia")?;
        let mut premultiplied = Vec::with_capacity(self.data.len());
        for pixel in self.data.as_chunks::<4>().0 {
            let alpha = u16::from(pixel[3]);
            premultiplied.push((u16::from(pixel[0]) * alpha / 255) as u8);
            premultiplied.push((u16::from(pixel[1]) * alpha / 255) as u8);
            premultiplied.push((u16::from(pixel[2]) * alpha / 255) as u8);
            premultiplied.push(pixel[3]);
        }
        return Pixmap::from_vec(premultiplied, size)
            .context("could not allocate a tiny-skia pixmap");
    }

    /// Fit the image into a `side` x `side` transparent square.
    ///
    /// Aspect ratio is preserved and the artwork is centered. The image is not
    /// upscaled when it already fits; callers that want a larger canvas can
    /// pass a larger `side`.
    pub fn fit_square(&self, side: u32) -> Result<Self> {
        ensure!(side > 0, "square side must be greater than 0");
        if self.width == side && self.height == side {
            return Ok(self.clone());
        }

        let source = self.to_pixmap()?;
        let mut canvas = Pixmap::new(side, side).context("could not allocate square canvas")?;
        let width = self.width as f32;
        let height = self.height as f32;
        let target = side as f32;
        let scale = (target / width).min(target / height);
        let dx = (target - width * scale) / 2.0;
        let dy = (target - height * scale) / 2.0;
        let transform = Transform::from_scale(scale, scale).post_translate(dx, dy);
        let paint = PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..Default::default()
        };
        canvas.draw_pixmap(0, 0, source.as_ref(), &paint, transform, None);
        return Ok(Self::from_pixmap(&canvas));
    }

    /// The smallest square that contains the image, capped at `max_side`.
    pub fn square_side(&self, max_side: u32) -> u32 {
        return self.width.max(self.height).min(max_side).max(1);
    }
}

/// Encode straight RGBA bytes as a PNG.
pub fn encode_rgba(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, image.width, image.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::High);
        encoder.set_filter(png::Filter::Adaptive);
        let mut writer = encoder.write_header().context("writing PNG header")?;
        writer
            .write_image_data(&image.data)
            .context("writing PNG pixel data")?;
    }
    return Ok(out);
}

/// Decode any PNG color type to straight RGBA8.
pub fn decode_png(data: &[u8]) -> Result<RgbaImage> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().context("reading PNG header")?;
    let buffer_size = reader
        .output_buffer_size()
        .context("PNG dimensions are too large")?;
    let mut buffer = vec![0u8; buffer_size];
    let info = reader.next_frame(&mut buffer).context("decoding PNG")?;
    ensure!(
        info.bit_depth == png::BitDepth::Eight,
        "only 8-bit PNGs are supported after conversion (got {:?})",
        info.bit_depth
    );
    buffer.truncate(info.buffer_size());

    let data = match info.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::Rgb => {
            let mut rgba = Vec::with_capacity(buffer.len() / 3 * 4);
            for pixel in buffer.as_chunks::<3>().0 {
                rgba.extend_from_slice(pixel);
                rgba.push(255);
            }
            rgba
        }
        png::ColorType::GrayscaleAlpha => {
            let mut rgba = Vec::with_capacity(buffer.len() * 2);
            for pixel in buffer.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
            }
            rgba
        }
        png::ColorType::Grayscale => {
            let mut rgba = Vec::with_capacity(buffer.len() * 4);
            for &value in &buffer {
                rgba.extend_from_slice(&[value, value, value, 255]);
            }
            rgba
        }
        png::ColorType::Indexed => {
            bail!("indexed PNGs should have been expanded by the decoder");
        }
    };
    return RgbaImage::new(info.width, info.height, data);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, color: [u8; 4]) -> RgbaImage {
        let data = color
            .iter()
            .copied()
            .cycle()
            .take((width * height * 4) as usize)
            .collect();
        return RgbaImage::new(width, height, data).unwrap();
    }

    #[test]
    fn png_roundtrip_preserves_pixels() {
        let image = solid(2, 2, [12, 34, 56, 78]);
        let png = encode_rgba(&image).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let decoded = decode_png(&png).unwrap();
        assert_eq!(decoded, image);
    }

    #[test]
    fn fit_square_pads_with_transparency() {
        let image = solid(4, 2, [255, 0, 0, 255]);
        let square = image.fit_square(4).unwrap();
        assert_eq!((square.width, square.height), (4, 4));
        // Center pixel is the source; the padding above and below is transparent.
        let center = &square.data[6 * 4..][..4];
        assert_eq!(center, &[255, 0, 0, 255]);
        let corner = &square.data[..4];
        assert_eq!(corner[3], 0);
    }

    #[test]
    fn fit_square_keeps_aspect_ratio() {
        let image = solid(4, 2, [0, 255, 0, 255]);
        let square = image.fit_square(4).unwrap();
        assert_eq!((square.width, square.height), (4, 4));
        // Top and bottom rows are transparent padding.
        assert_eq!(square.data[..4][3], 0);
        let bottom = &square.data[(4 * 3) * 4..][..4];
        assert_eq!(bottom[3], 0);
    }

    #[test]
    fn square_side_uses_the_longest_edge_and_caps() {
        let image = solid(300, 120, [0, 0, 0, 0]);
        assert_eq!(image.square_side(256), 256);
        let image = solid(20, 12, [0, 0, 0, 0]);
        assert_eq!(image.square_side(256), 20);
    }
}
