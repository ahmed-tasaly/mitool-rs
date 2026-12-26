use crate::app::{AppTab, MiToolApp};
use crate::theme::{
    badge, card, danger_button, inset_panel, page_header, primary_button, secondary_button,
    status_dot_badge, ACCENT, DANGER, INFO, SUCCESS, TEXT_PRIMARY, TEXT_SECONDARY, WARNING,
};
use mitool_core::auth::ALL_ZONES;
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

fn contains_ignore_ascii_case(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    let n = needle_lower.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len())
        .any(|w| w.iter().zip(n).all(|(&a, &b)| a.to_ascii_lowercase() == b))
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    page_header(
        ui,
        "Bootloader Unlock (MiUnlockTool)",
        "Fetches single-use nonces, checks clear-data notice, requests encryptData from Xiaomi, and stages `oem unlock` over pure-Rust Fastboot.",
    );

    let has_session = app.unlock_session.is_some();
    let mut trigger_check = false;
    let mut trigger_unlock_product: Option<String> = None;
    let mut go_account = false;

    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Prerequisites").color(TEXT_PRIMARY).strong());
            if has_session {
                status_dot_badge(ui, "Account Ready", SUCCESS);
            } else {
                status_dot_badge(ui, "Sign In Required", WARNING);
                if secondary_button(ui, "Go to Account").clicked() {
                    go_account = true;
                }
            }
            ui.label(egui::RichText::new("Zone:").color(TEXT_SECONDARY));
            egui::ComboBox::from_id_salt("unlock_zone_combo")
                .selected_text(&app.account.selected_zone)
                .show_ui(ui, |ui| {
                    for &z in ALL_ZONES {
                        if ui
                            .selectable_value(&mut app.account.selected_zone, z.to_string(), z)
                            .changed()
                        {
                            app.prefs.selected_zone = z.to_string();
                        }
                    }
                });
        });

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(has_session && !app.unlock.busy, |ui| {
                if primary_button(ui, "1. Check Device & Notice").clicked() {
                    trigger_check = true;
                }
            });
            if app.unlock.busy {
                ui.spinner();
            }
            if !app.unlock.status.is_empty() {
                ui.label(egui::RichText::new(&app.unlock.status).color(TEXT_SECONDARY));
            }
        });

        if let Some(notice) = &app.unlock.notice {
            ui.add_space(10.0);
            inset_panel(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(format!("Device Codename: {}", notice.product))
                            .color(TEXT_PRIMARY)
                            .strong()
                            .size(14.5),
                    );
                    if notice.will_erase_data {
                        badge(ui, "WILL ERASE ALL USER DATA", DANGER);
                    } else {
                        badge(ui, "Will NOT erase user data", SUCCESS);
                    }
                });
                if !notice.notice.is_empty() {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(&notice.notice).color(TEXT_SECONDARY));
                }
                ui.add_space(8.0);
                ui.add_enabled_ui(!app.unlock.busy, |ui| {
                    if danger_button(ui, "2. Confirm & Unlock Bootloader").clicked() {
                        trigger_unlock_product = Some(notice.product.clone());
                    }
                });
            });
        }

        if let Some(res) = &app.unlock.result {
            ui.add_space(10.0);
            inset_panel(ui, |ui| {
                status_dot_badge(ui, "Unlock Successful", SUCCESS);
                ui.add_space(4.0);
                ui.label(format!("Product: {}", res.product));
                ui.monospace(format!("Fastboot output: {}", res.fastboot_output));
            });
        }

        if let Some(err) = &app.unlock.error_msg {
            ui.add_space(10.0);
            inset_panel(ui, |ui| {
                status_dot_badge(ui, "Unlock Failed", DANGER);
                ui.add_space(4.0);
                ui.label(egui::RichText::new(err).color(DANGER));
            });
        }
    });

    ui.add_space(12.0);
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("Mi Unlock Error Codes Reference")
                    .color(TEXT_PRIMARY)
                    .strong(),
            );
            if secondary_button(
                ui,
                if app.unlock.show_codes { "Hide" } else { "Show All" },
            )
            .clicked()
            {
                app.unlock.show_codes = !app.unlock.show_codes;
            }
            ui.add(
                egui::TextEdit::singleline(&mut app.unlock.code_filter)
                    .hint_text("Search code or keyword (e.g. 20036)")
                    .desired_width(240.0),
            );
        });

        if app.unlock.show_codes || !app.unlock.code_filter.trim().is_empty() {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);
            let q = app.unlock.code_filter.trim().to_ascii_lowercase();
            let mut code_buf = String::with_capacity(12);
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for entry in all_unlock_codes() {
                    if !q.is_empty() {
                        code_buf.clear();
                        use std::fmt::Write as _;
                        let _ = write!(&mut code_buf, "{}", entry.code);
                        let matched = contains_ignore_ascii_case(&code_buf, &q)
                            || contains_ignore_ascii_case(entry.title, &q)
                            || contains_ignore_ascii_case(entry.cause, &q)
                            || contains_ignore_ascii_case(entry.solution, &q);
                        if !matched {
                            continue;
                        }
                    }
                    inset_panel(ui, |ui| {
                        ui.horizontal(|ui| {
                            badge(ui, &entry.code.to_string(), ACCENT);
                            ui.label(
                                egui::RichText::new(entry.title)
                                    .color(TEXT_PRIMARY)
                                    .strong(),
                            );
                        });
                        ui.add_space(3.0);
                        ui.label(
                            egui::RichText::new(format!("Cause: {}", entry.cause))
                                .color(TEXT_SECONDARY)
                                .size(12.0),
                        );
                        ui.label(
                            egui::RichText::new(format!("Solution: {}", entry.solution))
                                .color(INFO)
                                .size(12.0),
                        );
                    });
                    ui.add_space(6.0);
                }
            });
        }
    });

    if go_account {
        app.active_tab = AppTab::Account;
    } else if trigger_check {
        app.spawn_unlock_check();
    } else if let Some(prod) = trigger_unlock_product {
        app.spawn_unlock_execute(prod);
    }
}
