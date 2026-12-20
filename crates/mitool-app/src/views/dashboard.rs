use crate::app::{AppTab, MiToolApp};
use crate::theme::{badge, card, primary_button, DANGER, MI_ORANGE, SUCCESS, TEXT_SECONDARY, WARNING};
use mitool_core::auth::{SID_COMMUNITY, SID_UNLOCK};
use mitool_core::usb::UsbInterfaceKind;

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    ui.heading("Dashboard");
    ui.label(
        egui::RichText::new(
            "Unified Xiaomi toolkit — Bootloader Unlock, Mi Community Auto-Apply, Fastboot Flasher, Mi Assistant & Remote Firmware Extractor",
        )
        .color(TEXT_SECONDARY),
    );
    ui.add_space(10.0);

    // Status cards row
    ui.columns(2, |cols| {
        card(&mut cols[0], |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Connected USB Devices").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Refresh").clicked() {
                        app.refresh_devices();
                    }
                });
            });
            ui.separator();
            if app.devices.is_empty() {
                ui.label(
                    egui::RichText::new("No Fastboot or Mi Assistant devices detected.")
                        .color(TEXT_SECONDARY),
                );
                ui.small("Connect your Xiaomi phone via USB in Fastboot or Mi Assistant mode.");
            } else {
                for dev in &app.devices {
                    ui.horizontal(|ui| {
                        let col = match dev.kind {
                            UsbInterfaceKind::Fastboot => MI_ORANGE,
                            UsbInterfaceKind::AdbOrAssistant => SUCCESS,
                        };
                        badge(ui, &dev.kind.to_string(), col);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(dev.display_name()).strong());
                            if let Some(sn) = &dev.serial_number {
                                ui.small(format!("Serial: {sn}"));
                            }
                        });
                    });
                }
            }
        });

        card(&mut cols[1], |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Xiaomi Account Sessions").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Manage").clicked() {
                        app.active_tab = AppTab::Account;
                    }
                });
            });
            ui.separator();
            let unlock_tok = app.session_store.load(SID_UNLOCK).ok().flatten();
            let comm_tok = app.session_store.load(SID_COMMUNITY).ok().flatten();

            ui.horizontal(|ui| {
                ui.label("Unlock API:");
                if let Some(t) = unlock_tok {
                    badge(ui, &format!("Logged in ({})", t.user_id), SUCCESS);
                } else {
                    badge(ui, "Signed out", WARNING);
                }
            });
            ui.horizontal(|ui| {
                ui.label("Mi Community:");
                if let Some(t) = comm_tok {
                    badge(ui, &format!("Logged in ({})", t.user_id), SUCCESS);
                } else {
                    badge(ui, "Signed out", WARNING);
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(format!("Platform: {} ({})", app.diagnostics.os, app.diagnostics.arch));
                if app.diagnostics.udev_rules_installed {
                    badge(ui, "USB Ready", SUCCESS);
                } else {
                    badge(ui, "udev rules missing", DANGER);
                }
            });
        });
    });

    ui.add_space(12.0);
    ui.label(egui::RichText::new("Tools").strong().size(16.0));
    ui.add_space(4.0);

    let tools = [
        (
            AppTab::Unlock,
            "Unlock Bootloader",
            "Full MiUnlockTool workflow with clear-data notice, nonce refresh, encryptData staging, and error code reference.",
        ),
        (
            AppTab::Community,
            "Mi Community Auto-Apply",
            "Check unlock authorization status, apply manually, or schedule precision 00:00:00 GMT+8 SNTP auto-apply.",
        ),
        (
            AppTab::Flash,
            "Flash Fastboot ROM",
            "Scan and safely extract .tgz archives, parse .sh/.bat scripts, and flash natively over pure-Rust Fastboot.",
        ),
        (
            AppTab::Assistant,
            "Mi Assistant",
            "Recovery mode ADB-over-USB: read device info, OTA-validated sideload, format/wipe/reboot, FRP, LIS2/RCV2 file pull.",
        ),
        (
            AppTab::Fce,
            "Firmware Extractor (FCE)",
            "Inspect remote OTA ZIP archives via HTTP Range requests and extract specific files or payload.bin partitions.",
        ),
        (
            AppTab::Logs,
            "Logs & Diagnostics",
            "View live operation logs, export log files, and configure Linux udev rules / USB troubleshooting.",
        ),
    ];

    for pair in tools.chunks(2) {
        ui.columns(2, |cols| {
            for (i, (tab, title, desc)) in pair.iter().enumerate() {
                card(&mut cols[i], |ui| {
                    ui.label(egui::RichText::new(*title).strong().size(15.5));
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(*desc).color(TEXT_SECONDARY).small());
                    ui.add_space(8.0);
                    if primary_button(ui, "Open").clicked() {
                        app.active_tab = *tab;
                    }
                });
            }
        });
        ui.add_space(6.0);
    }

    if !app.diagnostics.notes.is_empty() {
        ui.add_space(6.0);
        card(ui, |ui| {
            ui.label(egui::RichText::new("Platform Notes").strong());
            for note in &app.diagnostics.notes {
                ui.label(egui::RichText::new(format!("• {note}")).color(TEXT_SECONDARY).small());
            }
        });
    }
}
