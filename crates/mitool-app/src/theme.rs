use egui::{
    Color32, FontData, FontDefinitions, FontFamily, FontId, Margin, Rounding, Stroke, Style,
    TextStyle, Vec2, Visuals,
};

/// Refined dark professional palette — deep neutral obsidian surfaces,
/// hairline borders, high-contrast typography, and restrained terracotta-amber accent.
pub const BG_CANVAS: Color32 = Color32::from_rgb(0x0B, 0x0D, 0x10);
pub const BG_SIDEBAR: Color32 = Color32::from_rgb(0x0F, 0x12, 0x17);
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x14, 0x18, 0x20);
pub const BG_SURFACE_ALT: Color32 = Color32::from_rgb(0x1B, 0x20, 0x2A);
pub const BG_HOVER: Color32 = Color32::from_rgb(0x22, 0x28, 0x34);

pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x23, 0x29, 0x35);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x34, 0x3D, 0x4E);

pub const ACCENT: Color32 = Color32::from_rgb(0xE8, 0x6A, 0x2C);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0xF3, 0x7D, 0x42);
pub const ACCENT_BG: Color32 = Color32::from_rgba_premultiplied(0x2A, 0x19, 0x12, 0xFF);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xEE, 0xF1, 0xF6);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x94, 0xA0, 0xB2);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x63, 0x6E, 0x80);

pub const SUCCESS: Color32 = Color32::from_rgb(0x34, 0xD3, 0x99);
pub const WARNING: Color32 = Color32::from_rgb(0xFB, 0xBF, 0x24);
pub const DANGER: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);
pub const DANGER_FILL: Color32 = Color32::from_rgb(0xDC, 0x26, 0x26);
pub const INFO: Color32 = Color32::from_rgb(0x60, 0xA5, 0xFA);

/// Load crisp native system fonts when available so typography renders sharply instead of blurry defaults.
pub fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let proportional_candidates: &[&str] = &[
        // Linux
        "/usr/share/fonts/TTF/Inter-Regular.ttf",
        "/usr/share/fonts/inter/Inter-Regular.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
        // Windows
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
        // Android
        "/system/fonts/Roboto-Regular.ttf",
    ];

    let mono_candidates: &[&str] = &[
        // Linux
        "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf",
        "/usr/share/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/liberation/LiberationMono-Regular.ttf",
        // Windows
        "C:\\Windows\\Fonts\\consola.ttf",
        // Android
        "/system/fonts/DroidSansMono.ttf",
        "/system/fonts/RobotoMono-Regular.ttf",
    ];

    for path in proportional_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("system_sans".into(), FontData::from_owned(bytes));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "system_sans".into());
            break;
        }
    }

    for path in mono_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("system_mono".into(), FontData::from_owned(bytes));
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "system_mono".into());
            break;
        }
    }

    ctx.set_fonts(fonts);
}

pub fn apply_theme(ctx: &egui::Context) {
    configure_fonts(ctx);

    let mut style = Style::default();
    let mut visuals = Visuals::dark();

    visuals.dark_mode = true;
    visuals.panel_fill = BG_CANVAS;
    visuals.window_fill = BG_SURFACE;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.window_rounding = Rounding::same(10.0);
    visuals.extreme_bg_color = Color32::from_rgb(0x0D, 0x10, 0x15);
    visuals.faint_bg_color = BG_SURFACE_ALT;
    visuals.code_bg_color = Color32::from_rgb(0x0D, 0x10, 0x16);

    // Subtle noninteractive elements — no noisy heavy borders
    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.rounding = Rounding::same(6.0);

    // Clean elevated secondary buttons & inputs
    visuals.widgets.inactive.bg_fill = BG_SURFACE_ALT;
    visuals.widgets.inactive.weak_bg_fill = BG_SURFACE_ALT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = Rounding::same(6.0);

    // Restrained hover (no harsh orange border flash!)
    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.rounding = Rounding::same(6.0);

    visuals.widgets.active.bg_fill = Color32::from_rgb(0x28, 0x30, 0x3E);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(0x28, 0x30, 0x3E);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
    visuals.widgets.active.rounding = Rounding::same(6.0);

    visuals.widgets.open.bg_fill = BG_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.open.rounding = Rounding::same(6.0);

    visuals.selection.bg_fill = ACCENT_BG;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.hyperlink_color = INFO;
    visuals.warn_fg_color = WARNING;
    visuals.error_fg_color = DANGER;

    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.interact_size = Vec2::new(36.0, 30.0);
    style.spacing.window_margin = Margin::same(16.0);
    style.spacing.combo_height = 220.0;

    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(21.0));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(13.5));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(11.5));
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::monospace(12.2));

    ctx.set_style(style);
}

/// Consistent page header with title and muted subtitle.
pub fn page_header(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.label(
        egui::RichText::new(title)
            .size(21.0)
            .color(TEXT_PRIMARY)
            .strong(),
    );
    ui.add_space(2.0);
    ui.label(egui::RichText::new(subtitle).size(13.0).color(TEXT_SECONDARY));
    ui.add_space(12.0);
}

/// Elevated dark card container with crisp hairline border.
pub fn card<R>(
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::none()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(10.0))
        .inner_margin(Margin::same(16.0))
        .show(ui, add_contents)
}

/// Subtle inset container for code/output panels or sub-sections.
pub fn inset_panel<R>(
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::none()
        .fill(Color32::from_rgb(0x0E, 0x11, 0x17))
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(7.0))
        .inner_margin(Margin::same(10.0))
        .show(ui, add_contents)
}

/// Primary accent button (used sparingly for the single main CTA per section).
pub fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .color(Color32::WHITE)
            .size(13.0)
            .strong(),
    )
    .fill(ACCENT)
    .stroke(Stroke::NONE)
    .rounding(Rounding::same(6.0))
    .min_size(Vec2::new(108.0, 32.0));
    ui.add(btn)
}

/// Clean neutral secondary button for non-primary actions.
pub fn secondary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(label).color(TEXT_PRIMARY).size(13.0))
        .fill(BG_SURFACE_ALT)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(6.0))
        .min_size(Vec2::new(84.0, 32.0));
    ui.add(btn)
}

/// Destructive action button.
pub fn danger_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .color(Color32::WHITE)
            .size(13.0)
            .strong(),
    )
    .fill(DANGER_FILL)
    .stroke(Stroke::NONE)
    .rounding(Rounding::same(6.0))
    .min_size(Vec2::new(100.0, 32.0));
    ui.add(btn)
}

/// Refined low-noise pill badge with subtle tint (no loud full-saturation border).
pub fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 26);
    let border = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 72);
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(5.0))
        .inner_margin(Margin::symmetric(7.0, 2.5))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(color).size(11.0).strong());
        });
}

/// Status pill with crisp colored indicator dot.
pub fn status_dot_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 22);
    let border = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 64);
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(12.0))
        .inner_margin(Margin::symmetric(8.0, 3.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(6.5), egui::Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.0, color);
                ui.label(egui::RichText::new(text).color(color).size(11.5).strong());
            });
        });
}

/// Styled accent progress bar.
pub fn progress_bar(ui: &mut egui::Ui, fraction: f32, label: Option<&str>) {
    let mut bar = egui::ProgressBar::new(fraction.clamp(0.0, 1.0))
        .fill(ACCENT)
        .rounding(Rounding::same(5.0))
        .desired_height(16.0)
        .show_percentage();
    if let Some(text) = label {
        bar = bar.text(text);
    }
    ui.add(bar);
}
