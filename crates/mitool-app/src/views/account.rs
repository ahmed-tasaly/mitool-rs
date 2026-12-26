use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::app::MiToolApp;
use crate::icons::QrMatrix;
use crate::platform::open_url;
use crate::theme::{
    badge, card, danger_button, inset_panel, page_header, primary_button, secondary_button,
    status_dot_badge, ACCENT, INFO, SUCCESS, TEXT_PRIMARY, TEXT_SECONDARY, WARNING,
};
use mitool_core::auth::{ALL_ZONES, SID_COMMUNITY, SID_UNLOCK};

#[derive(Default)]
pub struct AccountViewState {
    pub selected_sid: String,
    pub login_mode: LoginMode,
    pub username: String,
    pub password: String,
    pub show_password: bool,
    pub captcha_input: String,
    pub two_fa_code: String,
    pub status_msg: Option<String>,
    pub busy: bool,
    pub qr_cancel: Option<Arc<AtomicBool>>,
    pub qr_url: Option<String>,
    pub qr_tips: Option<String>,
    pub qr_matrix: Option<QrMatrix>,
    pub captcha_texture: Option<egui::TextureHandle>,
    pub captcha_size: [f32; 2],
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
    pub fn new(initial_zone: String) -> Self {
        Self {
            selected_sid: SID_UNLOCK.to_string(),
            selected_zone: initial_zone,
            ..Default::default()
        }
    }
}

enum AccountAction {
    Logout(String),
    DetectRegion(mitool_core::auth::PassToken),
    StartQr { sid: String, open_browser: bool },
    CancelQr,
    SignIn { sid: String, user: String, pwd: String },
    SubmitCaptcha { code: String, for_2fa: bool, opt: Option<mitool_core::auth::TwoFactorOption> },
    RefreshCaptcha,
    Send2fa(mitool_core::auth::TwoFactorOption),
    Verify2fa(mitool_core::auth::TwoFactorOption, String),
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    page_header(
        ui,
        "Xiaomi Account (MiGate)",
        "Authenticate independently for Bootloader Unlock (unlockApi) and Mi Community (18n_bbs_global). Sessions are saved with restricted 0600 permissions.",
    );

    let mut action: Option<AccountAction> = None;

    // Service selector & status card
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Target Service").color(TEXT_PRIMARY).strong());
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

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);

        let existing = match app.account.selected_sid.as_str() {
            SID_UNLOCK => app.unlock_session.as_ref(),
            SID_COMMUNITY => app.community_session.as_ref(),
            _ => None,
        };

        if let Some(tok) = existing {
            ui.horizontal_wrapped(|ui| {
                status_dot_badge(ui, "Authenticated", SUCCESS);
                ui.label(egui::RichText::new(format!("User ID: {}", tok.user_id)).color(TEXT_PRIMARY));
                badge(ui, &format!("Device: {}", tok.device_id), INFO);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if danger_button(ui, "Log Out").clicked() {
                        action = Some(AccountAction::Logout(app.account.selected_sid.clone()));
                    }
                    if secondary_button(ui, "Detect Region").clicked() {
                        action = Some(AccountAction::DetectRegion(tok.clone()));
                    }
                });
            });
        } else {
            ui.horizontal(|ui| {
                status_dot_badge(ui, "Signed Out", WARNING);
                ui.label(
                    egui::RichText::new("Select a sign-in method below to save your session.")
                        .color(TEXT_SECONDARY),
                );
            });
        }

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Unlock DataCenterZone:").color(TEXT_SECONDARY));
            egui::ComboBox::from_id_salt("zone_combo")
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
            if let Some(reg) = &app.account.detected_region {
                badge(ui, &format!("Region: {reg}"), INFO);
            }
        });
    });

    ui.add_space(12.0);

    // Sign-in card
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Sign-In Method").color(TEXT_PRIMARY).strong());
            ui.selectable_value(&mut app.account.login_mode, LoginMode::QrCode, "QR Code");
            ui.selectable_value(&mut app.account.login_mode, LoginMode::Browser, "Browser");
            ui.selectable_value(
                &mut app.account.login_mode,
                LoginMode::Credentials,
                "ID / Email / Phone",
            );
        });
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(8.0);

        match app.account.login_mode {
            LoginMode::QrCode | LoginMode::Browser => {
                let open_browser = app.account.login_mode == LoginMode::Browser;
                let btn_label = if open_browser {
                    "Start Browser Login"
                } else {
                    "Generate QR Code"
                };

                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(!app.account.busy, |ui| {
                        if primary_button(ui, btn_label).clicked() {
                            action = Some(AccountAction::StartQr {
                                sid: app.account.selected_sid.clone(),
                                open_browser,
                            });
                        }
                    });
                    if app.account.busy {
                        if danger_button(ui, "Cancel").clicked() {
                            action = Some(AccountAction::CancelQr);
                        }
                        ui.spinner();
                        ui.label(
                            egui::RichText::new("Waiting for Xiaomi login confirmation...")
                                .color(TEXT_SECONDARY),
                        );
                    }
                });

                if let Some(tips) = &app.account.qr_tips {
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(tips).color(TEXT_SECONDARY));
                }

                // Crisp pixel-snapped vector QR code — never blurry or aliased
                if let Some(qr) = &app.account.qr_matrix {
                    ui.add_space(10.0);
                    qr.paint(ui, 210.0);
                }

                if let Some(url) = &app.account.qr_url {
                    ui.add_space(8.0);
                    inset_panel(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if secondary_button(ui, "Open in Browser").clicked() {
                                open_url(url);
                            }
                            if secondary_button(ui, "Copy URL").clicked() {
                                ui.ctx().copy_text(url.clone());
                            }
                            ui.label(
                                egui::RichText::new(url)
                                    .monospace()
                                    .size(11.5)
                                    .color(TEXT_SECONDARY),
                            );
                        });
                    });
                }
            }
            LoginMode::Credentials => {
                egui::Grid::new("cred_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("Xiaomi ID / Email / Phone").color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut app.account.username)
                                .hint_text("email@example.com or +1...")
                                .desired_width(280.0),
                        );
                        ui.end_row();

                        ui.label(egui::RichText::new("Password").color(TEXT_SECONDARY));
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut app.account.password)
                                    .password(!app.account.show_password)
                                    .hint_text("Account password")
                                    .desired_width(230.0),
                            );
                            if ui
                                .button(if app.account.show_password { "Hide" } else { "Show" })
                                .clicked()
                            {
                                app.account.show_password = !app.account.show_password;
                            }
                        });
                        ui.end_row();
                    });

                ui.add_space(8.0);
                let can_submit = !app.account.busy
                    && !app.account.username.trim().is_empty()
                    && !app.account.password.is_empty();
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(can_submit, |ui| {
                        if primary_button(ui, "Sign In").clicked() {
                            let pwd = std::mem::take(&mut app.account.password);
                            action = Some(AccountAction::SignIn {
                                sid: app.account.selected_sid.clone(),
                                user: app.account.username.clone(),
                                pwd,
                            });
                        }
                    });
                    if app.account.busy {
                        ui.spinner();
                    }
                });

                // Aspect-preserving crisp CAPTCHA challenge
                if let Some(tex) = &app.account.captcha_texture {
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("CAPTCHA Verification Required")
                            .color(ACCENT)
                            .strong(),
                    );
                    ui.add_space(4.0);
                    inset_panel(ui, |ui| {
                        let [nat_w, nat_h] = app.account.captcha_size;
                        let target_h = 68.0_f32;
                        let scale = if nat_h > 0.0 {
                            (target_h / nat_h).clamp(1.0, 2.0)
                        } else {
                            1.0
                        };
                        let display = egui::vec2(
                            (nat_w * scale).clamp(120.0, 300.0),
                            (nat_h * scale).clamp(44.0, 96.0),
                        );
                        ui.image((tex.id(), display));
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut app.account.captcha_input)
                                .hint_text("Enter characters shown")
                                .desired_width(180.0),
                        );
                        ui.add_enabled_ui(
                            !app.account.busy && !app.account.captcha_input.trim().is_empty(),
                            |ui| {
                                if primary_button(ui, "Submit CAPTCHA").clicked() {
                                    action = Some(AccountAction::SubmitCaptcha {
                                        code: app.account.captcha_input.clone(),
                                        for_2fa: app.account.captcha_for_2fa,
                                        opt: app.account.captcha_2fa_option,
                                    });
                                }
                            },
                        );
                        ui.add_enabled_ui(!app.account.busy, |ui| {
                            if secondary_button(ui, "Refresh").clicked() {
                                action = Some(AccountAction::RefreshCaptcha);
                            }
                        });
                    });
                }

                // Inline 2FA challenge
                if !app.account.two_fa_options.is_empty() {
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("Two-Factor Authentication (2FA)")
                            .color(ACCENT)
                            .strong(),
                    );
                    ui.horizontal_wrapped(|ui| {
                        for &opt in &app.account.two_fa_options {
                            if ui
                                .selectable_label(
                                    app.account.selected_2fa_option == Some(opt),
                                    opt.label(),
                                )
                                .clicked()
                            {
                                app.account.selected_2fa_option = Some(opt);
                            }
                        }
                        if let Some(opt) = app.account.selected_2fa_option {
                            ui.add_enabled_ui(!app.account.busy, |ui| {
                                if secondary_button(ui, "Send Code").clicked() {
                                    action = Some(AccountAction::Send2fa(opt));
                                }
                            });
                        }
                    });
                    if let Some(q) = app.account.two_fa_quota {
                        ui.label(
                            egui::RichText::new(format!("Remaining daily attempts: {q}"))
                                .size(12.0)
                                .color(TEXT_SECONDARY),
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut app.account.two_fa_code)
                                .hint_text("Verification code")
                                .desired_width(180.0),
                        );
                        if let Some(opt) = app.account.selected_2fa_option {
                            ui.add_enabled_ui(
                                !app.account.busy && !app.account.two_fa_code.trim().is_empty(),
                                |ui| {
                                    if primary_button(ui, "Verify Code").clicked() {
                                        action = Some(AccountAction::Verify2fa(
                                            opt,
                                            app.account.two_fa_code.clone(),
                                        ));
                                    }
                                },
                            );
                        }
                    });
                }
            }
        }

        if let Some(msg) = &app.account.status_msg {
            ui.add_space(10.0);
            inset_panel(ui, |ui| {
                ui.label(egui::RichText::new(msg).color(TEXT_PRIMARY).size(12.5));
            });
        }
    });

    if let Some(act) = action {
        match act {
            AccountAction::Logout(sid) => {
                let _ = app.session_store.delete(&sid);
                app.refresh_sessions();
                app.log_info(format!("Logged out of {sid}"));
                app.account.status_msg = Some(format!("Logged out of {sid}."));
            }
            AccountAction::DetectRegion(tok) => app.spawn_detect_region(tok),
            AccountAction::StartQr { sid, open_browser } => {
                app.spawn_qr_login(sid, open_browser);
            }
            AccountAction::CancelQr => app.cancel_qr_login(),
            AccountAction::SignIn { sid, user, pwd } => {
                app.spawn_credential_login(sid, user, pwd);
            }
            AccountAction::SubmitCaptcha { code, for_2fa, opt } => {
                app.spawn_submit_captcha(code, for_2fa, opt);
            }
            AccountAction::RefreshCaptcha => app.spawn_refresh_captcha(),
            AccountAction::Send2fa(opt) => app.spawn_send_2fa(opt),
            AccountAction::Verify2fa(opt, code) => app.spawn_verify_2fa(opt, code),
        }
    }
}
