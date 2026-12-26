use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use crate::app::MiToolApp;
use crate::theme::{
    badge, card, danger_button, inset_panel, page_header, primary_button, progress_bar,
    secondary_button, ACCENT, DANGER, INFO, SUCCESS, TEXT_PRIMARY, TEXT_SECONDARY, WARNING,
};
use mitool_core::flash::{parse_flash_script, FlashScriptInfo, FlashStep, RomEntry, RomKind};
use mitool_core::system::format_bytes;

pub struct FlashViewState {
    pub scan_dir: String,
    pub scanning: bool,
    pub scanned_roms: Vec<RomEntry>,
    pub selected_rom_dir: Option<PathBuf>,
    pub scripts: Vec<FlashScriptInfo>,
    pub selected_script_idx: usize,
    pub parsed_steps: Vec<FlashStep>,
    pub confirm_lock: bool,
    pub busy: bool,
    pub cancel_flag: Arc<AtomicBool>,
    pub progress: f32,
    pub step_index: usize,
    pub step_total: usize,
    pub transfer_detail: String,
    pub step_started_at: Option<Instant>,
    pub status: String,
    pub log_lines: Vec<String>,
}

impl FlashViewState {
    pub fn new(scan_dir: String) -> Self {
        Self {
            scan_dir,
            scanning: false,
            scanned_roms: Vec::new(),
            selected_rom_dir: None,
            scripts: Vec::new(),
            selected_script_idx: 0,
            parsed_steps: Vec::new(),
            confirm_lock: false,
            busy: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            progress: 0.0,
            step_index: 0,
            step_total: 0,
            transfer_detail: String::new(),
            step_started_at: None,
            status: String::new(),
            log_lines: Vec::new(),
        }
    }
}

enum FlashAction {
    Scan,
    Extract(PathBuf),
    SelectDir(PathBuf),
    StartFlash,
    Cancel,
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    page_header(
        ui,
        "Fastboot ROM Flasher (MiFlash)",
        "Non-blocking ROM scanner, safe atomic .tgz extraction, .sh/.bat parser, and streaming sparse Fastboot execution with live throughput.",
    );

    let mut action: Option<FlashAction> = None;

    card(ui, |ui| {
        ui.label(
            egui::RichText::new("1. Locate Fastboot ROM (.tgz or Extracted Folder)")
                .color(TEXT_PRIMARY)
                .strong(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    egui::TextEdit::singleline(&mut app.flash.scan_dir)
                        .hint_text("Directory containing Fastboot ROMs")
                        .desired_width(340.0),
                )
                .changed()
            {
                app.prefs.flash_scan_dir = app.flash.scan_dir.clone();
            }
            #[cfg(not(target_os = "android"))]
            if secondary_button(ui, "Pick Folder").clicked() {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    app.flash.scan_dir = folder.to_string_lossy().to_string();
                    app.prefs.flash_scan_dir = app.flash.scan_dir.clone();
                    action = Some(FlashAction::Scan);
                }
            }
            #[cfg(not(target_os = "android"))]
            if secondary_button(ui, "Pick .tgz").clicked() {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("Fastboot ROM (.tgz)", &["tgz", "gz"])
                    .pick_file()
                {
                    action = Some(FlashAction::Extract(file));
                }
            }
            ui.add_enabled_ui(!app.flash.scanning, |ui| {
                if secondary_button(ui, "Scan").clicked() {
                    action = Some(FlashAction::Scan);
                }
            });
            if app.flash.scanning {
                ui.spinner();
            }
        });

        if !app.flash.scanned_roms.is_empty() {
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(165.0).show(ui, |ui| {
                for rom in &app.flash.scanned_roms {
                    ui.horizontal(|ui| {
                        match rom.kind {
                            RomKind::TgzArchive => badge(ui, "TGZ", ACCENT),
                            RomKind::ExtractedDir => badge(ui, "FOLDER", SUCCESS),
                        }
                        ui.label(egui::RichText::new(&rom.name).color(TEXT_PRIMARY));
                        if let Some(sz) = rom.size_bytes {
                            ui.label(
                                egui::RichText::new(format_bytes(sz))
                                    .color(TEXT_SECONDARY)
                                    .size(11.5),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if rom.kind == RomKind::TgzArchive {
                                ui.add_enabled_ui(!app.flash.busy, |ui| {
                                    if secondary_button(ui, "Extract").clicked() {
                                        action = Some(FlashAction::Extract(rom.path.clone()));
                                    }
                                });
                            } else if secondary_button(ui, "Select").clicked() {
                                action = Some(FlashAction::SelectDir(rom.path.clone()));
                            }
                        });
                    });
                    ui.add_space(3.0);
                }
            });
        }
    });

    if app.flash.selected_rom_dir.is_some() || app.flash.busy {
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.label(
                egui::RichText::new("2. Flash Mode, Step Preview & Execution")
                    .color(TEXT_PRIMARY)
                    .strong(),
            );
            if let Some(dir) = &app.flash.selected_rom_dir {
                ui.label(
                    egui::RichText::new(format!("Selected: {}", dir.display()))
                        .color(TEXT_SECONDARY)
                        .size(12.0),
                );
            }
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            let mut changed = false;
            for (idx, s) in app.flash.scripts.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .radio_value(&mut app.flash.selected_script_idx, idx, &s.label)
                        .clicked()
                    {
                        changed = true;
                    }
                    if s.locks_bootloader {
                        badge(ui, "LOCKS BOOTLOADER", DANGER);
                    }
                });
            }
            if changed {
                if let Some(s) = app.flash.scripts.get(app.flash.selected_script_idx) {
                    app.flash.parsed_steps = parse_flash_script(&s.path).unwrap_or_default();
                    app.flash.confirm_lock = false;
                }
            }

            let is_lock = app
                .flash
                .scripts
                .get(app.flash.selected_script_idx)
                .map(|s| s.locks_bootloader)
                .unwrap_or(false);

            if is_lock {
                ui.add_space(6.0);
                inset_panel(ui, |ui| {
                    ui.checkbox(
                        &mut app.flash.confirm_lock,
                        egui::RichText::new(
                            "I understand locking the bootloader on a mismatched region ROM can brick the device.",
                        )
                        .color(WARNING),
                    );
                });
            }

            if !app.flash.parsed_steps.is_empty() {
                ui.add_space(8.0);
                egui::CollapsingHeader::new(format!(
                    "Preview Parsed Fastboot Steps ({})",
                    app.flash.parsed_steps.len()
                ))
                .show(ui, |ui| {
                    inset_panel(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                            for (i, step) in app.flash.parsed_steps.iter().enumerate() {
                                ui.monospace(format!("{:>3}. {}", i + 1, step.display_summary()));
                            }
                        });
                    });
                });
            }

            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                let can_flash = !app.flash.busy
                    && !app.flash.parsed_steps.is_empty()
                    && (!is_lock || app.flash.confirm_lock);
                if !app.flash.busy {
                    ui.add_enabled_ui(can_flash, |ui| {
                        if primary_button(ui, "Start Flashing").clicked() {
                            action = Some(FlashAction::StartFlash);
                        }
                    });
                } else if danger_button(ui, "Cancel").clicked() {
                    action = Some(FlashAction::Cancel);
                }
                if app.flash.busy {
                    ui.spinner();
                }
                if !app.flash.status.is_empty() {
                    ui.label(egui::RichText::new(&app.flash.status).color(TEXT_PRIMARY));
                }
            });

            if app.flash.progress > 0.0 || app.flash.busy {
                ui.add_space(8.0);
                let detail = if app.flash.transfer_detail.is_empty() {
                    None
                } else {
                    Some(app.flash.transfer_detail.as_str())
                };
                progress_bar(ui, app.flash.progress, detail);
                if !app.flash.transfer_detail.is_empty() {
                    ui.label(
                        egui::RichText::new(&app.flash.transfer_detail)
                            .color(INFO)
                            .size(11.5),
                    );
                }
            }
        });
    }

    if !app.flash.log_lines.is_empty() {
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Flash Output").color(TEXT_PRIMARY).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(ui, "Copy Output").clicked() {
                        ui.ctx().copy_text(app.flash.log_lines.join("\n"));
                    }
                });
            });
            ui.add_space(6.0);
            inset_panel(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(170.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &app.flash.log_lines {
                            ui.monospace(line);
                        }
                    });
            });
        });
    }

    if let Some(act) = action {
        match act {
            FlashAction::Scan => app.spawn_scan_roms(),
            FlashAction::Extract(path) => app.spawn_extract_rom(path),
            FlashAction::SelectDir(dir) => app.select_rom_dir(dir),
            FlashAction::StartFlash => app.spawn_flash_execute(),
            FlashAction::Cancel => {
                app.flash.cancel_flag.store(true, Ordering::Relaxed);
                app.flash.status = "Cancelling operation...".into();
            }
        }
    }
}
