use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Rounding, Sense, Stroke, Ui, Vec2};

use crate::theme::{ACCENT, ACCENT_SOFT, BORDER_SUBTLE, TEXT_PRIMARY};

/// Crisp procedural vector icons rendered directly via `egui::Painter`
/// so graphics remain mathematically sharp at any DPI without raster blur or noise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Dashboard,
    Account,
    Unlock,
    Community,
    Flash,
    Fastboot,
    Assistant,
    Fce,
    Logs,
    Usb,
    Refresh,
    Copy,
    Folder,
    Shield,
}

/// Paint a crisp pixel-aligned vector icon inside `rect`.
pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = Stroke::new(1.55_f32, color);
    let thin = Stroke::new(1.25_f32, color);
    let c = rect.center();
    let w = rect.width();
    let h = rect.height();
    let u = w.min(h) / 16.0; // normalized 16x16 coordinate grid

    let p = |x: f32, y: f32| -> Pos2 { pos2(c.x + (x - 8.0) * u, c.y + (y - 8.0) * u) };
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| -> Rect { Rect::from_min_max(p(x0, y0), p(x1, y1)) };

    match icon {
        Icon::Dashboard => {
            let rd = Rounding::same(1.5 * u);
            painter.rect_stroke(r(2.0, 2.0, 7.0, 7.0), rd, s);
            painter.rect_stroke(r(9.0, 2.0, 14.0, 7.0), rd, s);
            painter.rect_stroke(r(2.0, 9.0, 7.0, 14.0), rd, s);
            painter.rect_stroke(r(9.0, 9.0, 14.0, 14.0), rd, s);
        }
        Icon::Account => {
            painter.circle_stroke(p(8.0, 5.2), 2.8 * u, s);
            let pts = [
                p(2.8, 13.8),
                p(4.0, 11.0),
                p(6.0, 9.9),
                p(10.0, 9.9),
                p(12.0, 11.0),
                p(13.2, 13.8),
            ];
            painter.add(egui::Shape::line(pts.to_vec(), s));
        }
        Icon::Unlock => {
            // Lock body
            painter.rect_stroke(r(3.0, 7.5, 13.0, 14.0), Rounding::same(2.0 * u), s);
            // Open shackle
            let shackle = [
                p(5.2, 7.5),
                p(5.2, 4.6),
                p(6.4, 2.8),
                p(9.6, 2.8),
                p(10.8, 4.4),
            ];
            painter.add(egui::Shape::line(shackle.to_vec(), s));
            painter.circle_filled(p(8.0, 10.7), 1.15 * u, color);
        }
        Icon::Community => {
            painter.circle_stroke(p(8.0, 8.0), 5.8 * u, s);
            painter.line_segment([p(8.0, 4.5), p(8.0, 8.2)], s);
            painter.line_segment([p(8.0, 8.2), p(10.8, 9.8)], s);
        }
        Icon::Flash => {
            let bolt = [
                p(9.2, 1.8),
                p(3.8, 8.8),
                p(7.8, 8.8),
                p(6.8, 14.2),
                p(12.2, 7.2),
                p(8.2, 7.2),
                p(9.2, 1.8),
            ];
            painter.add(egui::Shape::line(bolt.to_vec(), s));
        }
        Icon::Fastboot => {
            // Chip / MCU outline with pins
            painter.rect_stroke(r(4.2, 4.2, 11.8, 11.8), Rounding::same(1.5 * u), s);
            painter.rect_filled(r(6.5, 6.5, 9.5, 9.5), Rounding::same(0.8 * u), color);
            for offset in [6.0_f32, 10.0_f32] {
                painter.line_segment([p(offset, 2.0), p(offset, 4.2)], thin);
                painter.line_segment([p(offset, 11.8), p(offset, 14.0)], thin);
                painter.line_segment([p(2.0, offset), p(4.2, offset)], thin);
                painter.line_segment([p(11.8, offset), p(14.0, offset)], thin);
            }
        }
        Icon::Assistant => {
            // Smartphone silhouette with recovery bar
            painter.rect_stroke(r(4.0, 1.8, 12.0, 14.2), Rounding::same(2.0 * u), s);
            painter.line_segment([p(6.6, 12.2), p(9.4, 12.2)], thin);
            painter.line_segment([p(6.2, 5.5), p(9.8, 5.5)], thin);
            painter.line_segment([p(6.2, 8.0), p(8.6, 8.0)], thin);
        }
        Icon::Fce => {
            // Archive box + upward extraction arrow
            painter.rect_stroke(r(2.5, 6.2, 13.5, 13.8), Rounding::same(1.8 * u), s);
            painter.line_segment([p(8.0, 9.6), p(8.0, 2.4)], s);
            painter.line_segment([p(5.5, 4.8), p(8.0, 2.3)], s);
            painter.line_segment([p(10.5, 4.8), p(8.0, 2.3)], s);
        }
        Icon::Logs => {
            painter.rect_stroke(r(2.0, 2.8, 14.0, 13.2), Rounding::same(2.0 * u), s);
            painter.line_segment([p(4.6, 6.2), p(7.0, 8.0)], s);
            painter.line_segment([p(7.0, 8.0), p(4.6, 9.8)], s);
            painter.line_segment([p(8.4, 9.8), p(11.4, 9.8)], s);
        }
        Icon::Usb => {
            painter.line_segment([p(8.0, 13.8), p(8.0, 2.6)], s);
            painter.line_segment([p(6.2, 4.6), p(8.0, 2.4)], s);
            painter.line_segment([p(9.8, 4.6), p(8.0, 2.4)], s);
            painter.line_segment([p(8.0, 10.6), p(4.6, 8.4)], thin);
            painter.line_segment([p(4.6, 8.4), p(4.6, 6.4)], thin);
            painter.circle_filled(p(4.6, 5.8), 1.1 * u, color);
            painter.line_segment([p(8.0, 9.2), p(11.4, 7.2)], thin);
            painter.line_segment([p(11.4, 7.2), p(11.4, 5.8)], thin);
            painter.rect_filled(r(10.4, 4.8, 12.4, 6.4), Rounding::ZERO, color);
            painter.circle_filled(p(8.0, 13.5), 1.3 * u, color);
        }
        Icon::Refresh => {
            painter.circle_stroke(p(8.0, 8.0), 5.0 * u, s);
            painter.line_segment([p(11.4, 3.2), p(13.0, 6.0)], s);
            painter.line_segment([p(13.0, 6.0), p(10.0, 6.0)], s);
        }
        Icon::Copy => {
            painter.rect_stroke(r(5.5, 5.5, 13.2, 13.5), Rounding::same(1.5 * u), s);
            let back = [
                p(5.5, 10.5),
                p(3.2, 10.5),
                p(3.2, 2.8),
                p(10.5, 2.8),
                p(10.5, 5.5),
            ];
            painter.add(egui::Shape::line(back.to_vec(), thin));
        }
        Icon::Folder => {
            let pts = [
                p(2.2, 4.2),
                p(6.4, 4.2),
                p(7.8, 5.6),
                p(13.8, 5.6),
                p(13.8, 12.8),
                p(2.2, 12.8),
                p(2.2, 4.2),
            ];
            painter.add(egui::Shape::line(pts.to_vec(), s));
        }
        Icon::Shield => {
            let pts = [
                p(8.0, 2.0),
                p(13.2, 4.2),
                p(12.6, 9.6),
                p(8.0, 14.0),
                p(3.4, 9.6),
                p(2.8, 4.2),
                p(8.0, 2.0),
            ];
            painter.add(egui::Shape::line(pts.to_vec(), s));
        }
    }
}

/// Allocate and draw a vector icon inline in a UI layout.
pub fn draw_icon(ui: &mut Ui, icon: Icon, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint_icon(ui.painter(), rect, icon, color);
}

/// Crisp geometric brand mark rendered procedurally in vector coordinates.
pub fn draw_brand_mark(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let painter = ui.painter();
    let u = size / 24.0;

    // Refined squircle container
    painter.rect_filled(rect, Rounding::same(6.0 * u), ACCENT);
    painter.rect_stroke(
        rect.shrink(0.5),
        Rounding::same(6.0 * u),
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 42)),
    );

    // Crisp geometric "M" + vertical "I" bar inspired by Mi precision industrial design
    let white = Color32::from_rgb(0xFF, 0xFF, 0xFF);
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| {
        Rect::from_min_max(
            pos2(rect.min.x + x0 * u, rect.min.y + y0 * u),
            pos2(rect.min.x + x1 * u, rect.min.y + y1 * u),
        )
    };
    let bar_rd = Rounding::same(0.9 * u);
    // Left stem of M
    painter.rect_filled(r(5.0, 6.8, 7.6, 17.2), bar_rd, white);
    // Top crossbar of M
    painter.rect_filled(r(5.0, 6.8, 15.2, 9.4), bar_rd, white);
    // Right stem of M
    painter.rect_filled(r(12.6, 6.8, 15.2, 17.2), bar_rd, white);
    // Inner center pillar
    painter.rect_filled(r(8.9, 10.8, 11.3, 17.2), bar_rd, white);
    // Right "I" accent stem
    painter.rect_filled(r(16.8, 6.8, 19.2, 17.2), bar_rd, white);
}

/// Precomputed boolean QR matrix so we can render it with pixel-exact vectors (zero blur/aliasing).
#[derive(Clone)]
pub struct QrMatrix {
    pub width: usize,
    pub modules: Vec<bool>,
}

impl QrMatrix {
    pub fn from_data(data: &str) -> Option<Self> {
        let code = qrcode::QrCode::new(data.as_bytes()).ok()?;
        let width = code.width();
        let mut modules = Vec::with_capacity(width * width);
        for y in 0..width {
            for x in 0..width {
                modules.push(code[(x, y)] == qrcode::Color::Dark);
            }
        }
        Some(Self { width, modules })
    }

    /// Paint a razor-sharp, pixel-snapped QR code inside a clean white quiet-zone card.
    pub fn paint(&self, ui: &mut Ui, desired_size: f32) {
        let quiet = 4usize;
        let total_cells = (self.width + quiet * 2) as f32;
        let ppp = ui.ctx().pixels_per_point();

        // Snap module size to whole physical pixels for zero sub-pixel blur or uneven bars
        let raw_cell_px = (desired_size * ppp / total_cells).floor().max(2.0);
        let cell_pt = raw_cell_px / ppp;
        let exact_size = cell_pt * total_cells;

        let (outer, _) = ui.allocate_exact_size(Vec2::splat(exact_size + 12.0), Sense::hover());
        let painter = ui.painter();

        // Subtle outer border + pure crisp white quiet zone
        painter.rect_filled(outer, Rounding::same(10.0), Color32::WHITE);
        painter.rect_stroke(outer, Rounding::same(10.0), Stroke::new(1.0_f32, BORDER_SUBTLE));

        // Snap origin to physical pixel boundary
        let origin_x = ((outer.min.x + 6.0) * ppp).round() / ppp;
        let origin_y = ((outer.min.y + 6.0) * ppp).round() / ppp;
        let dark = Color32::from_rgb(0x0B, 0x0D, 0x10);

        for y in 0..self.width {
            for x in 0..self.width {
                if self.modules[y * self.width + x] {
                    let x0 = origin_x + (x + quiet) as f32 * cell_pt;
                    let y0 = origin_y + (y + quiet) as f32 * cell_pt;
                    let rect = Rect::from_min_size(pos2(x0, y0), vec2(cell_pt, cell_pt));
                    painter.rect_filled(rect, Rounding::ZERO, dark);
                }
            }
        }
    }
}

/// Crisp 64x64 4x-supersampled anti-aliased RGBA app icon for desktop window titlebars / taskbars.
pub fn generate_window_icon() -> egui::IconData {
    const SIZE: usize = 64;
    const SS: usize = 4;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];

    let bg = (ACCENT.r() as f32, ACCENT.g() as f32, ACCENT.b() as f32);
    let bg_hi = (
        ACCENT_SOFT.r() as f32,
        ACCENT_SOFT.g() as f32,
        ACCENT_SOFT.b() as f32,
    );
    let fg = (
        TEXT_PRIMARY.r() as f32,
        TEXT_PRIMARY.g() as f32,
        TEXT_PRIMARY.b() as f32,
    );

    let in_rounded_box = |x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32| -> bool {
        let cx = x.clamp(x0 + r, x1 - r);
        let cy = y.clamp(y0 + r, y1 - r);
        let dx = x - cx;
        let dy = y - cy;
        dx * dx + dy * dy <= r * r
    };

    for py in 0..SIZE {
        for px in 0..SIZE {
            let mut acc_r = 0.0f32;
            let mut acc_g = 0.0f32;
            let mut acc_b = 0.0f32;
            let mut acc_a = 0.0f32;

            for sy in 0..SS {
                for sx in 0..SS {
                    let u = (px as f32 + (sx as f32 + 0.5) / SS as f32) / SIZE as f32 * 24.0;
                    let v = (py as f32 + (sy as f32 + 0.5) / SS as f32) / SIZE as f32 * 24.0;

                    if in_rounded_box(u, v, 1.0, 1.0, 23.0, 23.0, 5.2) {
                        let is_glyph = in_rounded_box(u, v, 5.0, 6.8, 7.6, 17.2, 0.8)
                            || in_rounded_box(u, v, 5.0, 6.8, 15.2, 9.4, 0.8)
                            || in_rounded_box(u, v, 12.6, 6.8, 15.2, 17.2, 0.8)
                            || in_rounded_box(u, v, 8.9, 10.8, 11.3, 17.2, 0.8)
                            || in_rounded_box(u, v, 16.8, 6.8, 19.2, 17.2, 0.8);
                        if is_glyph {
                            acc_r += fg.0;
                            acc_g += fg.1;
                            acc_b += fg.2;
                        } else {
                            let t = (v / 24.0).clamp(0.0, 1.0);
                            acc_r += bg_hi.0 * (1.0 - t) + bg.0 * t;
                            acc_g += bg_hi.1 * (1.0 - t) + bg.1 * t;
                            acc_b += bg_hi.2 * (1.0 - t) + bg.2 * t;
                        }
                        acc_a += 255.0;
                    }
                }
            }

            let samples = (SS * SS) as f32;
            let idx = (py * SIZE + px) * 4;
            if acc_a > 0.0 {
                let coverage = acc_a / (samples * 255.0);
                rgba[idx] = (acc_r / (acc_a / 255.0)).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = (acc_g / (acc_a / 255.0)).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = (acc_b / (acc_a / 255.0)).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 3] = (coverage * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}
