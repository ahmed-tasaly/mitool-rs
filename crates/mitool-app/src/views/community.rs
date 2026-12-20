use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::app::{AppTab, MiToolApp};
use crate::theme::{badge, card, danger_button, primary_button, DANGER, MI_ORANGE, SUCCESS, TEXT_SECONDARY, WARNING};
use mitool_core::auth::SID_COMMUNITY;
use mitool_core::community::{ApplyOutcome, StateOutcome};

pub struct CommunityViewState {
    pub busy: bool,
    pub delay_ms: String,
    pub repeat_daily: bool,
    pub state: Option<StateOutcome>,
    pub last_apply: Option<ApplyOutcome>,
    pub info_json: Option<String>,
    pub scheduler_running: bool,
    pub cancel_flag: Arc<AtomicBool>,
    pub beijing_clock: String,
    pub target_time: String,
    pub remaining_text: String,
    pub warmed_up: bool,
    pub status_line: String,
}

impl Default for CommunityViewState {
    fn default() -> Self {
        Self {
            busy: false,
            delay_ms: "500".into(),
            repeat_daily: true,
            state: None,
            last_apply: None,
            info_json: None,
            scheduler_running: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            beijing_clock: "--:--:--".into(),
            target_time: "--:--:--".into(),
            remaining_text: "Idle".into(),
            warmed_up: false,
            status_line: String::new(),
        }
    }
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    ui.heading("Mi Community & Auto-Apply");
    ui.label(
        egui::RichText::new(
            "Check bootloader unlock authorization status, apply manually, or run the precision SNTP midnight (GMT+8) scheduler.",
        )
        .color(TEXT_SECONDARY),
    );
    ui.add_space(10.0);

    let has_session = app.session_store.load(SID_COMMUNITY).ok().flatten().is_some();

    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Account Status").strong());
            if has_session {
                badge(ui, "Mi Community Ready", SUCCESS);
            } else {
                badge(ui, "Sign In Required", WARNING);
                if ui.button("Go to Account").clicked() {
                    app.active_tab = AppTab::Account;
                }
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.add_enabled_ui(has_session && !app.community.busy, |ui| {
                if ui.button("Check Unlock Status").clicked() {
                    app.spawn_community_check();
                }
                if ui.button("Fetch Account Info").clicked() {
                    app.spawn_community_info();
                }
                if primary_button(ui, "Apply Now").clicked() {
                    app.spawn_community_apply_now();
                }
            });
            if app.community.busy {
                ui.spinner();
            }
        });

        if let Some(st) = &app.community.state {
            ui.add_space(8.0);
            let col = match st.code {
                1 => SUCCESS,
                2 => MI_ORANGE,
                _ => WARNING,
            };
            ui.horizontal(|ui| {
                badge(ui, &format!("STATE {}", st.code), col);
                ui.label(&st.message);
            });
        }

        if let Some(ap) = &app.community.last_apply {
            ui.add_space(6.0);
            let col = match ap.code {
                1 => SUCCESS,
                3 => WARNING,
                _ => DANGER,
            };
            ui.horizontal(|ui| {
                badge(ui, &format!("APPLY {}", ap.code), col);
                ui.label(&ap.message);
            });
        }

        if let Some(info) = &app.community.info_json {
            ui.add_space(6.0);
            egui::CollapsingHeader::new("Raw Community Account Info").show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                    ui.monospace(info);
                });
            });
        }
    });

    ui.add_space(12.0);
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Precision Midnight Auto-Apply Scheduler (GMT+8)").strong());
            if app.community.scheduler_running {
                badge(ui, "RUNNING", SUCCESS);
            } else {
                badge(ui, "STOPPED", TEXT_SECONDARY);
            }
            if app.community.warmed_up {
                badge(ui, "CONNECTION WARMED", MI_ORANGE);
            }
        });
        ui.separator();

        ui.horizontal(|ui| {
            ui.label("Lead delay before 00:00:00 GMT+8 (ms):");
            ui.add(egui::TextEdit::singleline(&mut app.community.delay_ms).desired_width(90.0));
            ui.checkbox(&mut app.community.repeat_daily, "Retry daily until granted");
        });

        ui.add_space(8.0);
        ui.columns(3, |cols| {
            cols[0].label(egui::RichText::new("Beijing Time (NTP)").color(TEXT_SECONDARY).small());
            cols[0].label(egui::RichText::new(&app.community.beijing_clock).monospace().size(18.0));

            cols[1].label(egui::RichText::new("Target Fire Time").color(TEXT_SECONDARY).small());
            cols[1].label(egui::RichText::new(&app.community.target_time).monospace().size(18.0));

            cols[2].label(egui::RichText::new("Countdown").color(TEXT_SECONDARY).small());
            cols[2].label(
                egui::RichText::new(&app.community.remaining_text)
                    .monospace()
                    .size(18.0)
                    .color(MI_ORANGE),
            );
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if !app.community.scheduler_running {
                ui.add_enabled_ui(has_session, |ui| {
                    if primary_button(ui, "Start Auto-Apply").clicked() {
                        let delay_ms = app.community.delay_ms.trim().parse::<i64>().unwrap_or(500);
                        let repeat = app.community.repeat_daily;
                        app.spawn_community_scheduler(delay_ms, repeat);
                    }
                });
            } else if danger_button(ui, "Stop Scheduler").clicked() {
                app.community.cancel_flag.store(true, Ordering::Relaxed);
                app.community.status_line = "Stopping scheduler...".into();
            }
            if !app.community.status_line.is_empty() {
                ui.label(egui::RichText::new(&app.community.status_line).color(TEXT_SECONDARY));
            }
        });
    });
}
