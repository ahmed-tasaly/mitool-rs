use crate::app::{AppTab, MiToolApp};
use crate::theme::{badge, card, danger_button, primary_button, DANGER, MI_ORANGE, SUCCESS, TEXT_SECONDARY, WARNING};
use mitool_core::auth::{ALL_ZONES, SID_UNLOCK};
use mitool_core::unlock::{all_unlock_codes, ClearDeviceNotice, UnlockResult};

#[derive(Default)]
pub struct UnlockViewState {
    pub busy: bool,
    pub status: String,
    pub notice: Option<ClearDeviceNotice>,
    pub result: Option<UnlockResult>,
    pub error_msg: Option<String>,
    pub code_filter: String,
    pub show_codes: bool,
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    ui.heading("Bootloader Unlock (MiUnlockTool)");
    ui.label(
        egui::RichText::new(
            "Pure-Rust Xiaomi Mi Unlock client: fetches single-use nonces, checks clear-data notice, requests encryptData, and stages `oem unlock` over Fastboot.",
        )
        .color(TEXT_SECONDARY),
    );
    ui.add_space(10.0);

    let has_session = app.session_store.load(SID_UNLOCK).ok().flatten().is_some();

    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Prerequisites").strong());
            if has_session {
                badge(ui, "Account OK", SUCCESS);
            } else {
                badge(ui, "Sign In Required", WARNING);
                if ui.button("Go to Account").clicked() {
                    app.active_tab = AppTab::Account;
                }
            }
            ui.label("Zone:");
            egui::ComboBox::from_id_salt("unlock_zone_combo")
                .selected_text(&app.account.selected_zone)
                .show_ui(ui, |ui| {
                    for &z in ALL_ZONES {
                        ui.selectable_value(&mut app.account.selected_zone, z.to_string(), z);
                    }
                });
        });

        ui.separator();
        ui.horizontal(|ui| {
            ui.add_enabled_ui(has_session && !app.unlock.busy, |ui| {
                if primary_button(ui, "1. Check Device & Notice").clicked() {
                    app.spawn_unlock_check();
                }
            });
            if app.unlock.busy {
                ui.spinner();
            }
            if !app.unlock.status.is_empty() {
                ui.label(egui::RichText::new(&app.unlock.status).color(MI_ORANGE));
            }
        });

        if let Some(notice) = app.unlock.notice.clone() {
            ui.add_space(10.0);
            ui.separator();
            ui.label(
                egui::RichText::new(format!("Device Codename: {}", notice.product))
                    .strong()
                    .size(15.0),
            );
            if !notice.notice.is_empty() {
                ui.label(egui::RichText::new(&notice.notice).color(TEXT_SECONDARY));
            }
            if notice.will_erase_data {
                badge(ui, "WILL ERASE ALL USER DATA", DANGER);
            } else {
                badge(ui, "Will NOT erase user data", SUCCESS);
            }
            ui.add_space(8.0);
            ui.add_enabled_ui(!app.unlock.busy, |ui| {
                if danger_button(ui, "2. Confirm & Unlock Bootloader").clicked() {
                    app.spawn_unlock_execute(notice.product);
                }
            });
        }

        if let Some(res) = &app.unlock.result {
            ui.add_space(10.0);
            ui.separator();
            badge(ui, "UNLOCK SUCCESSFUL", SUCCESS);
            ui.label(format!("Product: {}", res.product));
            ui.label(format!("Fastboot output: {}", res.fastboot_output));
        }

        if let Some(err) = &app.unlock.error_msg {
            ui.add_space(10.0);
            ui.separator();
            badge(ui, "UNLOCK FAILED", DANGER);
            ui.label(egui::RichText::new(err).color(DANGER));
        }
    });

    ui.add_space(12.0);
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Mi Unlock Error Codes Reference").strong());
            if ui
                .button(if app.unlock.show_codes { "Hide" } else { "Show All" })
                .clicked()
            {
                app.unlock.show_codes = !app.unlock.show_codes;
            }
            ui.add(
                egui::TextEdit::singleline(&mut app.unlock.code_filter)
                    .hint_text("Filter by code or keyword (e.g. 20036)")
                    .desired_width(240.0),
            );
        });

        if app.unlock.show_codes || !app.unlock.code_filter.trim().is_empty() {
            ui.separator();
            let q = app.unlock.code_filter.trim().to_lowercase();
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for entry in all_unlock_codes() {
                    let hay = format!("{} {} {} {}", entry.code, entry.title, entry.cause, entry.solution).to_lowercase();
                    if !q.is_empty() && !hay.contains(&q) {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        badge(ui, &entry.code.to_string(), MI_ORANGE);
                        ui.label(egui::RichText::new(entry.title).strong());
                    });
                    ui.small(egui::RichText::new(format!("Cause: {}", entry.cause)).color(TEXT_SECONDARY));
                    ui.small(format!("Solution: {}", entry.solution));
                    ui.add_space(6.0);
                }
            });
        }
    });
}
