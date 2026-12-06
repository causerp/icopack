//! Texture creation and checkerboard previews.

use eframe::egui;
use icopack_core::RgbaImage;

/// A loaded preview texture.
pub struct PreviewTexture {
    /// Nominal icon size.
    pub size: u32,
    /// Native width in pixels.
    pub width: u32,
    /// Native height in pixels.
    pub height: u32,
    /// GPU texture.
    pub texture: egui::TextureHandle,
}

/// Upload straight-alpha RGBA to an egui texture.
pub fn build_texture(ctx: &egui::Context, name: String, image: &RgbaImage) -> PreviewTexture {
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [image.width as usize, image.height as usize],
        &image.data,
    );
    let texture = ctx.load_texture(name, color, egui::TextureOptions::LINEAR);
    return PreviewTexture {
        size: image.width.max(image.height),
        width: image.width,
        height: image.height,
        texture,
    };
}

/// Draw a checkerboard so transparent pixels are visible.
fn checkerboard(painter: &egui::Painter, rect: egui::Rect, dark: bool) {
    let light = if dark {
        egui::Color32::from_gray(70)
    } else {
        egui::Color32::from_gray(210)
    };
    let dark_cell = if dark {
        egui::Color32::from_gray(52)
    } else {
        egui::Color32::from_gray(235)
    };
    let cell = 8.0;
    let mut y = rect.top();
    let mut row = 0;
    while y < rect.bottom() {
        let mut x = rect.left();
        let mut column = 0;
        while x < rect.right() {
            let color = if (row + column) % 2 == 0 {
                light
            } else {
                dark_cell
            };
            painter.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(x, y),
                    egui::pos2((x + cell).min(rect.right()), (y + cell).min(rect.bottom())),
                ),
                egui::CornerRadius::ZERO,
                color,
            );
            x += cell;
            column += 1;
        }
        y += cell;
        row += 1;
    }
}

/// Compute the no-upscale display size, capped by `max_side`.
pub fn fit_size(texture: &PreviewTexture, max_side: f32) -> egui::Vec2 {
    return fit_dimensions(texture.width, texture.height, max_side);
}

/// No-upscale fit for raw pixel dimensions.
pub fn fit_dimensions(width: u32, height: u32, max_side: f32) -> egui::Vec2 {
    let width = width.max(1) as f32;
    let height = height.max(1) as f32;
    let scale = (max_side / width).min(max_side / height).min(1.0);
    return egui::vec2((width * scale).max(1.0), (height * scale).max(1.0));
}

/// Draw the main preview in a fixed square viewport. The image is drawn at
/// native pixels when it fits and scaled down only when needed, centered in
/// the viewport so layout does not move between sizes.
pub fn draw_preview(
    ui: &mut egui::Ui,
    texture: &PreviewTexture,
    max_side: f32,
    checker: bool,
) -> (egui::Response, egui::Vec2) {
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::splat(max_side), egui::Sense::click());
    if checker {
        checkerboard(ui.painter(), rect, ui.visuals().dark_mode);
    }
    let image_size = fit_size(texture, max_side);
    let image_rect = egui::Rect::from_center_size(rect.center(), image_size);
    ui.painter().image(
        texture.texture.id(),
        image_rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
    let stroke = egui::Stroke::new(
        1.0,
        if response.hovered() {
            ui.visuals().selection.stroke.color
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke.color
        },
    );
    ui.painter().rect_stroke(
        rect,
        egui::CornerRadius::ZERO,
        stroke,
        egui::StrokeKind::Inside,
    );
    if image_rect != rect {
        ui.painter().rect_stroke(
            image_rect,
            egui::CornerRadius::ZERO,
            egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
            egui::StrokeKind::Inside,
        );
    }
    return (response, image_size);
}

/// Draw a fixed-size thumbnail tile, keeping the image at native pixels when
/// it fits and scaling down only when it exceeds the tile.
pub fn draw_thumbnail(
    ui: &mut egui::Ui,
    texture: &PreviewTexture,
    tile: f32,
    checker: bool,
) -> egui::Response {
    let (outer, response) = ui.allocate_exact_size(egui::Vec2::splat(tile), egui::Sense::click());
    if checker {
        checkerboard(ui.painter(), outer, ui.visuals().dark_mode);
    }
    let inner = fit_size(texture, tile - 4.0);
    let rect = egui::Rect::from_center_size(outer.center(), inner);
    ui.painter().image(
        texture.texture.id(),
        rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
    ui.painter().rect_stroke(
        outer,
        egui::CornerRadius::ZERO,
        egui::Stroke::new(
            1.0,
            if response.hovered() {
                ui.visuals().selection.stroke.color
            } else {
                ui.visuals().widgets.noninteractive.bg_stroke.color
            },
        ),
        egui::StrokeKind::Inside,
    );
    return response;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_never_upscales() {
        let size = fit_dimensions(16, 16, 320.0);
        assert_eq!(size, egui::vec2(16.0, 16.0));
        let size = fit_dimensions(48, 48, 320.0);
        assert_eq!(size, egui::vec2(48.0, 48.0));
    }

    #[test]
    fn fit_scales_down_preserving_aspect() {
        let size = fit_dimensions(1024, 1024, 320.0);
        assert_eq!(size, egui::vec2(320.0, 320.0));
        let size = fit_dimensions(1024, 512, 320.0);
        assert_eq!(size, egui::vec2(320.0, 160.0));
    }
}
