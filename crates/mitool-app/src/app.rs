use chrono::Local;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

use crate::events::{AppEvent, AppPreferences, LogEntry, LogLevel};
use crate::icons::{draw_brand_mark, paint_icon, Icon, QrMatrix};
use crate::tasks::EventSink;
use crate::theme::{
    apply_theme, badge, ACCENT, ACCENT_BG, BG_HOVER, BG_SIDEBAR, BORDER_SUBTLE, SUCCESS,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::{
    self,
    account::AccountViewState,
    assistant::AssistantViewState,
    community::CommunityViewState,
    fastboot::FastbootViewState,
    fce::FceViewState,
    flash::FlashViewState,
    logs::LogsViewState,
    unlock::UnlockViewState,
};
use mitool_core::auth::{AuthClient, AuthStep, PassToken, SessionStore, TwoFactorSendResult, SID_COMMUNITY, SID_UNLOCK};
use mitool_core::community::SchedulerEvent;
use mitool_core::flash::{available_flash_scripts, parse_flash_script, FlashEvent};
use mitool_core::system::{format_bytes, platform_diagnostics, PlatformDiagnostics};
use mitool_core::usb::UsbDeviceInfo;

const PREFS_STORAGE_KEY: &str = "mitool_rs_prefs_v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTab {
    Dashboard,
    Account,
    Unlock,
    Fastboot,
    Community,
    Flash,
    Assistant,
    Fce,
    Logs,
}

impl AppTab {
    pub fn label(&self) -> &'static str {
        match self {
            AppTab::Dashboard => "Dashboard",
            AppTab::Account => "Account",
            AppTab::Unlock => "Unlock",
            AppTab::Fastboot => "Fastboot",
            AppTab::Community => "Community",
            AppTab::Flash => "Flash ROM",
            AppTab::Assistant => "Mi Assistant",
            AppTab::Fce => "FCE Extractor",
            AppTab::Logs => "Logs",
        }
    }

    pub fn icon(&self) -> Icon {
        match self {
            AppTab::Dashboard => Icon::Dashboard,
            AppTab::Account => Icon::Account,
            AppTab::Unlock => Icon::Unlock,
            AppTab::Fastboot => Icon::Fastboot,
            AppTab::Community => Icon::Community,
            AppTab::Flash => Icon::Flash,
            AppTab::Assistant => Icon::Assistant,
            AppTab::Fce => Icon::Fce,
            AppTab::Logs => Icon::Logs,
        }
    }

    pub fn all() -> &'static [AppTab] {
        &[
            AppTab::Dashboard,
            AppTab::Account,
            AppTab::Unlock,
            AppTab::Fastboot,
            AppTab::Community,
            AppTab::Flash,
            AppTab::Assistant,
            AppTab::Fce,
            AppTab::Logs,
        ]
    }
}

pub struct MiToolApp {
    pub rt: tokio::runtime::Runtime,
    tx: mpsc::UnboundedSender<AppEvent>,
    rx: mpsc::UnboundedReceiver<AppEvent>,
    egui_ctx: egui::Context,
    pub(crate) auth_client: Arc<tokio::sync::Mutex<Option<AuthClient>>>,
    pub session_store: SessionStore,
    pub unlock_session: Option<PassToken>,
    pub community_session: Option<PassToken>,
    pub diagnostics: PlatformDiagnostics,
    pub devices: Vec<UsbDeviceInfo>,
    pub usb_scanning: bool,
    pub(crate) usb_scan_log_next: bool,
    last_usb_scan: Instant,
    pub active_tab: AppTab,
    pub logs: Vec<LogEntry>,
    pub prefs: AppPreferences,

    pub account: AccountViewState,
    pub unlock: UnlockViewState,
    pub fastboot: FastbootViewState,
    pub community: CommunityViewState,
    pub flash: FlashViewState,
    pub assistant: AssistantViewState,
    pub fce: FceViewState,
    pub logs_view: LogsViewState,
}

impl MiToolApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_theme(&cc.egui_ctx);

        let prefs: AppPreferences = cc
            .storage
            .and_then(|s| s.get_string(PREFS_STORAGE_KEY))
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Failed to create Tokio runtime");
        let (tx, rx) = mpsc::unbounded_channel();
        let diagnostics = platform_diagnostics();

        let session_store = SessionStore::default_store();
        let unlock_session = session_store.load(SID_UNLOCK).ok().flatten();
        let community_session = session_store.load(SID_COMMUNITY).ok().flatten();

        let mut app = Self {
            rt,
            tx,
            rx,
            egui_ctx: cc.egui_ctx.clone(),
            auth_client: Arc::new(tokio::sync::Mutex::new(None)),
            session_store,
            unlock_session,
            community_session,
            diagnostics,
            devices: Vec::new(),
            usb_scanning: false,
            usb_scan_log_next: false,
            last_usb_scan: Instant::now(),
            active_tab: AppTab::Dashboard,
            logs: Vec::new(),
            account: AccountViewState::new(prefs.selected_zone.clone()),
            unlock: UnlockViewState::default(),
            fastboot: FastbootViewState::new(),
            community: CommunityViewState::new(
                prefs.community_delay_ms.clone(),
                prefs.community_repeat_daily,
            ),
            flash: FlashViewState::new(prefs.flash_scan_dir.clone()),
            assistant: AssistantViewState::default(),
            fce: FceViewState::new(prefs.fce_out_dir.clone(), prefs.fce_concurrency),
            logs_view: LogsViewState::default(),
            prefs,
        };
        app.log_info(format!(
            "MiTool-RS v{} initialized on {} ({})",
            env!("CARGO_PKG_VERSION"),
            app.diagnostics.os,
            app.diagnostics.arch
        ));
        // Initial non-blocking USB scan
        app.spawn_usb_scan(false);
        app
    }

    pub(crate) fn event_sink(&self) -> EventSink {
        EventSink::new(self.tx.clone(), self.egui_ctx.clone())
    }

    pub fn refresh_sessions(&mut self) {
        self.unlock_session = self.session_store.load(SID_UNLOCK).ok().flatten();
        self.community_session = self.session_store.load(SID_COMMUNITY).ok().flatten();
    }

    pub fn log_info(&mut self, msg: impl Into<String>) {
        self.push_log(LogLevel::Info, msg.into());
    }

    pub fn log_warn(&mut self, msg: impl Into<String>) {
        self.push_log(LogLevel::Warn, msg.into());
    }

    pub fn log_err(&mut self, msg: impl Into<String>) {
        self.push_log(LogLevel::Error, msg.into());
    }

    fn push_log(&mut self, level: LogLevel, message: String) {
        let timestamp = Local::now().format("%H:%M:%S").to_string();
        if self.logs.len() >= 1000 {
            self.logs.drain(..200);
        }
        self.logs.push(LogEntry {
            timestamp,
            level,
            message,
        });
    }

    pub fn select_rom_dir(&mut self, dir: PathBuf) {
        self.flash.scripts = available_flash_scripts(&dir);
        self.flash.selected_script_idx = 0;
        self.flash.parsed_steps = self
            .flash
            .scripts
            .first()
            .and_then(|s| parse_flash_script(&s.path).ok())
            .unwrap_or_default();
        self.flash.selected_rom_dir = Some(dir);
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // Avoid hijacking shortcuts while user is typing in a text field
        if ctx.wants_keyboard_input() {
            return;
        }
        ctx.input(|i| {
            if i.key_pressed(egui::Key::F5) || (i.modifiers.command && i.key_pressed(egui::Key::R))
            {
                self.spawn_usb_scan(true);
            }
            if i.modifiers.command {
                let keys = [
                    egui::Key::Num1,
                    egui::Key::Num2,
                    egui::Key::Num3,
                    egui::Key::Num4,
                    egui::Key::Num5,
                    egui::Key::Num6,
                    egui::Key::Num7,
                    egui::Key::Num8,
                    egui::Key::Num9,
                ];
                let tabs = AppTab::all();
                for (idx, key) in keys.iter().enumerate() {
                    if i.key_pressed(*key) {
                        if let Some(&tab) = tabs.get(idx) {
                            self.active_tab = tab;
                        }
                    }
                }
            }
        });
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                AppEvent::Log(lvl, m) => self.push_log(lvl, m),
                AppEvent::UsbScanned(res) => {
                    self.usb_scanning = false;
                    self.last_usb_scan = Instant::now();
                    match res {
                        Ok(list) => {
                            let count = list.len();
                            self.devices = list;
                            if self.usb_scan_log_next {
                                self.log_info(format!("USB scan complete: {count} device(s) found."));
                            }
                        }
                        Err(e) => {
                            if self.usb_scan_log_next {
                                self.log_err(format!("USB scan failed: {e}"));
                            }
                        }
                    }
                    self.usb_scan_log_next = false;
                }
                AppEvent::QrReady { login_url, tips } => {
                    self.account.qr_url = Some(login_url.clone());
                    self.account.qr_tips = Some(tips);
                    self.account.qr_matrix = QrMatrix::from_data(&login_url);
                    self.account.status_msg =
                        Some("Scan QR code or finish login in browser...".into());
                }
                AppEvent::AuthFinished { sid, result } => {
                    self.account.busy = false;
                    self.account.qr_cancel = None;
                    match result {
                        Ok(tok) => {
                            self.refresh_sessions();
                            self.account.qr_matrix = None;
                            self.account.status_msg =
                                Some(format!("Logged in to {sid} as userId {}", tok.user_id));
                            self.log_info(format!("Logged in to {sid} (userId={})", tok.user_id));
                            self.spawn_detect_region(tok);
                        }
                        Err(e) => {
                            self.account.status_msg = Some(format!("Login failed: {e}"));
                            self.log_err(format!("Login failed ({sid}): {e}"));
                        }
                    }
                }
                AppEvent::AuthStepOutcome { sid, step } => {
                    self.account.busy = false;
                    match step {
                        Ok(AuthStep::Success(tok)) => {
                            if let Err(e) = self.session_store.save(&sid, &tok) {
                                self.log_err(format!("Failed saving session: {e}"));
                            }
                            self.refresh_sessions();
                            self.account.captcha_texture = None;
                            self.account.two_fa_options.clear();
                            self.account.status_msg =
                                Some(format!("Signed in to {sid} (userId={})", tok.user_id));
                            self.log_info(format!("Signed in to {sid} (userId={})", tok.user_id));
                            self.spawn_detect_region(tok);
                        }
                        Ok(AuthStep::InvalidCredentials(msg)) => {
                            self.account.status_msg = Some(msg);
                        }
                        Ok(AuthStep::CaptchaRequired {
                            image_bytes,
                            for_2fa_send,
                            send_option,
                            ..
                        }) => {
                            self.account.captcha_for_2fa = for_2fa_send;
                            self.account.captcha_2fa_option = send_option;
                            self.account.captcha_input.clear();
                            if let Some((img, dims)) = decode_color_image(&image_bytes) {
                                self.account.captcha_size = dims;
                                self.account.captcha_texture = Some(ctx.load_texture(
                                    "mi_captcha",
                                    img,
                                    egui::TextureOptions::LINEAR,
                                ));
                            }
                            self.account.status_msg = Some("Please solve the CAPTCHA.".into());
                        }
                        Ok(AuthStep::TwoFactorRequired { options, .. }) => {
                            self.account.captcha_texture = None;
                            self.account.selected_2fa_option = options.first().copied();
                            self.account.two_fa_options = options;
                            self.account.status_msg = Some(
                                "Two-factor authentication required. Select a method and send code."
                                    .into(),
                            );
                        }
                        Ok(AuthStep::ActionRequired { url }) => {
                            self.account.qr_url = Some(url.clone());
                            self.account.status_msg = Some(format!(
                                "Additional verification required in browser: {url}"
                            ));
                        }
                        Err(e) => {
                            self.account.status_msg = Some(format!("Auth error: {e}"));
                            self.log_err(format!("Auth error: {e}"));
                        }
                    }
                }
                AppEvent::CaptchaRefreshed(res) => {
                    self.account.busy = false;
                    match res {
                        Ok(bytes) => {
                            if let Some((img, dims)) = decode_color_image(&bytes) {
                                self.account.captcha_size = dims;
                                self.account.captcha_texture = Some(ctx.load_texture(
                                    "mi_captcha",
                                    img,
                                    egui::TextureOptions::LINEAR,
                                ));
                                self.account.captcha_input.clear();
                            } else {
                                self.account.status_msg =
                                    Some("Failed to decode refreshed CAPTCHA image.".into());
                            }
                        }
                        Err(e) => {
                            self.account.status_msg = Some(format!("CAPTCHA refresh failed: {e}"));
                        }
                    }
                }
                AppEvent::TwoFactorQuota { quota } => {
                    if let Ok(q) = quota {
                        self.account.two_fa_quota = Some(q);
                    }
                }
                AppEvent::TwoFactorSent { option, result } => {
                    self.account.busy = false;
                    match result {
                        Ok(TwoFactorSendResult::Sent) => {
                            self.account.captcha_texture = None;
                            self.account.status_msg =
                                Some(format!("Code sent to {}.", option.label()));
                        }
                        Ok(TwoFactorSendResult::Cooldown { wait_secs }) => {
                            self.account.status_msg =
                                Some(format!("Please wait {wait_secs}s before resending."));
                        }
                        Ok(TwoFactorSendResult::CaptchaRequired { image_bytes, .. }) => {
                            self.account.captcha_for_2fa = true;
                            self.account.captcha_2fa_option = Some(option);
                            if let Some((img, dims)) = decode_color_image(&image_bytes) {
                                self.account.captcha_size = dims;
                                self.account.captcha_texture = Some(ctx.load_texture(
                                    "mi_captcha_2fa",
                                    img,
                                    egui::TextureOptions::LINEAR,
                                ));
                            }
                            self.account.status_msg =
                                Some("Solve CAPTCHA to send 2FA code.".into());
                        }
                        Ok(TwoFactorSendResult::QuotaExhausted) => {
                            self.account.status_msg =
                                Some("Daily 2FA code quota exhausted.".into());
                        }
                        Ok(TwoFactorSendResult::Error(e)) | Err(e) => {
                            self.account.status_msg = Some(format!("2FA send error: {e}"));
                        }
                    }
                }
                AppEvent::RegionDetected { region } => match region {
                    Ok((r, zone)) => {
                        self.account.detected_region = Some(r.clone());
                        self.account.selected_zone = zone.clone();
                        self.prefs.selected_zone = zone.clone();
                        self.log_info(format!("Detected region: {r} -> zone: {zone}"));
                    }
                    Err(e) => self.log_warn(format!("Region detection failed: {e}")),
                },
                AppEvent::UnlockStatus(s) => {
                    self.unlock.status = s.clone();
                    self.log_info(format!("[Unlock] {s}"));
                }
                AppEvent::UnlockNotice(res) => {
                    self.unlock.busy = false;
                    match res {
                        Ok(notice) => {
                            self.unlock.status = format!("Ready to unlock {}", notice.product);
                            self.unlock.notice = Some(notice);
                        }
                        Err(e) => {
                            self.unlock.status.clear();
                            self.unlock.error_msg = Some(e.clone());
                            self.log_err(format!("[Unlock] {e}"));
                        }
                    }
                }
                AppEvent::UnlockComplete(res) => {
                    self.unlock.busy = false;
                    match res {
                        Ok(r) => {
                            self.unlock.status = "Unlocked successfully!".into();
                            self.log_info(format!("[Unlock] Success for {}", r.product));
                            self.unlock.result = Some(r);
                        }
                        Err(e) => {
                            self.unlock.status.clear();
                            self.unlock.error_msg = Some(e.clone());
                            self.log_err(format!("[Unlock] Failed: {e}"));
                        }
                    }
                }
                AppEvent::CommunityState(res) => {
                    self.community.busy = false;
                    match res {
                        Ok(st) => {
                            self.log_info(format!("[Community] {}", st.message));
                            self.community.state = Some(st);
                        }
                        Err(e) => {
                            self.log_err(format!("[Community] {e}"));
                            self.community.status_line = e;
                        }
                    }
                }
                AppEvent::CommunityInfo(res) => {
                    self.community.busy = false;
                    match res {
                        Ok(json) => self.community.info_json = Some(json),
                        Err(e) => self.log_err(format!("[Community Info] {e}")),
                    }
                }
                AppEvent::CommunityApply(res) => {
                    self.community.busy = false;
                    match res {
                        Ok(ap) => {
                            self.log_info(format!("[Community Apply] {}", ap.message));
                            self.community.last_apply = Some(ap);
                        }
                        Err(e) => {
                            self.log_err(format!("[Community Apply] {e}"));
                            self.community.status_line = e;
                        }
                    }
                }
                AppEvent::CommunitySched(ev) => match ev {
                    SchedulerEvent::Status(s) => self.community.status_line = s,
                    SchedulerEvent::StateChecked(st) => {
                        self.log_info(format!("[Scheduler] {}", st.message));
                        self.community.state = Some(st);
                    }
                    SchedulerEvent::NtpSynced {
                        beijing_time,
                        target_time,
                        server,
                        rtt_ms,
                    } => {
                        self.community.beijing_clock = beijing_time.format("%H:%M:%S").to_string();
                        self.community.target_time =
                            target_time.format("%H:%M:%S%.3f").to_string();
                        self.log_info(format!("[Scheduler] Synced to {server} (rtt={rtt_ms}ms)"));
                    }
                    SchedulerEvent::Countdown {
                        beijing_now,
                        remaining_ms,
                        warmed_up,
                        ..
                    } => {
                        self.community.beijing_clock = beijing_now.format("%H:%M:%S").to_string();
                        self.community.warmed_up = warmed_up;
                        let secs = remaining_ms.max(0) / 1000;
                        let h = secs / 3600;
                        let m = (secs % 3600) / 60;
                        let s = secs % 60;
                        let ms = remaining_ms.max(0) % 1000;
                        self.community.remaining_text = format!("{h:02}:{m:02}:{s:02}.{ms:03}");
                    }
                    SchedulerEvent::WarmupSent => {
                        self.community.warmed_up = true;
                        self.log_info("[Scheduler] Pre-flight HTTP warm-up sent.");
                    }
                    SchedulerEvent::Sending { send_time } => {
                        self.community.status_line =
                            format!("Fired at {} GMT+8", send_time.format("%H:%M:%S%.6f"));
                    }
                    SchedulerEvent::Result(r) => {
                        self.log_info(format!("[Scheduler Result] {}", r.message));
                        self.community.last_apply = Some(r);
                    }
                    SchedulerEvent::Stopped => {
                        self.community.scheduler_running = false;
                        self.community.remaining_text = "Stopped".into();
                    }
                },
                AppEvent::CommunitySchedDone(res) => {
                    self.community.scheduler_running = false;
                    if let Err(e) = res {
                        self.community.status_line = format!("Scheduler error: {e}");
                        self.log_err(format!("[Scheduler] {e}"));
                    }
                }
                AppEvent::FlashScanDone(roms) => {
                    self.flash.scanning = false;
                    let count = roms.len();
                    self.flash.scanned_roms = roms;
                    self.log_info(format!(
                        "Scanned {}: found {count} ROM(s).",
                        self.flash.scan_dir
                    ));
                }
                AppEvent::FlashExtractProgress { done, total, name } => {
                    self.flash.progress = done as f32 / total.max(1) as f32;
                    self.flash.status = format!("Extracting {name}...");
                    self.flash.transfer_detail = format!(
                        "{} / {}",
                        format_bytes(done),
                        format_bytes(total)
                    );
                }
                AppEvent::FlashExtracted(res) => {
                    self.flash.busy = false;
                    self.flash.transfer_detail.clear();
                    match res {
                        Ok(dir) => {
                            self.flash.progress = 1.0;
                            self.flash.status = "Extraction complete!".into();
                            self.log_info(format!("Extracted ROM to {}", dir.display()));
                            self.select_rom_dir(dir);
                        }
                        Err(e) => {
                            self.flash.status = format!("Extraction failed: {e}");
                            self.log_err(format!("[Flash] {e}"));
                        }
                    }
                }
                AppEvent::FlashExec(ev) => match ev {
                    FlashEvent::StepStarted {
                        index,
                        total,
                        summary,
                    } => {
                        self.flash.step_index = index;
                        self.flash.step_total = total.max(1);
                        self.flash.step_started_at = Some(Instant::now());
                        self.flash.progress = index as f32 / total.max(1) as f32;
                        self.flash.status = format!("[{}/{}] {summary}", index + 1, total);
                        self.flash.transfer_detail.clear();
                        self.flash
                            .log_lines
                            .push(format!("[{}/{}] {summary}", index + 1, total));
                    }
                    FlashEvent::StepProgress {
                        index,
                        sent_bytes,
                        total_bytes,
                    } => {
                        let step_frac = sent_bytes as f32 / total_bytes.max(1) as f32;
                        let total_steps = self.flash.step_total.max(1) as f32;
                        self.flash.progress = ((index as f32 + step_frac) / total_steps).min(1.0);
                        let speed = self
                            .flash
                            .step_started_at
                            .map(|t| {
                                let secs = t.elapsed().as_secs_f64().max(0.05);
                                (sent_bytes as f64 / (1024.0 * 1024.0)) / secs
                            })
                            .unwrap_or(0.0);
                        self.flash.transfer_detail = format!(
                            "{} / {} ({speed:.1} MiB/s)",
                            format_bytes(sent_bytes as u64),
                            format_bytes(total_bytes as u64)
                        );
                    }
                    FlashEvent::StepCompleted { message, .. } => {
                        self.flash.log_lines.push(format!("  OK: {message}"));
                    }
                    FlashEvent::Log(l) => self.flash.log_lines.push(l),
                    FlashEvent::Completed => {
                        self.flash.progress = 1.0;
                        self.flash.transfer_detail.clear();
                        self.flash.status = "Flashing complete!".into();
                        self.flash.log_lines.push("Flashing complete!".into());
                    }
                },
                AppEvent::FlashDone(res) => {
                    self.flash.busy = false;
                    if let Err(e) = res {
                        self.flash.status = format!("Flash failed: {e}");
                        self.flash.log_lines.push(format!("ERROR: {e}"));
                        self.log_err(format!("[Flash] {e}"));
                    }
                }
                AppEvent::FastbootInfo(res) => {
                    self.fastboot.busy = false;
                    match res {
                        Ok(info) => {
                            let prod = if info.product.is_empty() {
                                "Fastboot device".to_string()
                            } else {
                                info.product.clone()
                            };
                            self.fastboot.status = format!("Connected: {prod}");
                            self.log_info(format!("[Fastboot] Read variables for {prod}"));
                            self.fastboot.device_info = Some(info);
                        }
                        Err(e) => {
                            self.fastboot.status = format!("Error: {e}");
                            self.log_err(format!("[Fastboot] {e}"));
                        }
                    }
                }
                AppEvent::FastbootProgress { sent, total } => {
                    self.fastboot.progress = sent as f32 / total.max(1) as f32;
                }
                AppEvent::FastbootCmdDone(res) => {
                    self.fastboot.busy = false;
                    match res {
                        Ok(out) => {
                            self.fastboot.progress = 1.0;
                            self.fastboot.status = "Command completed".into();
                            self.fastboot.console_log.push(out.clone());
                            self.log_info(format!("[Fastboot] {out}"));
                        }
                        Err(e) => {
                            self.fastboot.status = format!("Error: {e}");
                            self.fastboot.console_log.push(format!("ERROR: {e}"));
                            self.log_err(format!("[Fastboot] {e}"));
                        }
                    }
                }
                AppEvent::AssistantInfo(res) => {
                    self.assistant.busy = false;
                    match res {
                        Ok(info) => {
                            self.assistant.status = format!("Connected: {}", info.model);
                            self.assistant.device_info = Some(info);
                        }
                        Err(e) => {
                            self.assistant.status = format!("Error: {e}");
                            self.log_err(format!("[Assistant] {e}"));
                        }
                    }
                }
                AppEvent::AssistantRoms(res) => {
                    self.assistant.busy = false;
                    match res {
                        Ok(roms) => {
                            self.assistant.status =
                                format!("Found {} official ROM(s).", roms.len());
                            self.assistant.flashable_roms = roms;
                        }
                        Err(e) => {
                            self.assistant.status = format!("Error: {e}");
                            self.log_err(format!("[Assistant] {e}"));
                        }
                    }
                }
                AppEvent::AssistantSideloadProg(p) => {
                    self.assistant.sideload_phase = p.phase;
                    self.assistant.sideload_pct = p.percent;
                    self.assistant.sideload_msg = p.message;
                }
                AppEvent::AssistantPullProg(bytes) => {
                    self.assistant.pull_bytes_done = bytes;
                }
                AppEvent::AssistantActionDone(res) => {
                    self.assistant.busy = false;
                    match res {
                        Ok(msg) => {
                            self.assistant.status = "Done".into();
                            self.assistant.last_output = Some(msg.clone());
                            self.log_info(format!("[Assistant] {msg}"));
                        }
                        Err(e) => {
                            self.assistant.status = format!("Error: {e}");
                            self.assistant.last_output = Some(format!("ERROR: {e}"));
                            self.log_err(format!("[Assistant] {e}"));
                        }
                    }
                }
                AppEvent::AssistantLs(res) => {
                    self.assistant.busy = false;
                    match res {
                        Ok(entries) => {
                            self.assistant.status = format!("{} entries", entries.len());
                            self.assistant.remote_entries = entries;
                        }
                        Err(e) => {
                            self.assistant.status = format!("Error: {e}");
                            self.log_err(format!("[Assistant LIS2] {e}"));
                        }
                    }
                }
                AppEvent::FceInspect(res) => {
                    self.fce.busy = false;
                    match res {
                        Ok(info) => {
                            self.fce.status = format!("Loaded {} items", info.items.len());
                            self.log_info(format!(
                                "[FCE] Inspected archive ({} items, {})",
                                info.items.len(),
                                format_bytes(info.archive_size)
                            ));
                            self.fce.archive_info = Some(info);
                        }
                        Err(e) => {
                            self.fce.status = format!("Error: {e}");
                            self.log_err(format!("[FCE] {e}"));
                        }
                    }
                }
                AppEvent::FceProgress {
                    item,
                    done,
                    total,
                    batch_idx,
                    batch_total,
                } => {
                    let item_frac = done as f32 / total.max(1) as f32;
                    self.fce.progress =
                        ((batch_idx as f32 + item_frac) / batch_total.max(1) as f32).min(1.0);
                    self.fce.status = format!(
                        "[{}/{}] Extracting {item}...",
                        batch_idx + 1,
                        batch_total.max(1)
                    );
                }
                AppEvent::FceExtractDone(res) => {
                    self.fce.busy = false;
                    match res {
                        Ok(list) => {
                            self.fce.progress = 1.0;
                            self.fce.status = format!("Extracted {} file(s)", list.len());
                            for (p, md5) in &list {
                                self.log_info(format!(
                                    "[FCE] Extracted {} (MD5: {md5})",
                                    p.display()
                                ));
                            }
                            self.fce.last_extracted = list;
                        }
                        Err(e) => {
                            self.fce.status = format!("Error: {e}");
                            self.log_err(format!("[FCE] {e}"));
                        }
                    }
                }
            }
        }
    }

    fn nav_button(ui: &mut egui::Ui, tab: AppTab, selected: bool) -> egui::Response {
        let desired = egui::vec2(ui.available_width(), 34.0);
        let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
        let painter = ui.painter();

        if selected {
            painter.rect_filled(rect, egui::Rounding::same(7.0), ACCENT_BG);
            // Crisp left active accent indicator bar
            let bar = egui::Rect::from_min_size(
                egui::pos2(rect.min.x + 2.0, rect.min.y + 7.0),
                egui::vec2(3.0, rect.height() - 14.0),
            );
            painter.rect_filled(bar, egui::Rounding::same(2.0), ACCENT);
        } else if resp.hovered() {
            painter.rect_filled(rect, egui::Rounding::same(7.0), BG_HOVER);
        }

        let icon_color = if selected { ACCENT } else { TEXT_SECONDARY };
        let text_color = if selected { TEXT_PRIMARY } else { TEXT_SECONDARY };

        let icon_rect = egui::Rect::from_min_size(
            egui::pos2(rect.min.x + 12.0, rect.center().y - 8.0),
            egui::vec2(16.0, 16.0),
        );
        paint_icon(painter, icon_rect, tab.icon(), icon_color);

        painter.text(
            egui::pos2(rect.min.x + 36.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            tab.label(),
            egui::FontId::proportional(13.5),
            text_color,
        );

        resp
    }
}

impl eframe::App for MiToolApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Ok(json) = serde_json::to_string(&self.prefs) {
            storage.set_string(PREFS_STORAGE_KEY, json);
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);
        self.handle_shortcuts(ctx);

        // Background auto-scan USB every 3 seconds when enabled and idle
        if self.prefs.auto_scan_usb
            && !self.usb_scanning
            && self.last_usb_scan.elapsed() >= Duration::from_secs(3)
        {
            self.spawn_usb_scan(false);
        }
        if self.prefs.auto_scan_usb {
            ctx.request_repaint_after(Duration::from_secs(3));
        }

        let is_narrow = ctx.screen_rect().width() < 760.0;

        if is_narrow {
            // Mobile / Android portrait layout: sleek top bar + bottom icon tabs
            egui::TopBottomPanel::top("mobile_header")
                .frame(
                    egui::Frame::none()
                        .fill(BG_SIDEBAR)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        draw_brand_mark(ui, 22.0);
                        ui.label(
                            egui::RichText::new("MiTool-RS")
                                .color(TEXT_PRIMARY)
                                .strong()
                                .size(16.5),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            badge(ui, &format!("v{}", env!("CARGO_PKG_VERSION")), ACCENT);
                            if !self.devices.is_empty() {
                                badge(ui, &format!("{} USB", self.devices.len()), SUCCESS);
                            }
                        });
                    });
                });

            egui::TopBottomPanel::bottom("mobile_nav")
                .frame(
                    egui::Frame::none()
                        .fill(BG_SIDEBAR)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .inner_margin(egui::Margin::symmetric(6.0, 6.0)),
                )
                .show(ctx, |ui| {
                    egui::ScrollArea::horizontal().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for &tab in AppTab::all() {
                                let selected = self.active_tab == tab;
                                if ui.selectable_label(selected, tab.label()).clicked() {
                                    self.active_tab = tab;
                                }
                            }
                        });
                    });
                });
        } else {
            // Desktop layout (Linux / Windows): refined icon sidebar
            egui::SidePanel::left("desktop_nav")
                .resizable(false)
                .exact_width(214.0)
                .frame(
                    egui::Frame::none()
                        .fill(BG_SIDEBAR)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .inner_margin(egui::Margin::same(12.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        draw_brand_mark(ui, 26.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.label(
                                egui::RichText::new("MiTool-RS")
                                    .color(TEXT_PRIMARY)
                                    .strong()
                                    .size(16.0),
                            );
                            ui.label(
                                egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                    .color(TEXT_MUTED)
                                    .size(11.0),
                            );
                        });
                    });

                    ui.add_space(14.0);
                    ui.separator();
                    ui.add_space(8.0);

                    for &tab in AppTab::all() {
                        let selected = self.active_tab == tab;
                        if Self::nav_button(ui, tab, selected).clicked() {
                            self.active_tab = tab;
                        }
                        ui.add_space(2.0);
                    }

                    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} • {}",
                                self.diagnostics.os, self.diagnostics.arch
                            ))
                            .color(TEXT_MUTED)
                            .size(11.0),
                        );
                        ui.add_space(4.0);
                        ui.separator();
                        ui.add_space(4.0);
                        let dev_count = self.devices.len();
                        let dot_col = if dev_count > 0 { SUCCESS } else { TEXT_MUTED };
                        ui.horizontal(|ui| {
                            let (r, _) =
                                ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                            ui.painter().circle_filled(r.center(), 3.2, dot_col);
                            ui.label(
                                egui::RichText::new(if dev_count == 0 {
                                    "No USB devices".to_string()
                                } else {
                                    format!("{dev_count} USB device(s)")
                                })
                                .color(if dev_count > 0 {
                                    TEXT_PRIMARY
                                } else {
                                    TEXT_SECONDARY
                                })
                                .size(12.0),
                            );
                        });
                    });
                });
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(crate::theme::BG_CANVAS)
                    .inner_margin(egui::Margin::symmetric(22.0, 18.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| match self.active_tab {
                    AppTab::Dashboard => views::dashboard::show(self, ui),
                    AppTab::Account => views::account::show(self, ui),
                    AppTab::Unlock => views::unlock::show(self, ui),
                    AppTab::Fastboot => views::fastboot::show(self, ui),
                    AppTab::Community => views::community::show(self, ui),
                    AppTab::Flash => views::flash::show(self, ui),
                    AppTab::Assistant => views::assistant::show(self, ui),
                    AppTab::Fce => views::fce::show(self, ui),
                    AppTab::Logs => views::logs::show(self, ui),
                });
            });
    }
}

fn decode_color_image(bytes: &[u8]) -> Option<(egui::ColorImage, [f32; 2])> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let w = img.width() as usize;
    let h = img.height() as usize;
    let dims = [w as f32, h as f32];
    Some((egui::ColorImage::from_rgba_unmultiplied([w, h], img.as_raw()), dims))
}
