use chrono::Local;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tokio::sync::mpsc;

use crate::theme::{apply_theme, badge, BG_SURFACE, BORDER, MI_ORANGE, TEXT_PRIMARY, TEXT_SECONDARY};
use crate::views::{
    self,
    account::AccountViewState,
    assistant::AssistantViewState,
    community::CommunityViewState,
    fce::FceViewState,
    flash::FlashViewState,
    logs::LogsViewState,
    unlock::UnlockViewState,
};
use mitool_core::assistant::{
    check_flashable_roms, flash_official_recovery_rom, AssistantAction, AssistantDeviceInfo,
    FlashableRom, MiAssistantClient, SideloadProgress, SyncEntry,
};
use mitool_core::auth::{
    get_region, get_service, region_to_zone, zone_to_unlock_domain, AuthClient, AuthStep,
    PassToken, SessionStore, TwoFactorOption, TwoFactorSendResult, SID_COMMUNITY, SID_UNLOCK,
};
use mitool_core::community::{
    run_auto_apply, ApplyOutcome, CommunityClient, SchedulerEvent, StateOutcome,
};
use mitool_core::fce::{extract_remote_item, inspect_remote_archive, RemoteArchiveInfo};
use mitool_core::flash::{
    available_flash_scripts, execute_flash_script, extract_rom_tgz, find_roms, parse_flash_script,
    FlashEvent,
};
use mitool_core::system::{format_bytes, platform_diagnostics, PlatformDiagnostics};
use mitool_core::unlock::{fetch_clear_notice, run_full_unlock, ClearDeviceNotice, UnlockResult, UnlockStage};
use mitool_core::usb::{enumerate_usb_devices, FastbootClient, UsbDeviceInfo};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTab {
    Dashboard,
    Account,
    Unlock,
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
            AppTab::Community => "Community",
            AppTab::Flash => "Flash ROM",
            AppTab::Assistant => "Mi Assistant",
            AppTab::Fce => "FCE Extractor",
            AppTab::Logs => "Logs",
        }
    }

    pub fn all() -> &'static [AppTab] {
        &[
            AppTab::Dashboard,
            AppTab::Account,
            AppTab::Unlock,
            AppTab::Community,
            AppTab::Flash,
            AppTab::Assistant,
            AppTab::Fce,
            AppTab::Logs,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub timestamp: String,
    pub level: LogLevel,
    pub message: String,
}

pub enum AppEvent {
    Log(LogLevel, String),
    // Account
    QrReady {
        login_url: String,
        tips: String,
        open_browser: bool,
    },
    AuthFinished {
        sid: String,
        result: Result<PassToken, String>,
    },
    AuthStepOutcome {
        sid: String,
        step: Result<AuthStep, String>,
    },
    TwoFactorQuota {
        quota: Result<i64, String>,
    },
    TwoFactorSent {
        option: TwoFactorOption,
        result: Result<TwoFactorSendResult, String>,
    },
    RegionDetected {
        region: Result<String, String>,
    },
    // Unlock
    UnlockStatus(String),
    UnlockNotice(Result<ClearDeviceNotice, String>),
    UnlockComplete(Result<UnlockResult, String>),
    // Community
    CommunityState(Result<StateOutcome, String>),
    CommunityInfo(Result<String, String>),
    CommunityApply(Result<ApplyOutcome, String>),
    CommunitySched(SchedulerEvent),
    CommunitySchedDone(Result<(), String>),
    // Flash
    FlashExtractProgress {
        done: u64,
        total: u64,
        name: String,
    },
    FlashExtracted(Result<PathBuf, String>),
    FlashExec(FlashEvent),
    FlashDone(Result<(), String>),
    // Assistant
    AssistantInfo(Result<AssistantDeviceInfo, String>),
    AssistantRoms(Result<Vec<FlashableRom>, String>),
    AssistantSideloadProg(SideloadProgress),
    AssistantActionDone(Result<String, String>),
    AssistantLs(Result<Vec<SyncEntry>, String>),
    // FCE
    FceInspect(Result<RemoteArchiveInfo, String>),
    FceProgress {
        done: u64,
        total: u64,
    },
    FceExtractDone(Result<PathBuf, String>),
}

pub struct MiToolApp {
    pub rt: tokio::runtime::Runtime,
    tx: mpsc::UnboundedSender<AppEvent>,
    rx: mpsc::UnboundedReceiver<AppEvent>,
    auth_client: Arc<tokio::sync::Mutex<Option<AuthClient>>>,
    pub session_store: SessionStore,
    pub unlock_session: Option<PassToken>,
    pub community_session: Option<PassToken>,
    pub diagnostics: PlatformDiagnostics,
    pub devices: Vec<UsbDeviceInfo>,
    pub active_tab: AppTab,
    pub logs: Vec<LogEntry>,

    pub account: AccountViewState,
    pub unlock: UnlockViewState,
    pub community: CommunityViewState,
    pub flash: FlashViewState,
    pub assistant: AssistantViewState,
    pub fce: FceViewState,
    pub logs_view: LogsViewState,
}

impl MiToolApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_theme(&cc.egui_ctx);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Failed to create Tokio runtime");
        let (tx, rx) = mpsc::unbounded_channel();
        let diagnostics = platform_diagnostics();
        let devices = enumerate_usb_devices().unwrap_or_default();

        let session_store = SessionStore::default_store();
        let unlock_session = session_store.load(SID_UNLOCK).ok().flatten();
        let community_session = session_store.load(SID_COMMUNITY).ok().flatten();

        let mut app = Self {
            rt,
            tx,
            rx,
            auth_client: Arc::new(tokio::sync::Mutex::new(None)),
            session_store,
            unlock_session,
            community_session,
            diagnostics,
            devices,
            active_tab: AppTab::Dashboard,
            logs: Vec::new(),
            account: AccountViewState::new(),
            unlock: UnlockViewState::default(),
            community: CommunityViewState::default(),
            flash: FlashViewState::default(),
            assistant: AssistantViewState::default(),
            fce: FceViewState::default(),
            logs_view: LogsViewState::default(),
        };
        app.log_info(format!(
            "MiTool-RS v{} initialized on {} ({})",
            env!("CARGO_PKG_VERSION"),
            app.diagnostics.os,
            app.diagnostics.arch
        ));
        app
    }

    pub fn refresh_sessions(&mut self) {
        self.unlock_session = self.session_store.load(SID_UNLOCK).ok().flatten();
        self.community_session = self.session_store.load(SID_COMMUNITY).ok().flatten();
    }

    pub fn cached_session(&self, sid: &str) -> Option<&PassToken> {
        match sid {
            SID_UNLOCK => self.unlock_session.as_ref(),
            SID_COMMUNITY => self.community_session.as_ref(),
            _ => None,
        }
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

    pub fn refresh_devices(&mut self) {
        match enumerate_usb_devices() {
            Ok(list) => {
                let count = list.len();
                self.devices = list;
                self.log_info(format!("USB scan complete: {count} device(s) found."));
            }
            Err(e) => {
                self.log_err(format!("USB scan failed: {e}"));
            }
        }
    }

    // -------------------------------------------------------------------------
    // Account spawns
    // -------------------------------------------------------------------------
    pub fn spawn_detect_region(&mut self, token: PassToken) {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = get_region(&token).await.map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::RegionDetected { region: res });
        });
    }

    pub fn spawn_qr_login(&mut self, sid: String, open_browser: bool) {
        self.account.busy = true;
        self.account.qr_texture = None;
        self.account.status_msg = Some("Initializing Xiaomi login session...".into());
        let tx = self.tx.clone();
        let store = self.session_store.clone();
        self.rt.spawn(async move {
            let res = async {
                let mut client = AuthClient::new().map_err(|e| e.to_string())?;
                let init = client
                    .init_service_login(&sid, sid == SID_UNLOCK)
                    .await
                    .map_err(|e| e.to_string())?;
                let qr = client
                    .start_qr_login(&init)
                    .await
                    .map_err(|e| e.to_string())?;
                let _ = tx.send(AppEvent::QrReady {
                    login_url: qr.login_url.clone(),
                    tips: qr.qr_tips.clone(),
                    open_browser,
                });
                if open_browser {
                    let _ = open::that(&qr.login_url);
                }
                let token = client
                    .poll_qr_login(&qr)
                    .await
                    .map_err(|e| e.to_string())?;
                store.save(&sid, &token).map_err(|e| e.to_string())?;
                Ok::<PassToken, String>(token)
            }
            .await;
            let _ = tx.send(AppEvent::AuthFinished { sid, result: res });
        });
    }

    pub fn spawn_credential_login(&mut self, sid: String, user: String, pwd: String) {
        self.account.busy = true;
        self.account.captcha_texture = None;
        self.account.status_msg = Some("Signing in...".into());
        let tx = self.tx.clone();
        let holder = self.auth_client.clone();
        self.rt.spawn(async move {
            let step = async {
                let mut client = AuthClient::new().map_err(|e| e.to_string())?;
                let init = client
                    .init_service_login(&sid, sid == SID_UNLOCK)
                    .await
                    .map_err(|e| e.to_string())?;
                let out = client
                    .submit_credentials(&init, &user, &pwd, None)
                    .await
                    .map_err(|e| e.to_string())?;
                *holder.lock().await = Some(client);
                Ok::<AuthStep, String>(out)
            }
            .await;
            let _ = tx.send(AppEvent::AuthStepOutcome { sid, step });
        });
    }

    pub fn spawn_submit_captcha(
        &mut self,
        code: String,
        for_2fa: bool,
        opt: Option<TwoFactorOption>,
    ) {
        self.account.busy = true;
        let sid = self.account.selected_sid.clone();
        let tx = self.tx.clone();
        let holder = self.auth_client.clone();
        self.rt.spawn(async move {
            let mut guard = holder.lock().await;
            let Some(client) = guard.as_mut() else {
                let _ = tx.send(AppEvent::AuthStepOutcome {
                    sid,
                    step: Err("Auth session expired; sign in again.".into()),
                });
                return;
            };
            if for_2fa {
                if let Some(o) = opt {
                    let res = client
                        .send_2fa_code(o, Some(&code))
                        .await
                        .map_err(|e| e.to_string());
                    let _ = tx.send(AppEvent::TwoFactorSent {
                        option: o,
                        result: res,
                    });
                }
            } else {
                let step = client
                    .submit_login_captcha(&code)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AppEvent::AuthStepOutcome { sid, step });
            }
        });
    }

    pub fn spawn_send_2fa(&mut self, option: TwoFactorOption) {
        self.account.busy = true;
        let tx = self.tx.clone();
        let holder = self.auth_client.clone();
        self.rt.spawn(async move {
            let mut guard = holder.lock().await;
            let Some(client) = guard.as_mut() else {
                let _ = tx.send(AppEvent::TwoFactorSent {
                    option,
                    result: Err("Auth session expired.".into()),
                });
                return;
            };
            let q = client
                .check_2fa_quota(option)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::TwoFactorQuota { quota: q });
            let res = client
                .send_2fa_code(option, None)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::TwoFactorSent {
                option,
                result: res,
            });
        });
    }

    pub fn spawn_verify_2fa(&mut self, option: TwoFactorOption, code: String) {
        self.account.busy = true;
        let sid = self.account.selected_sid.clone();
        let tx = self.tx.clone();
        let holder = self.auth_client.clone();
        self.rt.spawn(async move {
            let mut guard = holder.lock().await;
            let Some(client) = guard.as_mut() else {
                let _ = tx.send(AppEvent::AuthStepOutcome {
                    sid,
                    step: Err("Auth session expired.".into()),
                });
                return;
            };
            let step = client
                .verify_2fa_code(option, &code)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::AuthStepOutcome { sid, step });
        });
    }

    // -------------------------------------------------------------------------
    // Unlock spawns
    // -------------------------------------------------------------------------
    pub fn spawn_unlock_check(&mut self) {
        self.unlock.busy = true;
        self.unlock.notice = None;
        self.unlock.result = None;
        self.unlock.error_msg = None;
        self.unlock.status = "Connecting to Fastboot device...".into();
        let zone = self.account.selected_zone.clone();
        let store = self.session_store.clone();
        let tx = self.tx.clone();

        self.rt.spawn(async move {
            let res = async {
                let pass = store
                    .load(SID_UNLOCK)
                    .map_err(|e| e.to_string())?
                    .ok_or("Not logged in for unlockApi")?;
                let domain = zone_to_unlock_domain(&zone)
                    .ok_or_else(|| format!("Unknown zone: {zone}"))?;
                let service = get_service(&pass, SID_UNLOCK, true)
                    .await
                    .map_err(|e| e.to_string())?;
                let _ = tx.send(AppEvent::UnlockStatus("Reading Fastboot product...".into()));
                let fb = FastbootClient::open(None).map_err(|e| e.to_string())?;
                let product = fb.get_product().await.map_err(|e| e.to_string())?;
                let _ = tx.send(AppEvent::UnlockStatus(format!(
                    "Checking unlock notice for {product}..."
                )));
                fetch_clear_notice(domain, &product, &service)
                    .await
                    .map_err(|e| e.to_string())
            }
            .await;
            let _ = tx.send(AppEvent::UnlockNotice(res));
        });
    }

    pub fn spawn_unlock_execute(&mut self, product: String) {
        self.unlock.busy = true;
        self.unlock.error_msg = None;
        self.unlock.status = "Starting bootloader unlock...".into();
        let zone = self.account.selected_zone.clone();
        let store = self.session_store.clone();
        let tx = self.tx.clone();

        self.rt.spawn(async move {
            let res = async {
                let pass = store
                    .load(SID_UNLOCK)
                    .map_err(|e| e.to_string())?
                    .ok_or("Not logged in for unlockApi")?;
                let domain = zone_to_unlock_domain(&zone)
                    .ok_or_else(|| format!("Unknown zone: {zone}"))?;
                let service = get_service(&pass, SID_UNLOCK, true)
                    .await
                    .map_err(|e| e.to_string())?;
                let fb = FastbootClient::open(None).map_err(|e| e.to_string())?;
                let tx_inner = tx.clone();
                run_full_unlock(domain, &service, &fb, &product, move |stage| {
                    let msg = match stage {
                        UnlockStage::ReadingDeviceToken => "Reading device token...",
                        UnlockStage::RequestingEncryptData => "Requesting encryptData from Xiaomi...",
                        UnlockStage::StagingAndUnlocking => "Staging token & running `oem unlock`...",
                        UnlockStage::Completed(_) => "Unlock complete!",
                        _ => "Working...",
                    };
                    let _ = tx_inner.send(AppEvent::UnlockStatus(msg.into()));
                })
                .await
                .map_err(|e| e.to_string())
            }
            .await;
            let _ = tx.send(AppEvent::UnlockComplete(res));
        });
    }

    // -------------------------------------------------------------------------
    // Community spawns
    // -------------------------------------------------------------------------
    pub fn spawn_community_check(&mut self) {
        self.community.busy = true;
        let store = self.session_store.clone();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = async {
                let pass = store
                    .load(SID_COMMUNITY)
                    .map_err(|e| e.to_string())?
                    .ok_or("Not logged in for 18n_bbs_global")?;
                let service = get_service(&pass, SID_COMMUNITY, false)
                    .await
                    .map_err(|e| e.to_string())?;
                CommunityClient::new(&service, None)
                    .await
                    .map_err(|e| e.to_string())?
                    .fetch_state()
                    .await
                    .map_err(|e| e.to_string())
            }
            .await;
            let _ = tx.send(AppEvent::CommunityState(res));
        });
    }

    pub fn spawn_community_info(&mut self) {
        self.community.busy = true;
        let store = self.session_store.clone();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = async {
                let pass = store
                    .load(SID_COMMUNITY)
                    .map_err(|e| e.to_string())?
                    .ok_or("Not logged in for 18n_bbs_global")?;
                let service = get_service(&pass, SID_COMMUNITY, false)
                    .await
                    .map_err(|e| e.to_string())?;
                let val = CommunityClient::new(&service, None)
                    .await
                    .map_err(|e| e.to_string())?
                    .fetch_info()
                    .await
                    .map_err(|e| e.to_string())?;
                Ok::<String, String>(serde_json::to_string_pretty(&val).unwrap_or_default())
            }
            .await;
            let _ = tx.send(AppEvent::CommunityInfo(res));
        });
    }

    pub fn spawn_community_apply_now(&mut self) {
        self.community.busy = true;
        let store = self.session_store.clone();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = async {
                let pass = store
                    .load(SID_COMMUNITY)
                    .map_err(|e| e.to_string())?
                    .ok_or("Not logged in for 18n_bbs_global")?;
                let service = get_service(&pass, SID_COMMUNITY, false)
                    .await
                    .map_err(|e| e.to_string())?;
                CommunityClient::new(&service, None)
                    .await
                    .map_err(|e| e.to_string())?
                    .apply()
                    .await
                    .map_err(|e| e.to_string())
            }
            .await;
            let _ = tx.send(AppEvent::CommunityApply(res));
        });
    }

    pub fn spawn_community_scheduler(&mut self, delay_ms: i64, repeat_daily: bool) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.community.cancel_flag = cancel.clone();
        self.community.scheduler_running = true;
        self.community.warmed_up = false;
        self.community.status_line = "Starting auto-apply scheduler...".into();

        let store = self.session_store.clone();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = async {
                let pass = store
                    .load(SID_COMMUNITY)
                    .map_err(|e| e.to_string())?
                    .ok_or("Not logged in for 18n_bbs_global")?;
                let service = get_service(&pass, SID_COMMUNITY, false)
                    .await
                    .map_err(|e| e.to_string())?;
                let client = CommunityClient::new(&service, None)
                    .await
                    .map_err(|e| e.to_string())?;
                let tx_ev = tx.clone();
                run_auto_apply(client, delay_ms, repeat_daily, cancel, move |ev| {
                    let _ = tx_ev.send(AppEvent::CommunitySched(ev));
                })
                .await
                .map_err(|e| e.to_string())
            }
            .await;
            let _ = tx.send(AppEvent::CommunitySchedDone(res));
        });
    }

    // -------------------------------------------------------------------------
    // Flash spawns
    // -------------------------------------------------------------------------
    pub fn scan_roms(&mut self) {
        let p = PathBuf::from(&self.flash.scan_dir);
        self.flash.scanned_roms = find_roms(&p);
        self.log_info(format!(
            "Scanned {}: found {} ROM(s).",
            p.display(),
            self.flash.scanned_roms.len()
        ));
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

    pub fn spawn_extract_rom(&mut self, archive: PathBuf) {
        self.flash.busy = true;
        self.flash.progress = 0.0;
        self.flash.status = format!("Extracting {}...", archive.display());
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let tx_prog = tx.clone();
            let res = tokio::task::spawn_blocking(move || {
                extract_rom_tgz(&archive, |done, total, name| {
                    let _ = tx_prog.send(AppEvent::FlashExtractProgress {
                        done,
                        total,
                        name: name.to_string(),
                    });
                })
                .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            let _ = tx.send(AppEvent::FlashExtracted(res));
        });
    }

    pub fn spawn_flash_execute(&mut self) {
        let steps = self.flash.parsed_steps.clone();
        if steps.is_empty() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.flash.cancel_flag = cancel.clone();
        self.flash.busy = true;
        self.flash.progress = 0.0;
        self.flash.log_lines.clear();
        self.flash.status = "Connecting to Fastboot device...".into();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = async {
                let fb = FastbootClient::open(None).map_err(|e| e.to_string())?;
                let tx_ev = tx.clone();
                execute_flash_script(&fb, &steps, cancel, move |ev| {
                    let _ = tx_ev.send(AppEvent::FlashExec(ev));
                })
                .await
                .map_err(|e| e.to_string())
            }
            .await;
            let _ = tx.send(AppEvent::FlashDone(res));
        });
    }

    // -------------------------------------------------------------------------
    // Assistant spawns
    // -------------------------------------------------------------------------
    pub fn spawn_assistant_read_info(&mut self) {
        self.assistant.busy = true;
        self.assistant.status = "Reading device info...".into();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = async {
                let mut client = MiAssistantClient::connect(None)
                    .await
                    .map_err(|e| e.to_string())?;
                client.read_device_info().await.map_err(|e| e.to_string())
            }
            .await;
            let _ = tx.send(AppEvent::AssistantInfo(res));
        });
    }

    pub fn spawn_assistant_check_roms(&mut self) {
        self.assistant.busy = true;
        self.assistant.status = "Checking official flashable ROMs...".into();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = async {
                let mut client = MiAssistantClient::connect(None)
                    .await
                    .map_err(|e| e.to_string())?;
                let info = client.read_device_info().await.map_err(|e| e.to_string())?;
                check_flashable_roms(&info.fields)
                    .await
                    .map_err(|e| e.to_string())
            }
            .await;
            let _ = tx.send(AppEvent::AssistantRoms(res));
        });
    }

    pub fn spawn_assistant_sideload(&mut self, zip_path: PathBuf) {
        self.assistant.busy = true;
        self.assistant.sideload_pct = 0;
        self.assistant.sideload_phase = 0;
        self.assistant.sideload_msg = "Starting...".into();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = async {
                let mut client = MiAssistantClient::connect(None)
                    .await
                    .map_err(|e| e.to_string())?;
                let info = client.read_device_info().await.map_err(|e| e.to_string())?;
                let tx_p = tx.clone();
                flash_official_recovery_rom(&mut client, &info.fields, &zip_path, move |p| {
                    let _ = tx_p.send(AppEvent::AssistantSideloadProg(p));
                })
                .await
                .map_err(|e| e.to_string())
            }
            .await;
            let _ = tx.send(AppEvent::AssistantActionDone(res));
        });
    }

    pub fn spawn_assistant_action(&mut self, action: AssistantAction) {
        self.assistant.busy = true;
        self.assistant.status = format!("Running {}...", action.label());
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = async {
                let mut client = MiAssistantClient::connect(None)
                    .await
                    .map_err(|e| e.to_string())?;
                client.run_action(action).await.map_err(|e| e.to_string())
            }
            .await;
            let _ = tx.send(AppEvent::AssistantActionDone(res));
        });
    }

    pub fn spawn_assistant_format_frp(&mut self, signed_token: String) {
        self.assistant.busy = true;
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = async {
                let mut client = MiAssistantClient::connect(None)
                    .await
                    .map_err(|e| e.to_string())?;
                client
                    .format_frp(&signed_token)
                    .await
                    .map_err(|e| e.to_string())
            }
            .await;
            let _ = tx.send(AppEvent::AssistantActionDone(res));
        });
    }

    pub fn spawn_assistant_ls(&mut self, dir: String) {
        self.assistant.busy = true;
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = async {
                let mut client = MiAssistantClient::connect(None)
                    .await
                    .map_err(|e| e.to_string())?;
                client.sync_list_v2(&dir).await.map_err(|e| e.to_string())
            }
            .await;
            let _ = tx.send(AppEvent::AssistantLs(res));
        });
    }

    pub fn spawn_assistant_pull(&mut self, remote: String, local: PathBuf) {
        self.assistant.busy = true;
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = async {
                let mut client = MiAssistantClient::connect(None)
                    .await
                    .map_err(|e| e.to_string())?;
                let bytes = client
                    .sync_pull_v2(&remote, &local, |_| {})
                    .await
                    .map_err(|e| e.to_string())?;
                Ok::<String, String>(format!("Pulled {} to {}", format_bytes(bytes), local.display()))
            }
            .await;
            let _ = tx.send(AppEvent::AssistantActionDone(res));
        });
    }

    // -------------------------------------------------------------------------
    // FCE spawns
    // -------------------------------------------------------------------------
    pub fn spawn_fce_inspect(&mut self, url: String) {
        self.fce.busy = true;
        self.fce.progress = 0.0;
        self.fce.status = "Inspecting remote firmware archive...".into();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = inspect_remote_archive(&url)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::FceInspect(res));
        });
    }

    pub fn spawn_fce_extract(
        &mut self,
        url: String,
        filename: String,
        out_dir: PathBuf,
        concurrency: usize,
    ) {
        self.fce.busy = true;
        self.fce.progress = 0.0;
        self.fce.status = format!("Extracting {filename}...");
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let tx_p = tx.clone();
            let res = extract_remote_item(&url, &filename, &out_dir, concurrency, move |a, b| {
                let _ = tx_p.send(AppEvent::FceProgress { done: a, total: b });
            })
            .await
            .map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::FceExtractDone(res));
        });
    }

    // -------------------------------------------------------------------------
    // Event processing
    // -------------------------------------------------------------------------
    fn poll_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                AppEvent::Log(lvl, m) => self.push_log(lvl, m),
                AppEvent::QrReady {
                    login_url,
                    tips,
                    open_browser,
                } => {
                    self.account.qr_url = Some(login_url.clone());
                    self.account.qr_tips = Some(tips);
                    if !open_browser {
                        if let Some(img) = render_qr_color_image(&login_url) {
                            self.account.qr_texture =
                                Some(ctx.load_texture("mi_qr", img, egui::TextureOptions::NEAREST));
                        }
                    }
                    self.account.status_msg = Some("Scan QR code or finish login in browser...".into());
                }
                AppEvent::AuthFinished { sid, result } => {
                    self.account.busy = false;
                    match result {
                        Ok(tok) => {
                            self.refresh_sessions();
                            self.account.qr_texture = None;
                            self.account.status_msg =
                                Some(format!("Logged in to {sid} as userId {}", tok.user_id));
                            self.log_info(format!("Logged in to {sid} (userId={})", tok.user_id));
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
                            if let Some(img) = decode_color_image(&image_bytes) {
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
                            self.account.status_msg =
                                Some("Two-factor authentication required. Select a method and send code.".into());
                        }
                        Ok(AuthStep::ActionRequired { url }) => {
                            self.account.qr_url = Some(url.clone());
                            self.account.status_msg =
                                Some(format!("Additional verification required in browser: {url}"));
                        }
                        Err(e) => {
                            self.account.status_msg = Some(format!("Auth error: {e}"));
                            self.log_err(format!("Auth error: {e}"));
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
                            if let Some(img) = decode_color_image(&image_bytes) {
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
                            self.account.status_msg = Some("Daily 2FA code quota exhausted.".into());
                        }
                        Ok(TwoFactorSendResult::Error(e)) | Err(e) => {
                            self.account.status_msg = Some(format!("2FA send error: {e}"));
                        }
                    }
                }
                AppEvent::RegionDetected { region } => match region {
                    Ok(r) => {
                        let zone = region_to_zone(&r).to_string();
                        self.account.detected_region = Some(r.clone());
                        self.account.selected_zone = zone.clone();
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
                        self.community.target_time = target_time.format("%H:%M:%S%.3f").to_string();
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
                        self.community.status_line = format!(
                            "Fired at {} GMT+8",
                            send_time.format("%H:%M:%S%.6f")
                        );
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
                AppEvent::FlashExtractProgress { done, total, name } => {
                    self.flash.progress = done as f32 / total.max(1) as f32;
                    self.flash.status = format!("Extracting {name}...");
                }
                AppEvent::FlashExtracted(res) => {
                    self.flash.busy = false;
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
                        self.flash.progress = index as f32 / total.max(1) as f32;
                        self.flash.status = format!("[{}/{}] {summary}", index + 1, total);
                        self.flash.log_lines.push(format!("[{}/{}] {summary}", index + 1, total));
                    }
                    FlashEvent::StepCompleted { message, .. } => {
                        self.flash.log_lines.push(format!("  OK: {message}"));
                    }
                    FlashEvent::StepProgress { .. } => {}
                    FlashEvent::Log(l) => self.flash.log_lines.push(l),
                    FlashEvent::Completed => {
                        self.flash.progress = 1.0;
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
                            self.assistant.status = format!("Found {} official ROM(s).", roms.len());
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
                AppEvent::FceProgress { done, total } => {
                    self.fce.progress = done as f32 / total.max(1) as f32;
                }
                AppEvent::FceExtractDone(res) => {
                    self.fce.busy = false;
                    match res {
                        Ok(p) => {
                            self.fce.progress = 1.0;
                            self.fce.status = format!("Saved to {}", p.display());
                            self.log_info(format!("[FCE] Extracted to {}", p.display()));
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
}

impl eframe::App for MiToolApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);

        // Request repaint while any background job is active
        if self.account.busy
            || self.unlock.busy
            || self.community.busy
            || self.community.scheduler_running
            || self.flash.busy
            || self.assistant.busy
            || self.fce.busy
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }

        let is_narrow = ctx.screen_rect().width() < 740.0;

        if is_narrow {
            // Mobile / Android portrait layout: compact top bar + scrollable bottom tabs
            egui::TopBottomPanel::top("mobile_header")
                .frame(
                    egui::Frame::none()
                        .fill(BG_SURFACE)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER))
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Mi").color(TEXT_PRIMARY).strong().size(18.0));
                        ui.label(egui::RichText::new("Tool-RS").color(MI_ORANGE).strong().size(18.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            badge(ui, &format!("v{}", env!("CARGO_PKG_VERSION")), MI_ORANGE);
                        });
                    });
                });

            egui::TopBottomPanel::bottom("mobile_nav")
                .frame(
                    egui::Frame::none()
                        .fill(BG_SURFACE)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER))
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
            // Desktop layout (Linux / Windows): left sidebar
            egui::SidePanel::left("desktop_nav")
                .resizable(false)
                .exact_width(196.0)
                .frame(
                    egui::Frame::none()
                        .fill(BG_SURFACE)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER))
                        .inner_margin(egui::Margin::same(12.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("▌").color(MI_ORANGE).strong().size(20.0));
                        ui.label(egui::RichText::new("Mi").color(TEXT_PRIMARY).strong().size(20.0));
                        ui.label(egui::RichText::new("Tool").color(MI_ORANGE).strong().size(20.0));
                    });
                    ui.small(
                        egui::RichText::new(format!("Rust Edition v{}", env!("CARGO_PKG_VERSION")))
                            .color(TEXT_SECONDARY),
                    );
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(6.0);

                    for &tab in AppTab::all() {
                        let selected = self.active_tab == tab;
                        let text = egui::RichText::new(tab.label())
                            .color(if selected { MI_ORANGE } else { TEXT_PRIMARY })
                            .strong();
                        let btn = egui::SelectableLabel::new(selected, text);
                        if ui.add_sized([172.0, 34.0], btn).clicked() {
                            self.active_tab = tab;
                        }
                    }

                    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                        ui.small(
                            egui::RichText::new(format!(
                                "{} • {}",
                                self.diagnostics.os, self.diagnostics.arch
                            ))
                            .color(TEXT_SECONDARY),
                        );
                        ui.separator();
                        ui.small(
                            egui::RichText::new(format!("{} USB device(s)", self.devices.len()))
                                .color(TEXT_SECONDARY),
                        );
                    });
                });
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| match self.active_tab {
                AppTab::Dashboard => views::dashboard::show(self, ui),
                AppTab::Account => views::account::show(self, ui),
                AppTab::Unlock => views::unlock::show(self, ui),
                AppTab::Community => views::community::show(self, ui),
                AppTab::Flash => views::flash::show(self, ui),
                AppTab::Assistant => views::assistant::show(self, ui),
                AppTab::Fce => views::fce::show(self, ui),
                AppTab::Logs => views::logs::show(self, ui),
            });
        });
    }
}

fn render_qr_color_image(data: &str) -> Option<egui::ColorImage> {
    let code = qrcode::QrCode::new(data.as_bytes()).ok()?;
    let width = code.width();
    let quiet = 4;
    let scale = 6;
    let dim = (width + quiet * 2) * scale;
    let mut pixels = vec![egui::Color32::WHITE; dim * dim];

    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == qrcode::Color::Dark {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = (x + quiet) * scale + dx;
                        let py = (y + quiet) * scale + dy;
                        pixels[py * dim + px] = egui::Color32::BLACK;
                    }
                }
            }
        }
    }
    Some(egui::ColorImage {
        size: [dim, dim],
        pixels,
    })
}

fn decode_color_image(bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}
