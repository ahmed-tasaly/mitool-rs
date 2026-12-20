use egui::{Color32, FontId, Rounding, Stroke, Style, TextStyle, Vec2, Visuals};

/// MiForge / Xiaomi inspired dark design palette.
pub const BG_PRIMARY: Color32 = Color32::from_rgb(0x0F, 0x11, 0x15);
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x17, 0x1A, 0x21);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x1F, 0x24, 0x2D);
pub const BORDER: Color32 = Color32::from_rgb(0x2A, 0x30, 0x3C);

pub const MI_ORANGE: Color32 = Color32::from_rgb(0xFF, 0x69, 0x00);
pub const MI_ORANGE_HOVER: Color32 = Color32::from_rgb(0xFF, 0x85, 0x33);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF3, 0xF4, 0xF6);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x9C, 0xA3, 0xAF);

pub const SUCCESS: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
pub const WARNING: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
pub const DANGER: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);

pub fn apply_theme(ctx: &egui::Context) {
    let mut style = Style::default();
    let mut visuals = Visuals::dark();

    visuals.dark_mode = true;
    visuals.panel_fill = BG_PRIMARY;
    visuals.window_fill = BG_SURFACE;
    visuals.extreme_bg_color = Color32::from_rgb(0x0B, 0x0D, 0x11);
    visuals.faint_bg_color = BG_ELEVATED;

    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.rounding = Rounding::same(8.0);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = Rounding::same(8.0);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x27, 0x2D, 0x39);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, MI_ORANGE);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.rounding = Rounding::same(8.0);

    visuals.widgets.active.bg_fill = MI_ORANGE;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, MI_ORANGE_HOVER);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    visuals.widgets.active.rounding = Rounding::same(8.0);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(0xFF, 0x69, 0x00, 70);
    visuals.selection.stroke = Stroke::new(1.0_f32, MI_ORANGE);

    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(10.0, 8.0);
    style.spacing.button_padding = Vec2::new(14.0, 8.0);
    style.spacing.interact_size = Vec2::new(40.0, 32.0);
    style.spacing.window_margin = egui::Margin::same(14.0);

    style.text_styles.insert(TextStyle::Heading, FontId::proportional(20.0));
    style.text_styles.insert(TextStyle::Body, FontId::proportional(14.0));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(14.0));
    style.text_styles.insert(TextStyle::Small, FontId::proportional(12.0));
    style.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));

    ctx.set_style(style);
}

/// Styled rounded card container used across all views.
pub fn card<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    egui::Frame::none()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::same(14.0))
        .show(ui, add_contents)
}

/// Prominent Mi Orange primary button.
pub fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(label).color(Color32::WHITE).strong())
        .fill(MI_ORANGE)
        .stroke(Stroke::new(1.0_f32, MI_ORANGE_HOVER))
        .rounding(Rounding::same(8.0))
        .min_size(Vec2::new(120.0, 38.0));
    ui.add(btn)
}

/// Destructive danger button.
pub fn danger_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(label).color(Color32::WHITE).strong())
        .fill(DANGER)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(0xF8, 0x71, 0x71)))
        .rounding(Rounding::same(8.0))
        .min_size(Vec2::new(120.0, 38.0));
    ui.add(btn)
}

/// Small colored pill badge.
pub fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 35))
        .stroke(Stroke::new(1.0_f32, color))
        .rounding(Rounding::same(6.0))
        .inner_margin(egui::Margin::symmetric(8.0, 3.0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(color).small().strong());
        });
}
