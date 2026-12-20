use std::path::PathBuf;

use crate::app::MiToolApp;
use crate::theme::{badge, card, primary_button, MI_ORANGE, SUCCESS, TEXT_SECONDARY};
use mitool_core::fce::{fasturl, RemoteArchiveInfo, RemoteItemKind};
use mitool_core::system::format_bytes;

pub struct FceViewState {
    pub url: String,
    pub out_dir: String,
    pub filter: String,
    pub concurrency: usize,
    pub busy: bool,
    pub status: String,
    pub progress: f32,
    pub archive_info: Option<RemoteArchiveInfo>,
}

impl Default for FceViewState {
    fn default() -> Self {
        let out_dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .to_string_lossy()
            .to_string();
        Self {
            url: String::new(),
            out_dir,
            filter: String::new(),
            concurrency: 12,
            busy: false,
            status: String::new(),
            progress: 0.0,
            archive_info: None,
        }
    }
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    ui.heading("Remote Firmware Extractor (fcetool)");
    ui.label(
        egui::RichText::new(
            "Inspect remote Xiaomi OTA ZIPs & payload.bin via HTTP Range requests and extract only the files or partitions you need (boot.img, init_boot.img, dtbo.img, etc.).",
        )
        .color(TEXT_SECONDARY),
    );
    ui.add_space(10.0);

    card(ui, |ui| {
        ui.label(egui::RichText::new("Remote ROM URL").strong());
        ui.add(
            egui::TextEdit::singleline(&mut app.fce.url)
                .hint_text("https://bigota.d.miui.com/OS.../rom.zip")
                .desired_width(f32::INFINITY),
        );

        let rewritten = fasturl(app.fce.url.trim());
        if !app.fce.url.trim().is_empty() && rewritten != app.fce.url.trim() {
            ui.small(
                egui::RichText::new(format!("FastURL mirror optimization active -> {rewritten}"))
                    .color(SUCCESS),
            );
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Output dir:");
            ui.add(egui::TextEdit::singleline(&mut app.fce.out_dir).desired_width(280.0));
            #[cfg(not(target_os = "android"))]
            if ui.button("Browse").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    app.fce.out_dir = dir.to_string_lossy().to_string();
                }
            }
            ui.label("Concurrency:");
            ui.add(egui::DragValue::new(&mut app.fce.concurrency).range(1..=32));
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!app.fce.busy && !app.fce.url.trim().is_empty(), |ui| {
                if primary_button(ui, "Inspect Remote Archive").clicked() {
                    let url = app.fce.url.trim().to_string();
                    app.spawn_fce_inspect(url);
                }
            });
            if app.fce.busy {
                ui.spinner();
            }
            if !app.fce.status.is_empty() {
                ui.label(egui::RichText::new(&app.fce.status).color(MI_ORANGE));
            }
        });

        if app.fce.progress > 0.0 || app.fce.busy {
            ui.add_space(6.0);
            ui.add(egui::ProgressBar::new(app.fce.progress).show_percentage());
        }
    });

    if let Some(info) = app.fce.archive_info.clone() {
        ui.add_space(10.0);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "Archive Contents ({} items, {})",
                        info.items.len(),
                        format_bytes(info.archive_size)
                    ))
                    .strong(),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut app.fce.filter)
                        .hint_text("Filter (e.g. boot)")
                        .desired_width(200.0),
                );
            });
            ui.separator();

            let q = app.fce.filter.trim().to_lowercase();
            egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                for item in info.items {
                    if !q.is_empty() && !item.display_path.to_lowercase().contains(&q) {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        match item.kind {
                            RemoteItemKind::PayloadPartition { .. } => badge(ui, "PAYLOAD", MI_ORANGE),
                            RemoteItemKind::ZipFile { .. } => badge(ui, "ZIP", TEXT_SECONDARY),
                        }
                        ui.label(&item.display_path);
                        ui.small(
                            egui::RichText::new(format_bytes(item.size_bytes)).color(TEXT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_enabled_ui(!app.fce.busy, |ui| {
                                if ui.button("Extract").clicked() {
                                    app.spawn_fce_extract(
                                        app.fce.url.trim().to_string(),
                                        item.name,
                                        PathBuf::from(&app.fce.out_dir),
                                        app.fce.concurrency,
                                    );
                                }
                            });
                        });
                    });
                }
            });
        });
    }
}
