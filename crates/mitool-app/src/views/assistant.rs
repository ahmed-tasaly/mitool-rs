use crate::app::MiToolApp;
use crate::theme::{badge, card, danger_button, primary_button, DANGER, MI_ORANGE, SUCCESS, TEXT_SECONDARY, WARNING};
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
            signed_frp_token: String::new(),
            pending_danger_action: None,
            danger_confirm_text: String::new(),
            last_output: None,
        }
    }
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    ui.heading("Mi Assistant (Recovery Mode)");
    ui.label(
        egui::RichText::new(
            "Pure-Rust ADB-over-USB protocol for Xiaomi Recovery Mode: device info, official OTA validation & sideload, wipe/format/reboot, FRP, and Sync v2 file browsing.",
        )
        .color(TEXT_SECONDARY),
    );
    ui.add_space(10.0);

    // Device Info card
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Device Info").strong());
            ui.add_enabled_ui(!app.assistant.busy, |ui| {
                if primary_button(ui, "Read Device Info").clicked() {
                    app.spawn_assistant_read_info();
                }
                if ui.button("Check Flashable ROMs").clicked() {
                    app.spawn_assistant_check_roms();
                }
            });
            if app.assistant.busy {
                ui.spinner();
            }
            if !app.assistant.status.is_empty() {
                ui.label(egui::RichText::new(&app.assistant.status).color(MI_ORANGE));
            }
        });

        if let Some(info) = &app.assistant.device_info {
            ui.separator();
            egui::Grid::new("asst_info_grid")
                .num_columns(4)
                .spacing([14.0, 6.0])
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("Model:").color(TEXT_SECONDARY));
                    ui.label(&info.model);
                    ui.label(egui::RichText::new("Device:").color(TEXT_SECONDARY));
                    ui.label(info.get("device"));
                    ui.end_row();

                    ui.label(egui::RichText::new("Version:").color(TEXT_SECONDARY));
                    ui.label(info.get("version"));
                    ui.label(egui::RichText::new("Codebase:").color(TEXT_SECONDARY));
                    ui.label(info.get("codebase"));
                    ui.end_row();

                    ui.label(egui::RichText::new("Branch:").color(TEXT_SECONDARY));
                    ui.label(info.get("branch"));
                    ui.label(egui::RichText::new("Region / Zone:").color(TEXT_SECONDARY));
                    ui.label(format!("{} / {}", info.get("region"), info.get("romzone")));
                    ui.end_row();

                    ui.label(egui::RichText::new("Serial:").color(TEXT_SECONDARY));
                    ui.label(info.get("sn"));
                    ui.label(egui::RichText::new("Language:").color(TEXT_SECONDARY));
                    ui.label(info.get("language"));
                    ui.end_row();

                    ui.label(egui::RichText::new("Carrier:").color(TEXT_SECONDARY));
                    ui.label(info.get("carrier"));
                    ui.label(egui::RichText::new("Recovery Ver:").color(TEXT_SECONDARY));
                    ui.label(info.get("recoveryversion"));
                    ui.end_row();
                });
            ui.add_space(4.0);
            ui.small(format!("Mi Token: {}", info.get("mitoken")));
        }

        if !app.assistant.flashable_roms.is_empty() {
            ui.separator();
            ui.label(egui::RichText::new("Authorized Official ROMs:").strong());
            for rom in &app.assistant.flashable_roms {
                ui.horizontal(|ui| {
                    badge(ui, &rom.version, SUCCESS);
                    ui.label(&rom.filename);
                    ui.small(format!("MD5: {}", rom.md5));
                    if ui.button("Open Download").clicked() {
                        let _ = open::that(&rom.download_url);
                    }
                });
            }
        }
    });

    ui.add_space(10.0);

    // Sideload card
    card(ui, |ui| {
        ui.label(egui::RichText::new("Flash Official Recovery ROM (.zip)").strong());
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut app.assistant.zip_path)
                    .hint_text("Path to official recovery .zip")
                    .desired_width(360.0),
            );
            #[cfg(not(target_os = "android"))]
            if ui.button("Browse").clicked() {
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("Recovery ROM (.zip)", &["zip"])
                    .pick_file()
                {
                    app.assistant.zip_path = p.to_string_lossy().to_string();
                }
            }
            ui.add_enabled_ui(!app.assistant.busy && !app.assistant.zip_path.is_empty(), |ui| {
                if primary_button(ui, "Validate & Sideload").clicked() {
                    let p = app.assistant.zip_path.clone();
                    app.spawn_assistant_sideload(p.into());
                }
            });
        });

        if !app.assistant.sideload_msg.is_empty() || app.assistant.sideload_pct > 0 {
            ui.add_space(6.0);
            ui.label(format!(
                "[Step {}/2] {}",
                app.assistant.sideload_phase.max(1),
                app.assistant.sideload_msg
            ));
            ui.add(
                egui::ProgressBar::new(app.assistant.sideload_pct as f32 / 100.0).show_percentage(),
            );
        }
    });

    ui.add_space(10.0);

    // Actions grid
    card(ui, |ui| {
        ui.label(egui::RichText::new("Recovery Actions").strong());
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for &action in AssistantAction::all() {
                let is_danger = action.warning().is_some();
                ui.add_enabled_ui(!app.assistant.busy, |ui| {
                    let resp = if is_danger {
                        danger_button(ui, action.label())
                    } else {
                        ui.button(action.label())
                    };
                    if resp.clicked() {
                        if is_danger {
                            app.assistant.pending_danger_action = Some(action);
                            app.assistant.danger_confirm_text.clear();
                        } else {
                            app.spawn_assistant_action(action);
                        }
                    }
                });
            }
        });

        ui.add_space(8.0);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Format FRP (signedMiToken):");
            ui.add(
                egui::TextEdit::singleline(&mut app.assistant.signed_frp_token)
                    .hint_text("Paste signedMiToken")
                    .desired_width(260.0),
            );
            ui.add_enabled_ui(
                !app.assistant.busy && !app.assistant.signed_frp_token.trim().is_empty(),
                |ui| {
                    if ui.button("Format FRP").clicked() {
                        let tok = app.assistant.signed_frp_token.clone();
                        app.spawn_assistant_format_frp(tok);
                    }
                },
            );
        });

        if let Some(out) = &app.assistant.last_output {
            ui.add_space(6.0);
            ui.monospace(out);
        }
    });

    // Sync v2 file browser
    ui.add_space(10.0);
    card(ui, |ui| {
        ui.label(egui::RichText::new("Sync v2 File Browser (LIS2 / RCV2)").strong());
        ui.horizontal(|ui| {
            ui.label("Remote dir:");
            ui.add(egui::TextEdit::singleline(&mut app.assistant.remote_dir).desired_width(220.0));
            ui.add_enabled_ui(!app.assistant.busy, |ui| {
                if ui.button("List Files").clicked() {
                    let d = app.assistant.remote_dir.clone();
                    app.spawn_assistant_ls(d);
                }
            });
        });

        if !app.assistant.remote_entries.is_empty() {
            ui.separator();
            egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                for e in app.assistant.remote_entries.clone() {
                    ui.horizontal(|ui| {
                        let tag = if e.is_dir() { "DIR" } else { "FILE" };
                        let col = if e.is_dir() { MI_ORANGE } else { TEXT_SECONDARY };
                        badge(ui, tag, col);
                        ui.label(&e.name);
                        ui.small(format_bytes(e.size));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if e.is_dir() {
                                if ui.button("Open").clicked() {
                                    let base = app.assistant.remote_dir.trim_end_matches('/');
                                    let next = format!("{base}/{}/", e.name);
                                    app.assistant.remote_dir = next.clone();
                                    app.spawn_assistant_ls(next);
                                }
                            } else if ui.button("Select to Pull").clicked() {
                                let base = app.assistant.remote_dir.trim_end_matches('/');
                                app.assistant.pull_remote_path = format!("{base}/{}", e.name);
                                app.assistant.pull_local_path = e.name;
                            }
                        });
                    });
                }
            });
        }

        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Pull:");
            ui.add(egui::TextEdit::singleline(&mut app.assistant.pull_remote_path).desired_width(220.0));
            ui.label("->");
            ui.add(egui::TextEdit::singleline(&mut app.assistant.pull_local_path).desired_width(180.0));
            ui.add_enabled_ui(!app.assistant.busy, |ui| {
                if ui.button("Pull File").clicked() {
                    let r = app.assistant.pull_remote_path.clone();
                    let l = app.assistant.pull_local_path.clone();
                    app.spawn_assistant_pull(r, l.into());
                }
            });
        });
    });

    // Confirmation modal for destructive actions
    if let Some(action) = app.assistant.pending_danger_action {
        egui::Window::new(format!("Confirm: {}", action.label()))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                badge(ui, "DESTRUCTIVE ACTION", DANGER);
                if let Some(w) = action.warning() {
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
                            app.spawn_assistant_action(action);
                        }
                    });
                    if ui.button("Cancel").clicked() {
                        app.assistant.pending_danger_action = None;
                    }
                });
            });
    }
}
