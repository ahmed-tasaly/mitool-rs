use crate::app::MiToolApp;
use crate::theme::{badge, card, danger_button, primary_button, MI_ORANGE, SUCCESS, TEXT_SECONDARY, WARNING};
use mitool_core::auth::{ALL_ZONES, SID_COMMUNITY, SID_UNLOCK};

#[derive(Default)]
pub struct AccountViewState {
    pub selected_sid: String,
    pub login_mode: LoginMode,
    pub username: String,
    pub password: String,
    pub captcha_input: String,
    pub two_fa_code: String,
    pub status_msg: Option<String>,
    pub busy: bool,
    pub qr_url: Option<String>,
    pub qr_tips: Option<String>,
    pub qr_texture: Option<egui::TextureHandle>,
    pub captcha_texture: Option<egui::TextureHandle>,
    pub captcha_for_2fa: bool,
    pub captcha_2fa_option: Option<mitool_core::auth::TwoFactorOption>,
    pub two_fa_options: Vec<mitool_core::auth::TwoFactorOption>,
    pub selected_2fa_option: Option<mitool_core::auth::TwoFactorOption>,
    pub two_fa_quota: Option<i64>,
    pub detected_region: Option<String>,
    pub selected_zone: String,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum LoginMode {
    #[default]
    QrCode,
    Browser,
    Credentials,
}

impl AccountViewState {
    pub fn new() -> Self {
        Self {
            selected_sid: SID_UNLOCK.to_string(),
            selected_zone: "Singapore".to_string(),
            ..Default::default()
        }
    }
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    ui.heading("Xiaomi Account (MiGate)");
    ui.label(
        egui::RichText::new("Sign in once per service: Unlock API (unlockApi) or Mi Community (18n_bbs_global).")
            .color(TEXT_SECONDARY),
    );
    ui.add_space(8.0);

    // Service selector
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Service Session:").strong());
            ui.selectable_value(
                &mut app.account.selected_sid,
                SID_UNLOCK.to_string(),
                "Unlock API (unlockApi)",
            );
            ui.selectable_value(
                &mut app.account.selected_sid,
                SID_COMMUNITY.to_string(),
                "Mi Community (18n_bbs_global)",
            );
        });

        let sid = app.account.selected_sid.clone();
        let existing = app.cached_session(&sid).cloned();
        ui.separator();
        if let Some(tok) = existing {
            ui.horizontal(|ui| {
                badge(ui, "AUTHENTICATED", SUCCESS);
                ui.label(format!("User ID: {}", tok.user_id));
                ui.label(egui::RichText::new(format!("Device ID: {}", tok.device_id)).color(TEXT_SECONDARY).small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if danger_button(ui, "Log Out").clicked() {
                        let _ = app.session_store.delete(&sid);
                        app.refresh_sessions();
                        app.log_info(format!("Logged out of {sid}"));
                        app.account.status_msg = Some(format!("Logged out of {sid}."));
                    }
                    if ui.button("Detect Region").clicked() {
                        app.spawn_detect_region(tok.clone());
                    }
                });
            });
        } else {
            ui.horizontal(|ui| {
                badge(ui, "NOT LOGGED IN", WARNING);
                ui.label(egui::RichText::new("Choose a login method below.").color(TEXT_SECONDARY));
            });
        }

        // DataCenterZone override
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Unlock DataCenterZone:");
            egui::ComboBox::from_id_salt("zone_combo")
                .selected_text(&app.account.selected_zone)
                .show_ui(ui, |ui| {
                    for &z in ALL_ZONES {
                        ui.selectable_value(&mut app.account.selected_zone, z.to_string(), z);
                    }
                });
            if let Some(reg) = &app.account.detected_region {
                ui.small(format!("Detected region: {reg}"));
            }
        });
    });

    ui.add_space(10.0);

    // Login methods
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Login Method:").strong());
            ui.selectable_value(&mut app.account.login_mode, LoginMode::QrCode, "QR Code");
            ui.selectable_value(&mut app.account.login_mode, LoginMode::Browser, "Browser");
            ui.selectable_value(
                &mut app.account.login_mode,
                LoginMode::Credentials,
                "ID / Email / Phone",
            );
        });
        ui.separator();

        match app.account.login_mode {
            LoginMode::QrCode | LoginMode::Browser => {
                let open_browser = app.account.login_mode == LoginMode::Browser;
                let btn_label = if open_browser {
                    "Start Browser Login"
                } else {
                    "Generate QR Code"
                };
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!app.account.busy, |ui| {
                        if primary_button(ui, btn_label).clicked() {
                            let sid = app.account.selected_sid.clone();
                            app.spawn_qr_login(sid, open_browser);
                        }
                    });
                    if app.account.busy {
                        ui.spinner();
                        ui.label("Waiting for login confirmation...");
                    }
                });

                if let Some(tips) = &app.account.qr_tips {
                    ui.add_space(6.0);
                    ui.label(tips);
                }
                if let Some(tex) = &app.account.qr_texture {
                    ui.add_space(8.0);
                    ui.image((tex.id(), egui::vec2(220.0, 220.0)));
                }
                if let Some(url) = &app.account.qr_url {
                    ui.horizontal(|ui| {
                        ui.small(egui::RichText::new(url).color(TEXT_SECONDARY));
                        if ui.button("Open in Browser").clicked() {
                            let _ = open::that(url);
                        }
                    });
                }
            }
            LoginMode::Credentials => {
                egui::Grid::new("cred_grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label("Xiaomi ID / Email / Phone:");
                    ui.add(egui::TextEdit::singleline(&mut app.account.username).desired_width(280.0));
                    ui.end_row();
                    ui.label("Password:");
                    ui.add(
                        egui::TextEdit::singleline(&mut app.account.password)
                            .password(true)
                            .desired_width(280.0),
                    );
                    ui.end_row();
                });

                ui.add_space(6.0);
                ui.add_enabled_ui(!app.account.busy, |ui| {
                    if primary_button(ui, "Sign In").clicked() {
                        let sid = app.account.selected_sid.clone();
                        let user = app.account.username.clone();
                        let pwd = app.account.password.clone();
                        app.spawn_credential_login(sid, user, pwd);
                    }
                });

                // Inline CAPTCHA challenge
                if let Some(tex) = &app.account.captcha_texture {
                    ui.add_space(10.0);
                    ui.separator();
                    ui.label(egui::RichText::new("CAPTCHA Verification Required").color(MI_ORANGE).strong());
                    ui.image((tex.id(), egui::vec2(200.0, 72.0)));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut app.account.captcha_input)
                                .hint_text("Enter captcha code")
                                .desired_width(180.0),
                        );
                        if primary_button(ui, "Submit CAPTCHA").clicked() {
                            let code = app.account.captcha_input.clone();
                            let for_2fa = app.account.captcha_for_2fa;
                            let opt = app.account.captcha_2fa_option;
                            app.spawn_submit_captcha(code, for_2fa, opt);
                        }
                    });
                }

                // Inline 2FA challenge
                if !app.account.two_fa_options.is_empty() {
                    ui.add_space(10.0);
                    ui.separator();
                    ui.label(egui::RichText::new("Two-Factor Authentication (2FA)").color(MI_ORANGE).strong());
                    ui.horizontal(|ui| {
                        for opt in &app.account.two_fa_options.clone() {
                            if ui
                                .selectable_label(
                                    app.account.selected_2fa_option == Some(*opt),
                                    opt.label(),
                                )
                                .clicked()
                            {
                                app.account.selected_2fa_option = Some(*opt);
                            }
                        }
                        if let Some(opt) = app.account.selected_2fa_option {
                            if ui.button("Send Code").clicked() {
                                app.spawn_send_2fa(opt);
                            }
                        }
                    });
                    if let Some(q) = app.account.two_fa_quota {
                        ui.small(format!("Remaining daily attempts: {q}"));
                    }
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut app.account.two_fa_code)
                                .hint_text("Verification code")
                                .desired_width(180.0),
                        );
                        if let Some(opt) = app.account.selected_2fa_option {
                            if primary_button(ui, "Verify Code").clicked() {
                                let code = app.account.two_fa_code.clone();
                                app.spawn_verify_2fa(opt, code);
                            }
                        }
                    });
                }
            }
        }

        if let Some(msg) = &app.account.status_msg {
            ui.add_space(8.0);
            ui.label(egui::RichText::new(msg).color(MI_ORANGE));
        }
    });
}
