use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::app::{AppTab, MiToolApp};
use crate::theme::{
    badge, card, danger_button, inset_panel, page_header, primary_button, secondary_button,
    status_dot_badge, ACCENT, DANGER, INFO, SUCCESS, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
    WARNING,
};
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

impl CommunityViewState {
    pub fn new(delay_ms: String, repeat_daily: bool) -> Self {
        Self {
            busy: false,
            delay_ms,
            repeat_daily,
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

enum CommunityAction {
    GoAccount,
    CheckState,
    FetchInfo,
    ApplyNow,
    StartScheduler { delay_ms: i64, repeat: bool },
    StopScheduler,
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    page_header(
        ui,
        "Mi Community & Midnight Auto-Apply",
        "Check bootloader unlock authorization status, apply manually, or run the precision SNTP 00:00:00 GMT+8 scheduler with keep-alive warm-up.",
    );

    let has_session = app.community_session.is_some();
    let mut action: Option<CommunityAction> = None;

    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Account Status").color(TEXT_PRIMARY).strong());
            if has_session {
                status_dot_badge(ui, "Mi Community Ready", SUCCESS);
            } else {
                status_dot_badge(ui, "Sign In Required", WARNING);
                if secondary_button(ui, "Go to Account").clicked() {
                    action = Some(CommunityAction::GoAccount);
                }
            }
        });
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(has_session && !app.community.busy, |ui| {
                if secondary_button(ui, "Check Unlock Status").clicked() {
                    action = Some(CommunityAction::CheckState);
                }
                if secondary_button(ui, "Fetch Account Info").clicked() {
                    action = Some(CommunityAction::FetchInfo);
                }
                if primary_button(ui, "Apply Now").clicked() {
                    action = Some(CommunityAction::ApplyNow);
                }
            });
            if app.community.busy {
                ui.spinner();
            }
        });

        if let Some(st) = &app.community.state {
            ui.add_space(10.0);
            let col = match st.code {
                1 => SUCCESS,
                2 => INFO,
                _ => WARNING,
            };
            inset_panel(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    badge(ui, &format!("STATE {}", st.code), col);
                    ui.label(egui::RichText::new(&st.message).color(TEXT_PRIMARY));
                });
            });
        }

        if let Some(ap) = &app.community.last_apply {
            ui.add_space(6.0);
            let col = match ap.code {
                1 => SUCCESS,
                3 => WARNING,
                _ => DANGER,
            };
            inset_panel(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    badge(ui, &format!("APPLY {}", ap.code), col);
                    ui.label(egui::RichText::new(&ap.message).color(TEXT_PRIMARY));
                });
            });
        }

        if let Some(info) = &app.community.info_json {
            ui.add_space(8.0);
            egui::CollapsingHeader::new("Raw Community Account Info").show(ui, |ui| {
                inset_panel(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                        ui.monospace(info);
                    });
                });
            });
        }
    });

    ui.add_space(12.0);
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("Precision Midnight Scheduler (GMT+8)")
                    .color(TEXT_PRIMARY)
                    .strong(),
            );
            if app.community.scheduler_running {
                status_dot_badge(ui, "Running", SUCCESS);
            } else {
                status_dot_badge(ui, "Idle", TEXT_MUTED);
            }
            if app.community.warmed_up {
                badge(ui, "CONNECTION WARMED", INFO);
            }
        });
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(8.0);

        let delay_parsed = app.community.delay_ms.trim().parse::<i64>();
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Lead offset before 00:00:00 GMT+8 (ms):").color(TEXT_SECONDARY));
            if ui
                .add(egui::TextEdit::singleline(&mut app.community.delay_ms).desired_width(84.0))
                .changed()
            {
                app.prefs.community_delay_ms = app.community.delay_ms.clone();
            }
            if delay_parsed.is_err() {
                badge(ui, "Invalid number", DANGER);
            }
            if ui
                .checkbox(&mut app.community.repeat_daily, "Retry daily until granted")
                .changed()
            {
                app.prefs.community_repeat_daily = app.community.repeat_daily;
            }
        });

        ui.add_space(10.0);
        ui.columns(3, |cols| {
            inset_panel(&mut cols[0], |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("BEIJING TIME (NTP)").color(TEXT_MUTED).size(10.5).strong());
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(&app.community.beijing_clock)
                        .monospace()
                        .size(18.0)
                        .color(TEXT_PRIMARY),
                );
            });
            inset_panel(&mut cols[1], |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("TARGET FIRE TIME").color(TEXT_MUTED).size(10.5).strong());
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(&app.community.target_time)
                        .monospace()
                        .size(18.0)
                        .color(TEXT_PRIMARY),
                );
            });
            inset_panel(&mut cols[2], |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("COUNTDOWN").color(TEXT_MUTED).size(10.5).strong());
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(&app.community.remaining_text)
                        .monospace()
                        .size(18.0)
                        .color(ACCENT),
                );
            });
        });

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if !app.community.scheduler_running {
                ui.add_enabled_ui(has_session && delay_parsed.is_ok(), |ui| {
                    if primary_button(ui, "Start Auto-Apply").clicked() {
                        action = Some(CommunityAction::StartScheduler {
                            delay_ms: delay_parsed.unwrap_or(500).clamp(-60_000, 60_000),
                            repeat: app.community.repeat_daily,
                        });
                    }
                });
            } else if danger_button(ui, "Stop Scheduler").clicked() {
                action = Some(CommunityAction::StopScheduler);
            }
            if !app.community.status_line.is_empty() {
                ui.label(egui::RichText::new(&app.community.status_line).color(TEXT_SECONDARY));
            }
        });
    });

    if let Some(act) = action {
        match act {
            CommunityAction::GoAccount => app.active_tab = AppTab::Account,
            CommunityAction::CheckState => app.spawn_community_check(),
            CommunityAction::FetchInfo => app.spawn_community_info(),
            CommunityAction::ApplyNow => app.spawn_community_apply_now(),
            CommunityAction::StartScheduler { delay_ms, repeat } => {
                app.spawn_community_scheduler(delay_ms, repeat);
            }
            CommunityAction::StopScheduler => {
                app.community.cancel_flag.store(true, Ordering::Relaxed);
                app.community.status_line = "Stopping scheduler...".into();
            }
        }
    }
}
