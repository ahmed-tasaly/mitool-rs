use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use mitool_core::assistant::{AssistantDeviceInfo, FlashableRom, SideloadProgress, SyncEntry};
use mitool_core::auth::{AuthStep, PassToken, TwoFactorOption, TwoFactorSendResult};
use mitool_core::community::{ApplyOutcome, SchedulerEvent, StateOutcome};
use mitool_core::fce::RemoteArchiveInfo;
use mitool_core::flash::{FlashEvent, RomEntry};
use mitool_core::unlock::{ClearDeviceNotice, UnlockResult};
use mitool_core::usb::{FastbootDeviceInfo, UsbDeviceInfo};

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

/// User settings persisted cleanly via `eframe::Storage`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppPreferences {
    pub selected_zone: String,
    pub flash_scan_dir: String,
    pub fce_out_dir: String,
    pub fce_concurrency: usize,
    pub auto_scan_usb: bool,
    pub community_delay_ms: String,
    pub community_repeat_daily: bool,
}

impl Default for AppPreferences {
    fn default() -> Self {
        let dl = crate::platform::default_download_dir()
            .to_string_lossy()
            .to_string();
        Self {
            selected_zone: "Singapore".into(),
            flash_scan_dir: dl.clone(),
            fce_out_dir: dl,
            fce_concurrency: 12,
            auto_scan_usb: true,
            community_delay_ms: "500".into(),
            community_repeat_daily: true,
        }
    }
}

pub enum AppEvent {
    Log(LogLevel, String),
    UsbScanned(Result<Vec<UsbDeviceInfo>, String>),
    // Account
    QrReady {
        login_url: String,
        tips: String,
    },
    AuthFinished {
        sid: String,
        result: Result<PassToken, String>,
    },
    AuthStepOutcome {
        sid: String,
        step: Result<AuthStep, String>,
    },
    CaptchaRefreshed(Result<Vec<u8>, String>),
    TwoFactorQuota {
        quota: Result<i64, String>,
    },
    TwoFactorSent {
        option: TwoFactorOption,
        result: Result<TwoFactorSendResult, String>,
    },
    RegionDetected {
        region: Result<(String, String), String>,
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
    FlashScanDone(Vec<RomEntry>),
    FlashExtractProgress {
        done: u64,
        total: u64,
        name: String,
    },
    FlashExtracted(Result<PathBuf, String>),
    FlashExec(FlashEvent),
    FlashDone(Result<(), String>),
    // Fastboot Toolkit
    FastbootInfo(Result<FastbootDeviceInfo, String>),
    FastbootProgress {
        sent: usize,
        total: usize,
    },
    FastbootCmdDone(Result<String, String>),
    // Assistant
    AssistantInfo(Result<AssistantDeviceInfo, String>),
    AssistantRoms(Result<Vec<FlashableRom>, String>),
    AssistantSideloadProg(SideloadProgress),
    AssistantPullProg(u64),
    AssistantActionDone(Result<String, String>),
    AssistantLs(Result<Vec<SyncEntry>, String>),
    // FCE
    FceInspect(Result<RemoteArchiveInfo, String>),
    FceProgress {
        item: String,
        done: u64,
        total: u64,
        batch_idx: usize,
        batch_total: usize,
    },
    FceExtractDone(Result<Vec<(PathBuf, String)>, String>),
}
