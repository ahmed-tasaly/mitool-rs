use crate::app::{AppTab, MiToolApp};
use crate::icons::{draw_icon, Icon};
use crate::theme::{
    badge, card, inset_panel, page_header, secondary_button, status_dot_badge, ACCENT, DANGER,
    INFO, SUCCESS, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY, WARNING,
};
use mitool_core::usb::UsbInterfaceKind;

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    page_header(
        ui,
        "Dashboard",
        "Unified Xiaomi toolkit — Bootloader Unlock, Fastboot Toolkit, Mi Community Auto-Apply, ROM Flasher, Mi Assistant & FCE",
    );

    let narrow = ui.available_width() < 680.0;

    // Top status strip (2 columns on desktop, stacked on mobile)
    if narrow {
        draw_usb_card(app, ui);
        ui.add_space(10.0);
        draw_account_health_card(app, ui);
    } else {
        ui.columns(2, |cols| {
            draw_usb_card(app, &mut cols[0]);
            draw_account_health_card(app, &mut cols[1]);
        });
    }

    ui.add_space(16.0);
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("Workspace Tools")
                .size(15.0)
                .color(TEXT_PRIMARY)
                .strong(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new("Shortcuts: Ctrl+1..9 tabs  •  F5 scan USB")
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
        });
    });
    ui.add_space(6.0);

    let tools: &[(AppTab, Icon, &str, &str)] = &[
        (
            AppTab::Unlock,
            Icon::Unlock,
            "Bootloader Unlock",
            "MiUnlockTool workflow with single-use nonces, clear-data notice, encryptData staging, and error code lookup.",
        ),
        (
            AppTab::Fastboot,
            Icon::Fastboot,
            "Fastboot Toolkit",
            "Live device variable inspector, power controls, single-partition flash/erase, A/B slot switch, and raw console.",
        ),
        (
            AppTab::Community,
            Icon::Community,
            "Mi Community Auto-Apply",
            "Check HyperOS/MIUI unlock status, apply manually, or schedule precision 00:00:00 GMT+8 SNTP auto-apply.",
        ),
        (
            AppTab::Flash,
            Icon::Flash,
            "Fastboot ROM Flasher",
            "Scan and safely extract .tgz packages, parse .sh/.bat scripts, and flash natively with live transfer telemetry.",
        ),
        (
            AppTab::Assistant,
            Icon::Assistant,
            "Mi Assistant (Recovery)",
            "Pure-Rust ADB-over-USB: device info, official OTA validation & sideload, recovery actions, FRP, and Sync v2.",
        ),
        (
            AppTab::Fce,
            Icon::Fce,
            "Firmware Extractor (FCE)",
            "Inspect remote OTA ZIPs & payload.bin over HTTP Range requests and batch-extract partitions without full downloads.",
        ),
    ];

    if narrow {
        for &(tab, icon, title, desc) in tools {
            draw_tool_card(app, ui, tab, icon, title, desc);
            ui.add_space(8.0);
        }
    } else {
        for pair in tools.chunks(2) {
            ui.columns(2, |cols| {
                for (i, &(tab, icon, title, desc)) in pair.iter().enumerate() {
                    draw_tool_card(app, &mut cols[i], tab, icon, title, desc);
                }
            });
            ui.add_space(8.0);
        }
    }

    if !app.diagnostics.notes.is_empty() {
        ui.add_space(6.0);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                draw_icon(ui, Icon::Shield, 15.0, INFO);
                ui.label(
                    egui::RichText::new("Platform & Driver Notes")
                        .color(TEXT_PRIMARY)
                        .strong(),
                );
            });
            ui.add_space(6.0);
            for note in &app.diagnostics.notes {
                ui.label(
                    egui::RichText::new(format!("• {note}"))
                        .color(TEXT_SECONDARY)
                        .size(12.5),
                );
            }
        });
    }
}

fn draw_usb_card(app: &mut MiToolApp, ui: &mut egui::Ui) {
    let mut trigger_scan = false;
    card(ui, |ui| {
        ui.horizontal(|ui| {
            draw_icon(ui, Icon::Usb, 16.0, ACCENT);
            ui.label(
                egui::RichText::new("Connected USB Devices")
                    .color(TEXT_PRIMARY)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!app.usb_scanning, egui::Button::new("Refresh"))
                    .clicked()
                {
                    trigger_scan = true;
                }
                ui.checkbox(&mut app.prefs.auto_scan_usb, "Auto");
            });
        });
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);

        if app.devices.is_empty() {
            inset_panel(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("No Fastboot or Mi Assistant devices detected")
                        .color(TEXT_PRIMARY)
                        .size(13.0),
                );
                ui.label(
                    egui::RichText::new(
                        "Connect your Xiaomi device via USB in Fastboot or Mi Assistant recovery mode.",
                    )
                    .color(TEXT_SECONDARY)
                    .size(12.0),
                );
            });
        } else {
            for dev in &app.devices {
                inset_panel(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (lbl, col) = match dev.kind {
                            UsbInterfaceKind::Fastboot => ("FASTBOOT", ACCENT),
                            UsbInterfaceKind::AdbOrAssistant => ("ASSISTANT", SUCCESS),
                        };
                        status_dot_badge(ui, lbl, col);
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new(dev.display_name())
                                    .color(TEXT_PRIMARY)
                                    .strong(),
                            );
                            if let Some(sn) = &dev.serial_number {
                                ui.label(
                                    egui::RichText::new(format!("Serial: {sn}"))
                                        .color(TEXT_SECONDARY)
                                        .size(11.5),
                                );
                            }
                        });
                    });
                });
                ui.add_space(4.0);
            }
        }
    });
    if trigger_scan {
        app.spawn_usb_scan(true);
    }
}

fn draw_account_health_card(app: &mut MiToolApp, ui: &mut egui::Ui) {
    let mut open_account = false;
    card(ui, |ui| {
        ui.horizontal(|ui| {
            draw_icon(ui, Icon::Account, 16.0, INFO);
            ui.label(
                egui::RichText::new("Sessions & Environment")
                    .color(TEXT_PRIMARY)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Manage Accounts").clicked() {
                    open_account = true;
                }
            });
        });
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);

        egui::Grid::new("dash_status_grid")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label(egui::RichText::new("Unlock API").color(TEXT_SECONDARY));
                if let Some(t) = &app.unlock_session {
                    status_dot_badge(ui, &format!("Signed in ({})", t.user_id), SUCCESS);
                } else {
                    status_dot_badge(ui, "Signed out", WARNING);
                }
                ui.end_row();

                ui.label(egui::RichText::new("Mi Community").color(TEXT_SECONDARY));
                if let Some(t) = &app.community_session {
                    status_dot_badge(ui, &format!("Signed in ({})", t.user_id), SUCCESS);
                } else {
                    status_dot_badge(ui, "Signed out", WARNING);
                }
                ui.end_row();

                ui.label(egui::RichText::new("Environment").color(TEXT_SECONDARY));
                ui.horizontal(|ui| {
                    badge(
                        ui,
                        &format!("{} / {}", app.diagnostics.os, app.diagnostics.arch),
                        INFO,
                    );
                    if app.diagnostics.udev_rules_installed {
                        status_dot_badge(ui, "USB Ready", SUCCESS);
                    } else {
                        status_dot_badge(ui, "udev Missing", DANGER);
                    }
                });
                ui.end_row();
            });
    });
    if open_account {
        app.active_tab = AppTab::Account;
    }
}

fn draw_tool_card(
    app: &mut MiToolApp,
    ui: &mut egui::Ui,
    tab: AppTab,
    icon: Icon,
    title: &str,
    desc: &str,
) {
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            draw_icon(ui, icon, 18.0, ACCENT);
            ui.label(
                egui::RichText::new(title)
                    .size(14.5)
                    .color(TEXT_PRIMARY)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(ui, "Open").clicked() {
                    app.active_tab = tab;
                }
            });
        });
        ui.add_space(6.0);
        ui.label(egui::RichText::new(desc).color(TEXT_SECONDARY).size(12.2));
    });
}
