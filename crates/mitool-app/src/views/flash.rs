use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::app::MiToolApp;
use crate::theme::{badge, card, danger_button, primary_button, DANGER, MI_ORANGE, SUCCESS, TEXT_SECONDARY, WARNING};
use mitool_core::flash::{available_flash_scripts, parse_flash_script, FlashScriptInfo, FlashStep, RomEntry, RomKind};
use mitool_core::system::format_bytes;

pub struct FlashViewState {
    pub scan_dir: String,
    pub scanned_roms: Vec<RomEntry>,
    pub selected_rom_dir: Option<PathBuf>,
    pub scripts: Vec<FlashScriptInfo>,
    pub selected_script_idx: usize,
    pub parsed_steps: Vec<FlashStep>,
    pub confirm_lock: bool,
    pub busy: bool,
    pub cancel_flag: Arc<AtomicBool>,
    pub progress: f32,
    pub status: String,
    pub log_lines: Vec<String>,
}

impl Default for FlashViewState {
    fn default() -> Self {
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .to_string_lossy()
            .to_string();
        Self {
            scan_dir: dir,
            scanned_roms: Vec::new(),
            selected_rom_dir: None,
            scripts: Vec::new(),
            selected_script_idx: 0,
            parsed_steps: Vec::new(),
            confirm_lock: false,
            busy: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            progress: 0.0,
            status: String::new(),
            log_lines: Vec::new(),
        }
    }
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    ui.heading("Fastboot ROM Flasher (MiFlash)");
    ui.label(
        egui::RichText::new(
            "Scan and safely extract .tgz archives, parse .sh/.bat flash scripts, and flash natively over pure-Rust Fastboot on Linux, Windows, and Android.",
        )
        .color(TEXT_SECONDARY),
    );
    ui.add_space(10.0);

    card(ui, |ui| {
        ui.label(egui::RichText::new("1. Locate Fastboot ROM (.tgz or Extracted Folder)").strong());
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut app.flash.scan_dir)
                    .hint_text("Directory containing Fastboot ROMs")
                    .desired_width(360.0),
            );
            #[cfg(not(target_os = "android"))]
            if ui.button("Pick Folder").clicked() {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    app.flash.scan_dir = folder.to_string_lossy().to_string();
                    app.scan_roms();
                }
            }
            #[cfg(not(target_os = "android"))]
            if ui.button("Pick .tgz File").clicked() {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("Fastboot ROM (.tgz)", &["tgz", "gz"])
                    .pick_file()
                {
                    app.spawn_extract_rom(file);
                }
            }
            if ui.button("Scan").clicked() {
                app.scan_roms();
            }
        });

        if !app.flash.scanned_roms.is_empty() {
            ui.separator();
            egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                for rom in app.flash.scanned_roms.clone() {
                    ui.horizontal(|ui| {
                        match rom.kind {
                            RomKind::TgzArchive => badge(ui, "TGZ", MI_ORANGE),
                            RomKind::ExtractedDir => badge(ui, "FOLDER", SUCCESS),
                        }
                        ui.label(&rom.name);
                        if let Some(sz) = rom.size_bytes {
                            ui.small(egui::RichText::new(format_bytes(sz)).color(TEXT_SECONDARY));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if rom.kind == RomKind::TgzArchive {
                                ui.add_enabled_ui(!app.flash.busy, |ui| {
                                    if ui.button("Extract").clicked() {
                                        app.spawn_extract_rom(rom.path);
                                    }
                                });
                            } else if ui.button("Select").clicked() {
                                app.select_rom_dir(rom.path);
                            }
                        });
                    });
                }
            });
        }
    });

    if let Some(dir) = app.flash.selected_rom_dir.clone() {
        ui.add_space(10.0);
        card(ui, |ui| {
            ui.label(egui::RichText::new("2. Choose Flash Mode & Preview Steps").strong());
            ui.small(format!("Selected: {}", dir.display()));
            ui.separator();

            if app.flash.scripts.is_empty() {
                app.flash.scripts = available_flash_scripts(&dir);
                if let Some(first) = app.flash.scripts.first() {
                    app.flash.parsed_steps = parse_flash_script(&first.path).unwrap_or_default();
                }
            }

            let mut changed = false;
            for (idx, s) in app.flash.scripts.iter().enumerate() {
                ui.horizontal(|ui| {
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
                ui.add_space(4.0);
                ui.checkbox(
                    &mut app.flash.confirm_lock,
                    egui::RichText::new("I understand flashing with lock on the wrong region ROM can brick the device.")
                        .color(WARNING),
                );
            }

            ui.add_space(6.0);
            egui::CollapsingHeader::new(format!(
                "Preview Parsed Fastboot Steps ({})",
                app.flash.parsed_steps.len()
            ))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                    for (i, step) in app.flash.parsed_steps.iter().enumerate() {
                        ui.monospace(format!("{:>3}. {}", i + 1, step.display_summary()));
                    }
                });
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let can_flash = !app.flash.busy
                    && !app.flash.parsed_steps.is_empty()
                    && (!is_lock || app.flash.confirm_lock);
                if !app.flash.busy {
                    ui.add_enabled_ui(can_flash, |ui| {
                        if primary_button(ui, "Start Flashing").clicked() {
                            app.spawn_flash_execute();
                        }
                    });
                } else if danger_button(ui, "Cancel").clicked() {
                    app.flash.cancel_flag.store(true, Ordering::Relaxed);
                }
                if app.flash.busy {
                    ui.spinner();
                }
                if !app.flash.status.is_empty() {
                    ui.label(&app.flash.status);
                }
            });

            if app.flash.progress > 0.0 || app.flash.busy {
                ui.add_space(6.0);
                ui.add(egui::ProgressBar::new(app.flash.progress).show_percentage());
            }
        });
    }

    if !app.flash.log_lines.is_empty() {
        ui.add_space(10.0);
        card(ui, |ui| {
            ui.label(egui::RichText::new("Flash Output").strong());
            egui::ScrollArea::vertical()
                .max_height(160.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &app.flash.log_lines {
                        ui.monospace(line);
                    }
                });
        });
    }
}
