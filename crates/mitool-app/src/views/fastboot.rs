use std::path::PathBuf;

use crate::app::MiToolApp;
use crate::theme::{
    badge, card, danger_button, inset_panel, page_header, primary_button, progress_bar,
    secondary_button, status_dot_badge, ACCENT, DANGER, INFO, SUCCESS, TEXT_PRIMARY,
    TEXT_SECONDARY, WARNING,
};
use mitool_core::usb::FastbootDeviceInfo;

const COMMON_PARTITIONS: &[&str] = &[
    "boot",
    "init_boot",
    "vendor_boot",
    "recovery",
    "dtbo",
    "vbmeta",
    "vbmeta_system",
    "super",
];

#[derive(Default)]
pub struct FastbootViewState {
    pub busy: bool,
    pub status: String,
    pub progress: f32,
    pub device_info: Option<FastbootDeviceInfo>,
    pub partition_name: String,
    pub image_path: String,
    pub erase_partition: String,
    pub pending_erase: Option<String>,
    pub custom_cmd_kind: FastbootConsoleMode,
    pub custom_cmd_arg: String,
    pub console_log: Vec<String>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum FastbootConsoleMode {
    #[default]
    GetVar,
    Oem,
}

impl FastbootViewState {
    pub fn new() -> Self {
        Self {
            partition_name: "boot".into(),
            ..Default::default()
        }
    }
}

enum FastbootAction {
    ReadInfo,
    Reboot,
    RebootBootloader,
    RebootFastboot,
    ContinueBoot,
    SetActive(String),
    FlashPartition { partition: String, path: PathBuf },
    ErasePartition(String),
    RunGetVar(String),
    RunOem(String),
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    page_header(
        ui,
        "Fastboot Toolkit",
        "Inspect live bootloader variables, control power states, flash or erase individual partitions, switch A/B slots, and run Fastboot queries over pure-Rust USB.",
    );

    let mut action: Option<FastbootAction> = None;

    // 1. Live Device Inspector + Power Controls
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Bootloader Inspector").color(TEXT_PRIMARY).strong());
            ui.add_enabled_ui(!app.fastboot.busy, |ui| {
                if primary_button(ui, "Read Device Vars").clicked() {
                    action = Some(FastbootAction::ReadInfo);
                }
            });
            if app.fastboot.busy {
                ui.spinner();
            }
            if !app.fastboot.status.is_empty() {
                ui.label(egui::RichText::new(&app.fastboot.status).color(TEXT_SECONDARY));
            }
        });

        if let Some(info) = &app.fastboot.device_info {
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(8.0);

            ui.horizontal_wrapped(|ui| {
                if !info.product.is_empty() {
                    badge(ui, &format!("Product: {}", info.product), INFO);
                }
                if !info.unlocked.is_empty() {
                    let is_unlocked = info.unlocked.eq_ignore_ascii_case("yes")
                        || info.unlocked.eq_ignore_ascii_case("true");
                    status_dot_badge(
                        ui,
                        if is_unlocked { "Unlocked" } else { "Locked" },
                        if is_unlocked { SUCCESS } else { WARNING },
                    );
                }
                if !info.current_slot.is_empty() {
                    badge(ui, &format!("Slot: {}", info.current_slot), ACCENT);
                }
                if !info.anti.is_empty() {
                    badge(ui, &format!("Anti-Rollback: {}", info.anti), WARNING);
                }
            });

            ui.add_space(8.0);
            inset_panel(ui, |ui| {
                egui::Grid::new("fb_vars_grid")
                    .num_columns(4)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        let rows = [
                            ("Serial", info.serialno.as_str(), "Max Download", info.max_download_size.as_str()),
                            ("Secure Boot", info.secure.as_str(), "Slot Count", info.slot_count.as_str()),
                            ("Bootloader", info.version_bootloader.as_str(), "Battery", info.battery_voltage.as_str()),
                        ];
                        for (k1, v1, k2, v2) in rows {
                            ui.label(egui::RichText::new(k1).color(TEXT_SECONDARY).size(12.0));
                            ui.monospace(if v1.is_empty() { "-" } else { v1 });
                            ui.label(egui::RichText::new(k2).color(TEXT_SECONDARY).size(12.0));
                            ui.monospace(if v2.is_empty() { "-" } else { v2 });
                            ui.end_row();
                        }
                    });
            });
        }

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Power & Slots:").color(TEXT_SECONDARY));
            ui.add_enabled_ui(!app.fastboot.busy, |ui| {
                if secondary_button(ui, "Reboot System").clicked() {
                    action = Some(FastbootAction::Reboot);
                }
                if secondary_button(ui, "Reboot Bootloader").clicked() {
                    action = Some(FastbootAction::RebootBootloader);
                }
                if secondary_button(ui, "Reboot Fastbootd").clicked() {
                    action = Some(FastbootAction::RebootFastboot);
                }
                if secondary_button(ui, "Continue Boot").clicked() {
                    action = Some(FastbootAction::ContinueBoot);
                }
                if secondary_button(ui, "Set Slot A").clicked() {
                    action = Some(FastbootAction::SetActive("a".into()));
                }
                if secondary_button(ui, "Set Slot B").clicked() {
                    action = Some(FastbootAction::SetActive("b".into()));
                }
            });
        });
    });

    ui.add_space(12.0);

    // 2. Single Partition Flasher & Eraser
    card(ui, |ui| {
        ui.label(
            egui::RichText::new("Flash Single Partition Image")
                .color(TEXT_PRIMARY)
                .strong(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Partition:").color(TEXT_SECONDARY));
            ui.add(
                egui::TextEdit::singleline(&mut app.fastboot.partition_name)
                    .hint_text("e.g. boot, init_boot, recovery")
                    .desired_width(140.0),
            );
            for &preset in COMMON_PARTITIONS {
                if ui
                    .selectable_label(app.fastboot.partition_name == preset, preset)
                    .clicked()
                {
                    app.fastboot.partition_name = preset.to_string();
                }
            }
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Image (.img):").color(TEXT_SECONDARY));
            ui.add(
                egui::TextEdit::singleline(&mut app.fastboot.image_path)
                    .hint_text("Path to partition image file")
                    .desired_width(320.0),
            );
            #[cfg(not(target_os = "android"))]
            if secondary_button(ui, "Browse").clicked() {
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("Partition Image", &["img", "bin"])
                    .pick_file()
                {
                    app.fastboot.image_path = p.to_string_lossy().to_string();
                }
            }
            let can_flash = !app.fastboot.busy
                && !app.fastboot.partition_name.trim().is_empty()
                && !app.fastboot.image_path.trim().is_empty();
            ui.add_enabled_ui(can_flash, |ui| {
                if primary_button(ui, "Flash Partition").clicked() {
                    action = Some(FastbootAction::FlashPartition {
                        partition: app.fastboot.partition_name.trim().to_string(),
                        path: PathBuf::from(app.fastboot.image_path.trim()),
                    });
                }
            });
        });

        if app.fastboot.progress > 0.0 || app.fastboot.busy {
            ui.add_space(8.0);
            progress_bar(ui, app.fastboot.progress, None);
        }

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Erase Partition:").color(TEXT_SECONDARY));
            ui.add(
                egui::TextEdit::singleline(&mut app.fastboot.erase_partition)
                    .hint_text("e.g. cache, userdata, metadata")
                    .desired_width(180.0),
            );
            ui.add_enabled_ui(
                !app.fastboot.busy && !app.fastboot.erase_partition.trim().is_empty(),
                |ui| {
                    if danger_button(ui, "Erase").clicked() {
                        app.fastboot.pending_erase =
                            Some(app.fastboot.erase_partition.trim().to_string());
                    }
                },
            );
        });
    });

    ui.add_space(12.0);

    // 3. Interactive Fastboot Query Console
    card(ui, |ui| {
        ui.label(
            egui::RichText::new("Fastboot Command Console")
                .color(TEXT_PRIMARY)
                .strong(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(
                &mut app.fastboot.custom_cmd_kind,
                FastbootConsoleMode::GetVar,
                "getvar",
            );
            ui.selectable_value(
                &mut app.fastboot.custom_cmd_kind,
                FastbootConsoleMode::Oem,
                "oem",
            );
            let hint = match app.fastboot.custom_cmd_kind {
                FastbootConsoleMode::GetVar => "Variable name (e.g. all, anti, product, unlocked)",
                FastbootConsoleMode::Oem => "OEM subcommand (e.g. device-info, get_token)",
            };
            ui.add(
                egui::TextEdit::singleline(&mut app.fastboot.custom_cmd_arg)
                    .hint_text(hint)
                    .desired_width(280.0),
            );
            ui.add_enabled_ui(
                !app.fastboot.busy && !app.fastboot.custom_cmd_arg.trim().is_empty(),
                |ui| {
                    if primary_button(ui, "Run").clicked() {
                        let arg = app.fastboot.custom_cmd_arg.trim().to_string();
                        action = Some(match app.fastboot.custom_cmd_kind {
                            FastbootConsoleMode::GetVar => FastbootAction::RunGetVar(arg),
                            FastbootConsoleMode::Oem => FastbootAction::RunOem(arg),
                        });
                    }
                },
            );
            if !app.fastboot.console_log.is_empty() && secondary_button(ui, "Clear").clicked() {
                app.fastboot.console_log.clear();
            }
        });

        if !app.fastboot.console_log.is_empty() {
            ui.add_space(8.0);
            inset_panel(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &app.fastboot.console_log {
                            ui.monospace(line);
                        }
                    });
            });
        }
    });

    // Erase confirmation modal
    if let Some(part) = app.fastboot.pending_erase.clone() {
        egui::Window::new("Confirm Partition Erase")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                badge(ui, "DESTRUCTIVE FASTBOOT ERASE", DANGER);
                ui.add_space(8.0);
                ui.label(format!(
                    "Are you sure you want to run `fastboot erase {part}`?"
                ));
                ui.label(
                    egui::RichText::new("Erasing critical partitions can prevent booting.")
                        .color(WARNING)
                        .size(12.0),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if danger_button(ui, "Confirm Erase").clicked() {
                        app.fastboot.pending_erase = None;
                        action = Some(FastbootAction::ErasePartition(part));
                    }
                    if secondary_button(ui, "Cancel").clicked() {
                        app.fastboot.pending_erase = None;
                    }
                });
            });
    }

    if let Some(act) = action {
        match act {
            FastbootAction::ReadInfo => app.spawn_fastboot_read_info(),
            FastbootAction::Reboot => app.spawn_fastboot_simple("reboot"),
            FastbootAction::RebootBootloader => app.spawn_fastboot_simple("reboot-bootloader"),
            FastbootAction::RebootFastboot => app.spawn_fastboot_simple("reboot-fastboot"),
            FastbootAction::ContinueBoot => app.spawn_fastboot_simple("continue"),
            FastbootAction::SetActive(slot) => app.spawn_fastboot_set_active(slot),
            FastbootAction::FlashPartition { partition, path } => {
                app.spawn_fastboot_flash_partition(partition, path);
            }
            FastbootAction::ErasePartition(part) => app.spawn_fastboot_erase(part),
            FastbootAction::RunGetVar(var) => app.spawn_fastboot_getvar(var),
            FastbootAction::RunOem(cmd) => app.spawn_fastboot_oem(cmd),
        }
    }
}
