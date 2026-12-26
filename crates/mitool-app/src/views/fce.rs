use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::app::MiToolApp;
use crate::theme::{
    badge, card, danger_button, inset_panel, page_header, primary_button, progress_bar,
    secondary_button, ACCENT, INFO, SUCCESS, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use mitool_core::fce::{fasturl, RemoteArchiveInfo, RemoteItemKind};
use mitool_core::system::format_bytes;

const BOOT_PRESET_NAMES: &[&str] = &[
    "boot.img",
    "init_boot.img",
    "vendor_boot.img",
    "dtbo.img",
    "vbmeta.img",
    "recovery.img",
];

pub struct FceViewState {
    pub url: String,
    pub cached_url_input: String,
    pub cached_fasturl: String,
    pub out_dir: String,
    pub filter: String,
    pub concurrency: usize,
    pub busy: bool,
    pub cancel_flag: Arc<AtomicBool>,
    pub status: String,
    pub progress: f32,
    pub archive_info: Option<RemoteArchiveInfo>,
    pub selected_items: HashSet<String>,
    pub last_extracted: Vec<(PathBuf, String)>,
}

impl FceViewState {
    pub fn new(out_dir: String, concurrency: usize) -> Self {
        Self {
            url: String::new(),
            cached_url_input: String::new(),
            cached_fasturl: String::new(),
            out_dir,
            filter: String::new(),
            concurrency: concurrency.clamp(1, 32),
            busy: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            status: String::new(),
            progress: 0.0,
            archive_info: None,
            selected_items: HashSet::new(),
            last_extracted: Vec::new(),
        }
    }
}

enum FceAction {
    Inspect(String),
    ExtractBatch(Vec<String>),
    Cancel,
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    page_header(
        ui,
        "Remote Firmware Extractor (fcetool)",
        "Inspect remote Xiaomi OTA ZIPs & payload.bin via HTTP Range requests and extract single or batched partitions (boot.img, init_boot.img, vbmeta.img) without downloading the full ROM.",
    );

    let mut action: Option<FceAction> = None;

    card(ui, |ui| {
        ui.label(egui::RichText::new("Remote ROM URL").color(TEXT_PRIMARY).strong());
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut app.fce.url)
                .hint_text("https://bigota.d.miui.com/OS.../rom.zip")
                .desired_width(f32::INFINITY),
        );

        // Cache fasturl rewrite so we never allocate per frame
        let trimmed = app.fce.url.trim();
        if trimmed != app.fce.cached_url_input {
            app.fce.cached_url_input = trimmed.to_string();
            app.fce.cached_fasturl = fasturl(trimmed);
        }
        if !app.fce.cached_url_input.is_empty()
            && app.fce.cached_fasturl != app.fce.cached_url_input
        {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                badge(ui, "FASTURL MIRROR", SUCCESS);
                ui.label(
                    egui::RichText::new(&app.fce.cached_fasturl)
                        .monospace()
                        .size(11.5)
                        .color(TEXT_SECONDARY),
                );
                if ui.small_button("Copy").clicked() {
                    ui.ctx().copy_text(app.fce.cached_fasturl.clone());
                }
            });
        }

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Output dir:").color(TEXT_SECONDARY));
            if ui
                .add(egui::TextEdit::singleline(&mut app.fce.out_dir).desired_width(280.0))
                .changed()
            {
                app.prefs.fce_out_dir = app.fce.out_dir.clone();
            }
            #[cfg(not(target_os = "android"))]
            if secondary_button(ui, "Browse").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    app.fce.out_dir = dir.to_string_lossy().to_string();
                    app.prefs.fce_out_dir = app.fce.out_dir.clone();
                }
            }
            ui.label(egui::RichText::new("Concurrency:").color(TEXT_SECONDARY));
            if ui
                .add(egui::DragValue::new(&mut app.fce.concurrency).range(1..=32))
                .changed()
            {
                app.prefs.fce_concurrency = app.fce.concurrency;
            }
        });

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if !app.fce.busy {
                ui.add_enabled_ui(!app.fce.url.trim().is_empty(), |ui| {
                    if primary_button(ui, "Inspect Remote Archive").clicked() {
                        action = Some(FceAction::Inspect(app.fce.url.trim().to_string()));
                    }
                });
            } else if danger_button(ui, "Cancel").clicked() {
                action = Some(FceAction::Cancel);
            }
            if app.fce.busy {
                ui.spinner();
            }
            if !app.fce.status.is_empty() {
                ui.label(egui::RichText::new(&app.fce.status).color(TEXT_PRIMARY));
            }
        });

        if app.fce.progress > 0.0 || app.fce.busy {
            ui.add_space(8.0);
            progress_bar(ui, app.fce.progress, None);
        }
    });

    if let Some(info) = &app.fce.archive_info {
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "Archive Contents ({} items • {})",
                        info.items.len(),
                        format_bytes(info.archive_size)
                    ))
                    .color(TEXT_PRIMARY)
                    .strong(),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut app.fce.filter)
                        .hint_text("Filter (e.g. boot, vbmeta)")
                        .desired_width(200.0),
                );
                if secondary_button(ui, "Select Boot Images").clicked() {
                    for item in &info.items {
                        if BOOT_PRESET_NAMES
                            .iter()
                            .any(|&p| item.name.eq_ignore_ascii_case(p))
                        {
                            app.fce.selected_items.insert(item.name.clone());
                        }
                    }
                }
                if !app.fce.selected_items.is_empty() {
                    ui.add_enabled_ui(!app.fce.busy, |ui| {
                        let count = app.fce.selected_items.len();
                        if primary_button(ui, &format!("Extract Selected ({count})")).clicked() {
                            let mut names: Vec<String> =
                                app.fce.selected_items.iter().cloned().collect();
                            names.sort();
                            action = Some(FceAction::ExtractBatch(names));
                        }
                    });
                    if ui.button("Clear Selection").clicked() {
                        app.fce.selected_items.clear();
                    }
                }
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            let q = app.fce.filter.trim().to_ascii_lowercase();
            let mut single_extract: Option<String> = None;

            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                for item in &info.items {
                    if !q.is_empty() && !item.display_path.to_ascii_lowercase().contains(&q) {
                        continue;
                    }
                    let mut checked = app.fce.selected_items.contains(&item.name);
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut checked, "").changed() {
                            if checked {
                                app.fce.selected_items.insert(item.name.clone());
                            } else {
                                app.fce.selected_items.remove(&item.name);
                            }
                        }
                        match item.kind {
                            RemoteItemKind::PayloadPartition { .. } => {
                                badge(ui, "PAYLOAD", ACCENT)
                            }
                            RemoteItemKind::ZipFile { .. } => badge(ui, "ZIP", TEXT_SECONDARY),
                        }
                        ui.label(egui::RichText::new(&item.display_path).color(TEXT_PRIMARY));
                        ui.label(
                            egui::RichText::new(format_bytes(item.size_bytes))
                                .color(TEXT_MUTED)
                                .size(11.5),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_enabled_ui(!app.fce.busy, |ui| {
                                if ui.button("Extract").clicked() {
                                    single_extract = Some(item.name.clone());
                                }
                            });
                        });
                    });
                }
            });

            if let Some(name) = single_extract {
                action = Some(FceAction::ExtractBatch(vec![name]));
            }
        });
    }

    if !app.fce.last_extracted.is_empty() {
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.label(
                egui::RichText::new("Recently Extracted Files (Verified Checksums)")
                    .color(TEXT_PRIMARY)
                    .strong(),
            );
            ui.add_space(6.0);
            inset_panel(ui, |ui| {
                for (path, md5) in &app.fce.last_extracted {
                    ui.horizontal_wrapped(|ui| {
                        badge(ui, "SAVED", SUCCESS);
                        ui.monospace(path.display().to_string());
                        badge(ui, &format!("MD5: {md5}"), INFO);
                    });
                }
            });
        });
    }

    if let Some(act) = action {
        match act {
            FceAction::Inspect(url) => app.spawn_fce_inspect(url),
            FceAction::ExtractBatch(names) => {
                app.spawn_fce_extract_batch(
                    app.fce.url.trim().to_string(),
                    names,
                    PathBuf::from(&app.fce.out_dir),
                    app.fce.concurrency,
                );
            }
            FceAction::Cancel => {
                app.fce.cancel_flag.store(true, Ordering::Relaxed);
                app.fce.status = "Cancelling extraction...".into();
            }
        }
    }
}
