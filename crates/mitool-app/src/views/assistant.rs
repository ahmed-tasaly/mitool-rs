use std::path::PathBuf;

use crate::app::{AppTab, MiToolApp};
use crate::platform::open_url;
use crate::theme::{
    badge, card, danger_button, inset_panel, page_header, primary_button, progress_bar,
    secondary_button, ACCENT, DANGER, INFO, SUCCESS, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
    WARNING,
};
use mitool_core::assistant::{AssistantAction, AssistantDeviceInfo, FlashableRom, SyncEntry};
use mitool_core::system::format_bytes;

pub struct AssistantViewState {
    pub busy: bool,
    pub status: String,
    pub device_info: Option<AssistantDeviceInfo>,
    pub flashable_roms: Vec<FlashableRom>,
    pub zip_path: String,
    pub sideload_phase: u8,
    pub sideload_pct: u8,
    pub sideload_msg: String,
    pub remote_dir: String,
    pub remote_entries: Vec<SyncEntry>,
    pub pull_remote_path: String,
    pub pull_local_path: String,
    pub pull_bytes_done: u64,
    pub signed_frp_token: String,
    pub pending_danger_action: Option<AssistantAction>,
    pub danger_confirm_text: String,
    pub last_output: Option<String>,
}

impl Default for AssistantViewState {
    fn default() -> Self {
        Self {
            busy: false,
            status: String::new(),
            device_info: None,
            flashable_roms: Vec::new(),
            zip_path: String::new(),
            sideload_phase: 0,
            sideload_pct: 0,
            sideload_msg: String::new(),
            remote_dir: "/cache/".into(),
            remote_entries: Vec::new(),
            pull_remote_path: "/cache/recovery/last_log".into(),
            pull_local_path: "last_log".into(),
            pull_bytes_done: 0,
            signed_frp_token: String::new(),
            pending_danger_action: None,
            danger_confirm_text: String::new(),
            last_output: None,
        }
    }
}

enum AsstUiAction {
    ReadInfo,
    CheckRoms,
    InspectInFce(String),
    Sideload(PathBuf),
    RunAction(AssistantAction),
    FormatFrp(String),
    ListDir(String),
    Pull { remote: String, local: PathBuf },
}

fn parent_remote_dir(dir: &str) -> String {
    let trimmed = dir.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".into();
    }
    match trimmed.rfind('/') {
        Some(0) | None => "/".into(),
        Some(idx) => format!("{}/", &trimmed[..idx]),
    }
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    page_header(
        ui,
        "Mi Assistant (Recovery Mode)",
        "Pure-Rust ADB-over-USB protocol for Xiaomi Recovery Mode: device telemetry, official OTA validation & sideload, recovery actions, FRP, and Sync v2 file browser.",
    );

    let mut action: Option<AsstUiAction> = None;

    // 1. Device Info & Official Flashable ROMs
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Device Telemetry").color(TEXT_PRIMARY).strong());
            ui.add_enabled_ui(!app.assistant.busy, |ui| {
                if primary_button(ui, "Read Device Info").clicked() {
                    action = Some(AsstUiAction::ReadInfo);
                }
                if secondary_button(ui, "Check Official ROMs").clicked() {
                    action = Some(AsstUiAction::CheckRoms);
                }
            });
            if app.assistant.busy {
                ui.spinner();
            }
            if !app.assistant.status.is_empty() {
                ui.label(egui::RichText::new(&app.assistant.status).color(TEXT_SECONDARY));
            }
        });

        if let Some(info) = &app.assistant.device_info {
            ui.add_space(8.0);
            inset_panel(ui, |ui| {
                egui::Grid::new("asst_info_grid")
                    .num_columns(4)
                    .spacing([14.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("Model").color(TEXT_SECONDARY).size(12.0));
                        ui.monospace(&info.model);
                        ui.label(egui::RichText::new("Device").color(TEXT_SECONDARY).size(12.0));
                        ui.monospace(info.get("device"));
                        ui.end_row();

                        ui.label(egui::RichText::new("Version").color(TEXT_SECONDARY).size(12.0));
                        ui.monospace(info.get("version"));
                        ui.label(egui::RichText::new("Codebase").color(TEXT_SECONDARY).size(12.0));
                        ui.monospace(info.get("codebase"));
                        ui.end_row();

                        ui.label(egui::RichText::new("Branch").color(TEXT_SECONDARY).size(12.0));
                        ui.monospace(info.get("branch"));
                        ui.label(egui::RichText::new("Region / Zone").color(TEXT_SECONDARY).size(12.0));
                        ui.monospace(format!("{} / {}", info.get("region"), info.get("romzone")));
                        ui.end_row();

                        ui.label(egui::RichText::new("Serial").color(TEXT_SECONDARY).size(12.0));
                        ui.monospace(info.get("sn"));
                        ui.label(egui::RichText::new("Language").color(TEXT_SECONDARY).size(12.0));
                        ui.monospace(info.get("language"));
                        ui.end_row();

                        ui.label(egui::RichText::new("Carrier").color(TEXT_SECONDARY).size(12.0));
                        ui.monospace(info.get("carrier"));
                        ui.label(egui::RichText::new("Recovery").color(TEXT_SECONDARY).size(12.0));
                        ui.monospace(info.get("recoveryversion"));
                        ui.end_row();
                    });
                let mitoken = info.get("mitoken");
                if !mitoken.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("Mi Token: {mitoken}"))
                                .monospace()
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                        if ui.small_button("Copy").clicked() {
                            ui.ctx().copy_text(mitoken.to_string());
                        }
                    });
                }
            });
        }

        if !app.assistant.flashable_roms.is_empty() {
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Authorized Official ROMs").color(TEXT_PRIMARY).strong());
            ui.add_space(4.0);
            for rom in &app.assistant.flashable_roms {
                inset_panel(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        badge(ui, &rom.version, SUCCESS);
                        ui.label(egui::RichText::new(&rom.filename).color(TEXT_PRIMARY));
                        ui.label(
                            egui::RichText::new(format!("MD5: {}", rom.md5))
                                .monospace()
                                .size(11.0)
                                .color(TEXT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, "Open Download").clicked() {
                                open_url(&rom.download_url);
                            }
                            if secondary_button(ui, "Inspect in FCE").clicked() {
                                action = Some(AsstUiAction::InspectInFce(rom.download_url.clone()));
                            }
                            if ui.button("Copy URL").clicked() {
                                ui.ctx().copy_text(rom.download_url.clone());
                            }
                        });
                    });
                });
                ui.add_space(4.0);
            }
        }
    });

    ui.add_space(12.0);

    // 2. Official Recovery ROM Sideload
    card(ui, |ui| {
        ui.label(
            egui::RichText::new("Flash Official Recovery ROM (.zip)")
                .color(TEXT_PRIMARY)
                .strong(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut app.assistant.zip_path)
                    .hint_text("Path to official recovery .zip")
                    .desired_width(350.0),
            );
            #[cfg(not(target_os = "android"))]
            if secondary_button(ui, "Browse").clicked() {
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("Recovery ROM (.zip)", &["zip"])
                    .pick_file()
                {
                    app.assistant.zip_path = p.to_string_lossy().to_string();
                }
            }
            ui.add_enabled_ui(
                !app.assistant.busy && !app.assistant.zip_path.trim().is_empty(),
                |ui| {
                    if primary_button(ui, "Validate & Sideload").clicked() {
                        action = Some(AsstUiAction::Sideload(PathBuf::from(
                            app.assistant.zip_path.trim(),
                        )));
                    }
                },
            );
        });

        if !app.assistant.sideload_msg.is_empty() || app.assistant.sideload_pct > 0 {
            ui.add_space(8.0);
            let label = format!(
                "Step {}/2 — {}",
                app.assistant.sideload_phase.max(1),
                app.assistant.sideload_msg
            );
            progress_bar(ui, app.assistant.sideload_pct as f32 / 100.0, Some(&label));
        }
    });

    ui.add_space(12.0);

    // 3. Recovery Actions (grouped: Safe vs Destructive)
    card(ui, |ui| {
        ui.label(egui::RichText::new("Recovery Actions").color(TEXT_PRIMARY).strong());
        ui.add_space(6.0);

        ui.label(egui::RichText::new("Power & Diagnostics").color(TEXT_SECONDARY).size(12.0));
        ui.horizontal_wrapped(|ui| {
            for &act in AssistantAction::all() {
                if act.warning().is_some() {
                    continue;
                }
                ui.add_enabled_ui(!app.assistant.busy, |ui| {
                    if secondary_button(ui, act.label()).clicked() {
                        action = Some(AsstUiAction::RunAction(act));
                    }
                });
            }
        });

        ui.add_space(8.0);
        ui.label(egui::RichText::new("Wipe & Format (Confirmation Required)").color(WARNING).size(12.0));
        ui.horizontal_wrapped(|ui| {
            for &act in AssistantAction::all() {
                if act.warning().is_none() {
                    continue;
                }
                ui.add_enabled_ui(!app.assistant.busy, |ui| {
                    if danger_button(ui, act.label()).clicked() {
                        app.assistant.pending_danger_action = Some(act);
                        app.assistant.danger_confirm_text.clear();
                    }
                });
            }
        });

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Format FRP (signedMiToken):").color(TEXT_SECONDARY));
            ui.add(
                egui::TextEdit::singleline(&mut app.assistant.signed_frp_token)
                    .hint_text("Paste signedMiToken")
                    .desired_width(260.0),
            );
            ui.add_enabled_ui(
                !app.assistant.busy && !app.assistant.signed_frp_token.trim().is_empty(),
                |ui| {
                    if secondary_button(ui, "Format FRP").clicked() {
                        action = Some(AsstUiAction::FormatFrp(
                            app.assistant.signed_frp_token.clone(),
                        ));
                    }
                },
            );
        });

        if let Some(out) = &app.assistant.last_output {
            ui.add_space(8.0);
            inset_panel(ui, |ui| {
                ui.monospace(out);
            });
        }
    });

    ui.add_space(12.0);

    // 4. Sync v2 File Browser
    card(ui, |ui| {
        ui.label(
            egui::RichText::new("Sync v2 File Browser (LIS2 / RCV2)")
                .color(TEXT_PRIMARY)
                .strong(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Remote dir:").color(TEXT_SECONDARY));
            ui.add(egui::TextEdit::singleline(&mut app.assistant.remote_dir).desired_width(220.0));
            ui.add_enabled_ui(!app.assistant.busy, |ui| {
                if secondary_button(ui, "Up").clicked() {
                    let parent = parent_remote_dir(&app.assistant.remote_dir);
                    app.assistant.remote_dir = parent.clone();
                    action = Some(AsstUiAction::ListDir(parent));
                }
                if secondary_button(ui, "List Files").clicked() {
                    action = Some(AsstUiAction::ListDir(app.assistant.remote_dir.clone()));
                }
            });
        });

        if !app.assistant.remote_entries.is_empty() {
            ui.add_space(8.0);
            inset_panel(ui, |ui| {
                egui::ScrollArea::vertical().max_height(170.0).show(ui, |ui| {
                    let base = app.assistant.remote_dir.trim_end_matches('/').to_string();
                    let mut next_dir: Option<String> = None;
                    let mut selected_file: Option<(String, String)> = None;

                    for e in &app.assistant.remote_entries {
                        ui.horizontal(|ui| {
                            let (tag, col) = if e.is_dir() {
                                ("DIR", ACCENT)
                            } else {
                                ("FILE", TEXT_SECONDARY)
                            };
                            badge(ui, tag, col);
                            ui.label(egui::RichText::new(&e.name).color(TEXT_PRIMARY));
                            ui.label(
                                egui::RichText::new(format_bytes(e.size))
                                    .color(TEXT_MUTED)
                                    .size(11.5),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if e.is_dir() {
                                    if ui.button("Open").clicked() {
                                        next_dir = Some(format!("{base}/{}/", e.name));
                                    }
                                } else if ui.button("Select").clicked() {
                                    selected_file =
                                        Some((format!("{base}/{}", e.name), e.name.clone()));
                                }
                            });
                        });
                    }

                    if let Some(d) = next_dir {
                        app.assistant.remote_dir = d.clone();
                        action = Some(AsstUiAction::ListDir(d));
                    }
                    if let Some((remote, local)) = selected_file {
                        app.assistant.pull_remote_path = remote;
                        app.assistant.pull_local_path = local;
                    }
                });
            });
        }

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Pull:").color(TEXT_SECONDARY));
            ui.add(
                egui::TextEdit::singleline(&mut app.assistant.pull_remote_path)
                    .desired_width(220.0),
            );
            ui.label("->");
            ui.add(
                egui::TextEdit::singleline(&mut app.assistant.pull_local_path)
                    .desired_width(180.0),
            );
            ui.add_enabled_ui(
                !app.assistant.busy
                    && !app.assistant.pull_remote_path.trim().is_empty()
                    && !app.assistant.pull_local_path.trim().is_empty(),
                |ui| {
                    if primary_button(ui, "Pull File").clicked() {
                        action = Some(AsstUiAction::Pull {
                            remote: app.assistant.pull_remote_path.trim().to_string(),
                            local: PathBuf::from(app.assistant.pull_local_path.trim()),
                        });
                    }
                },
            );
            if app.assistant.pull_bytes_done > 0 && app.assistant.busy {
                badge(
                    ui,
                    &format!("Pulled {}", format_bytes(app.assistant.pull_bytes_done)),
                    INFO,
                );
            }
        });
    });

    // Confirmation modal for destructive actions
    if let Some(pending) = app.assistant.pending_danger_action {
        egui::Window::new(format!("Confirm: {}", pending.label()))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                badge(ui, "DESTRUCTIVE ACTION", DANGER);
                if let Some(w) = pending.warning() {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(w).color(WARNING));
                }
                ui.add_space(6.0);
                ui.label("Type YES to proceed:");
                ui.text_edit_singleline(&mut app.assistant.danger_confirm_text);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ok = app.assistant.danger_confirm_text.trim() == "YES";
                    ui.add_enabled_ui(ok, |ui| {
                        if danger_button(ui, "Execute").clicked() {
                            app.assistant.pending_danger_action = None;
                            action = Some(AsstUiAction::RunAction(pending));
                        }
                    });
                    if secondary_button(ui, "Cancel").clicked() {
                        app.assistant.pending_danger_action = None;
                    }
                });
            });
    }

    if let Some(act) = action {
        match act {
            AsstUiAction::ReadInfo => app.spawn_assistant_read_info(),
            AsstUiAction::CheckRoms => app.spawn_assistant_check_roms(),
            AsstUiAction::InspectInFce(url) => {
                app.fce.url = url.clone();
                app.active_tab = AppTab::Fce;
                app.spawn_fce_inspect(url);
            }
            AsstUiAction::Sideload(p) => app.spawn_assistant_sideload(p),
            AsstUiAction::RunAction(a) => app.spawn_assistant_action(a),
            AsstUiAction::FormatFrp(tok) => app.spawn_assistant_format_frp(tok),
            AsstUiAction::ListDir(d) => app.spawn_assistant_ls(d),
            AsstUiAction::Pull { remote, local } => app.spawn_assistant_pull(remote, local),
        }
    }
}
