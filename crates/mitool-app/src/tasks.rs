use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;

use crate::app::MiToolApp;
use crate::events::AppEvent;
use crate::platform::{open_url, set_wake_lock};
use mitool_core::assistant::{
    check_flashable_roms, compute_file_hashes_async, flash_official_recovery_rom, AssistantAction,
    MiAssistantClient,
};
use mitool_core::auth::{
    get_region, get_service, get_zone_by_user_id, region_to_zone, zone_to_unlock_domain,
    AuthClient, PassToken, SessionStore, TwoFactorOption, SID_COMMUNITY, SID_UNLOCK,
};
use mitool_core::community::{run_auto_apply, CommunityClient};
use mitool_core::fce::{extract_remote_item_cancellable, inspect_remote_archive};
use mitool_core::flash::{execute_flash_script, extract_rom_tgz_cancellable, find_roms};
use mitool_core::system::format_bytes;
use mitool_core::unlock::{fetch_clear_notice, run_full_unlock, UnlockStage};
use mitool_core::usb::{enumerate_usb_devices, FastbootClient};

/// Helper that sends an `AppEvent` and wakes the `egui` event loop immediately.
#[derive(Clone)]
pub struct EventSink {
    tx: mpsc::UnboundedSender<AppEvent>,
    ctx: egui::Context,
}

impl EventSink {
    pub fn new(tx: mpsc::UnboundedSender<AppEvent>, ctx: egui::Context) -> Self {
        Self { tx, ctx }
    }

    pub fn send(&self, ev: AppEvent) {
        let _ = self.tx.send(ev);
        self.ctx.request_repaint();
    }
}

async fn load_community_client(store: &SessionStore) -> Result<CommunityClient, String> {
    let pass = store
        .load(SID_COMMUNITY)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Not logged in for 18n_bbs_global".to_string())?;
    let service = get_service(&pass, SID_COMMUNITY, false)
        .await
        .map_err(|e| e.to_string())?;
    CommunityClient::new(&service, None)
        .await
        .map_err(|e| e.to_string())
}

impl MiToolApp {
    pub fn spawn_usb_scan(&mut self, log_result: bool) {
        if self.usb_scanning {
            return;
        }
        self.usb_scanning = true;
        self.usb_scan_log_next = log_result;
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = tokio::task::spawn_blocking(enumerate_usb_devices)
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            sink.send(AppEvent::UsbScanned(res));
        });
    }

    // -------------------------------------------------------------------------
    // Account tasks
    // -------------------------------------------------------------------------
    pub fn spawn_detect_region(&mut self, token: PassToken) {
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                let reg = get_region(&token).await.map_err(|e| e.to_string())?;
                let mut zone = region_to_zone(&reg).to_string();
                if let Ok(uid) = token.user_id.trim().parse::<u64>() {
                    if let Ok(Some(idc_zone)) = get_zone_by_user_id(uid).await {
                        if zone_to_unlock_domain(&idc_zone).is_some() {
                            zone = idc_zone;
                        }
                    }
                }
                Ok::<(String, String), String>((reg, zone))
            }
            .await;
            sink.send(AppEvent::RegionDetected { region: res });
        });
    }

    pub fn cancel_qr_login(&mut self) {
        if let Some(flag) = self.account.qr_cancel.take() {
            flag.store(true, Ordering::Relaxed);
        }
        self.account.busy = false;
        self.account.qr_matrix = None;
        self.account.status_msg = Some("Login cancelled.".into());
    }

    pub fn spawn_qr_login(&mut self, sid: String, open_browser: bool) {
        if let Some(prev) = self.account.qr_cancel.take() {
            prev.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.account.qr_cancel = Some(cancel.clone());
        self.account.busy = true;
        self.account.qr_matrix = None;
        self.account.status_msg = Some("Initializing Xiaomi login session...".into());

        let sink = self.event_sink();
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
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                sink.send(AppEvent::QrReady {
                    login_url: qr.login_url.clone(),
                    tips: qr.qr_tips.clone(),
                });
                if open_browser {
                    open_url(&qr.login_url);
                }

                // Race long-poll against cancellation check
                let token = tokio::select! {
                    r = client.poll_qr_login(&qr) => r.map_err(|e| e.to_string())?,
                    _ = async {
                        while !cancel.load(Ordering::Relaxed) {
                            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        }
                    } => return Err("Cancelled".into()),
                };

                store.save(&sid, &token).map_err(|e| e.to_string())?;
                Ok::<PassToken, String>(token)
            }
            .await;

            if !cancel.load(Ordering::Relaxed) {
                sink.send(AppEvent::AuthFinished { sid, result: res });
            }
        });
    }

    pub fn spawn_credential_login(&mut self, sid: String, user: String, pwd: String) {
        self.account.busy = true;
        self.account.captcha_texture = None;
        self.account.status_msg = Some("Signing in...".into());
        let sink = self.event_sink();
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
                Ok::<_, String>(out)
            }
            .await;
            sink.send(AppEvent::AuthStepOutcome { sid, step });
        });
    }

    pub fn spawn_refresh_captcha(&mut self) {
        self.account.busy = true;
        let sink = self.event_sink();
        let holder = self.auth_client.clone();
        self.rt.spawn(async move {
            let guard = holder.lock().await;
            let res = match guard.as_ref() {
                Some(c) => c.refresh_captcha_image().await.map_err(|e| e.to_string()),
                None => Err("Auth session expired; sign in again.".into()),
            };
            sink.send(AppEvent::CaptchaRefreshed(res));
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
        let sink = self.event_sink();
        let holder = self.auth_client.clone();
        self.rt.spawn(async move {
            let mut guard = holder.lock().await;
            let Some(client) = guard.as_mut() else {
                sink.send(AppEvent::AuthStepOutcome {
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
                    sink.send(AppEvent::TwoFactorSent {
                        option: o,
                        result: res,
                    });
                }
            } else {
                let step = client
                    .submit_login_captcha(&code)
                    .await
                    .map_err(|e| e.to_string());
                sink.send(AppEvent::AuthStepOutcome { sid, step });
            }
        });
    }

    pub fn spawn_send_2fa(&mut self, option: TwoFactorOption) {
        self.account.busy = true;
        let sink = self.event_sink();
        let holder = self.auth_client.clone();
        self.rt.spawn(async move {
            let mut guard = holder.lock().await;
            let Some(client) = guard.as_mut() else {
                sink.send(AppEvent::TwoFactorSent {
                    option,
                    result: Err("Auth session expired.".into()),
                });
                return;
            };
            let q = client
                .check_2fa_quota(option)
                .await
                .map_err(|e| e.to_string());
            sink.send(AppEvent::TwoFactorQuota { quota: q });
            let res = client
                .send_2fa_code(option, None)
                .await
                .map_err(|e| e.to_string());
            sink.send(AppEvent::TwoFactorSent {
                option,
                result: res,
            });
        });
    }

    pub fn spawn_verify_2fa(&mut self, option: TwoFactorOption, code: String) {
        self.account.busy = true;
        let sid = self.account.selected_sid.clone();
        let sink = self.event_sink();
        let holder = self.auth_client.clone();
        self.rt.spawn(async move {
            let mut guard = holder.lock().await;
            let Some(client) = guard.as_mut() else {
                sink.send(AppEvent::AuthStepOutcome {
                    sid,
                    step: Err("Auth session expired.".into()),
                });
                return;
            };
            let step = client
                .verify_2fa_code(option, &code)
                .await
                .map_err(|e| e.to_string());
            sink.send(AppEvent::AuthStepOutcome { sid, step });
        });
    }

    // -------------------------------------------------------------------------
    // Unlock tasks
    // -------------------------------------------------------------------------
    pub fn spawn_unlock_check(&mut self) {
        self.unlock.busy = true;
        self.unlock.notice = None;
        self.unlock.result = None;
        self.unlock.error_msg = None;
        self.unlock.status = "Connecting to Fastboot device...".into();
        let zone = self.account.selected_zone.clone();
        let store = self.session_store.clone();
        let sink = self.event_sink();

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
                sink.send(AppEvent::UnlockStatus("Reading Fastboot product...".into()));
                let fb = FastbootClient::open(None).map_err(|e| e.to_string())?;
                let product = fb.get_product().await.map_err(|e| e.to_string())?;
                sink.send(AppEvent::UnlockStatus(format!(
                    "Checking unlock notice for {product}..."
                )));
                fetch_clear_notice(domain, &product, &service)
                    .await
                    .map_err(|e| e.to_string())
            }
            .await;
            sink.send(AppEvent::UnlockNotice(res));
        });
    }

    pub fn spawn_unlock_execute(&mut self, product: String) {
        self.unlock.busy = true;
        self.unlock.error_msg = None;
        self.unlock.status = "Starting bootloader unlock...".into();
        let zone = self.account.selected_zone.clone();
        let store = self.session_store.clone();
        let sink = self.event_sink();

        self.rt.spawn(async move {
            set_wake_lock(true);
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
                let sink_inner = sink.clone();
                run_full_unlock(domain, &service, &fb, &product, move |stage| {
                    let msg = match stage {
                        UnlockStage::ReadingDeviceToken => "Reading device token...",
                        UnlockStage::RequestingEncryptData => {
                            "Requesting encryptData from Xiaomi..."
                        }
                        UnlockStage::StagingAndUnlocking => {
                            "Staging token & running `oem unlock`..."
                        }
                        UnlockStage::Completed(_) => "Unlock complete!",
                        _ => "Working...",
                    };
                    sink_inner.send(AppEvent::UnlockStatus(msg.into()));
                })
                .await
                .map_err(|e| e.to_string())
            }
            .await;
            set_wake_lock(false);
            sink.send(AppEvent::UnlockComplete(res));
        });
    }

    // -------------------------------------------------------------------------
    // Community tasks (shared loader eliminates 4x duplication)
    // -------------------------------------------------------------------------
    pub fn spawn_community_check(&mut self) {
        self.community.busy = true;
        let store = self.session_store.clone();
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                load_community_client(&store)
                    .await?
                    .fetch_state()
                    .await
                    .map_err(|e| e.to_string())
            }
            .await;
            sink.send(AppEvent::CommunityState(res));
        });
    }

    pub fn spawn_community_info(&mut self) {
        self.community.busy = true;
        let store = self.session_store.clone();
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                let val = load_community_client(&store)
                    .await?
                    .fetch_info()
                    .await
                    .map_err(|e| e.to_string())?;
                Ok::<String, String>(serde_json::to_string_pretty(&val).unwrap_or_default())
            }
            .await;
            sink.send(AppEvent::CommunityInfo(res));
        });
    }

    pub fn spawn_community_apply_now(&mut self) {
        self.community.busy = true;
        let store = self.session_store.clone();
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                load_community_client(&store)
                    .await?
                    .apply()
                    .await
                    .map_err(|e| e.to_string())
            }
            .await;
            sink.send(AppEvent::CommunityApply(res));
        });
    }

    pub fn spawn_community_scheduler(&mut self, delay_ms: i64, repeat_daily: bool) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.community.cancel_flag = cancel.clone();
        self.community.scheduler_running = true;
        self.community.warmed_up = false;
        self.community.status_line = "Starting auto-apply scheduler...".into();

        let store = self.session_store.clone();
        let sink = self.event_sink();
        self.rt.spawn(async move {
            set_wake_lock(true);
            let res = async {
                let client = load_community_client(&store).await?;
                let sink_ev = sink.clone();
                run_auto_apply(client, delay_ms, repeat_daily, cancel, move |ev| {
                    sink_ev.send(AppEvent::CommunitySched(ev));
                })
                .await
                .map_err(|e| e.to_string())
            }
            .await;
            set_wake_lock(false);
            sink.send(AppEvent::CommunitySchedDone(res));
        });
    }

    // -------------------------------------------------------------------------
    // Flash tasks (non-blocking scan, cancellable extraction, live byte progress)
    // -------------------------------------------------------------------------
    pub fn spawn_scan_roms(&mut self) {
        self.flash.scanning = true;
        let dir = PathBuf::from(&self.flash.scan_dir);
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let roms = tokio::task::spawn_blocking(move || find_roms(&dir))
                .await
                .unwrap_or_default();
            sink.send(AppEvent::FlashScanDone(roms));
        });
    }

    pub fn spawn_extract_rom(&mut self, archive: PathBuf) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.flash.cancel_flag = cancel.clone();
        self.flash.busy = true;
        self.flash.progress = 0.0;
        self.flash.transfer_detail.clear();
        self.flash.status = format!("Extracting {}...", archive.display());
        let sink = self.event_sink();
        self.rt.spawn(async move {
            set_wake_lock(true);
            let sink_prog = sink.clone();
            let res = tokio::task::spawn_blocking(move || {
                extract_rom_tgz_cancellable(&archive, Some(&cancel), |done, total, name| {
                    sink_prog.send(AppEvent::FlashExtractProgress {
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
            set_wake_lock(false);
            sink.send(AppEvent::FlashExtracted(res));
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
        self.flash.transfer_detail.clear();
        self.flash.log_lines.clear();
        self.flash.status = "Connecting to Fastboot device...".into();
        let sink = self.event_sink();
        self.rt.spawn(async move {
            set_wake_lock(true);
            let res = async {
                let fb = FastbootClient::open(None).map_err(|e| e.to_string())?;
                let sink_ev = sink.clone();
                execute_flash_script(&fb, &steps, cancel, move |ev| {
                    sink_ev.send(AppEvent::FlashExec(ev));
                })
                .await
                .map_err(|e| e.to_string())
            }
            .await;
            set_wake_lock(false);
            sink.send(AppEvent::FlashDone(res));
        });
    }

    // -------------------------------------------------------------------------
    // Fastboot Toolkit tasks
    // -------------------------------------------------------------------------
    pub fn spawn_fastboot_read_info(&mut self) {
        self.fastboot.busy = true;
        self.fastboot.status = "Reading Fastboot variables...".into();
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                let fb = FastbootClient::open(None).map_err(|e| e.to_string())?;
                Ok::<_, String>(fb.read_device_info().await)
            }
            .await;
            sink.send(AppEvent::FastbootInfo(res));
        });
    }

    pub fn spawn_fastboot_simple(&mut self, cmd: &'static str) {
        self.fastboot.busy = true;
        self.fastboot.status = format!("Sending fastboot {cmd}...");
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                let fb = FastbootClient::open(None).map_err(|e| e.to_string())?;
                let out = match cmd {
                    "reboot" => fb.reboot().await,
                    "reboot-bootloader" => fb.reboot_bootloader().await,
                    "reboot-fastboot" => fb.reboot_fastboot().await,
                    "continue" => fb.continue_boot().await,
                    _ => fb.command(cmd).await,
                }
                .map_err(|e| e.to_string())?;
                Ok::<String, String>(format!("$ fastboot {cmd} -> OKAY {}", out.combined_text()))
            }
            .await;
            sink.send(AppEvent::FastbootCmdDone(res));
        });
    }

    pub fn spawn_fastboot_set_active(&mut self, slot: String) {
        self.fastboot.busy = true;
        self.fastboot.status = format!("Switching active slot to {slot}...");
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                let fb = FastbootClient::open(None).map_err(|e| e.to_string())?;
                let out = fb.set_active(&slot).await.map_err(|e| e.to_string())?;
                Ok::<String, String>(format!(
                    "$ fastboot set_active {slot} -> OKAY {}",
                    out.combined_text()
                ))
            }
            .await;
            sink.send(AppEvent::FastbootCmdDone(res));
        });
    }

    pub fn spawn_fastboot_flash_partition(&mut self, partition: String, path: PathBuf) {
        self.fastboot.busy = true;
        self.fastboot.progress = 0.0;
        self.fastboot.status = format!("Flashing {partition}...");
        let sink = self.event_sink();
        self.rt.spawn(async move {
            set_wake_lock(true);
            let res = async {
                let fb = FastbootClient::open(None).map_err(|e| e.to_string())?;
                let sink_p = sink.clone();
                fb.flash_partition(&partition, &path, move |sent, total| {
                    sink_p.send(AppEvent::FastbootProgress { sent, total });
                })
                .await
                .map_err(|e| e.to_string())?;
                Ok::<String, String>(format!(
                    "$ fastboot flash {partition} {} -> OKAY",
                    path.display()
                ))
            }
            .await;
            set_wake_lock(false);
            sink.send(AppEvent::FastbootCmdDone(res));
        });
    }

    pub fn spawn_fastboot_erase(&mut self, partition: String) {
        self.fastboot.busy = true;
        self.fastboot.status = format!("Erasing {partition}...");
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                let fb = FastbootClient::open(None).map_err(|e| e.to_string())?;
                let out = fb.erase(&partition).await.map_err(|e| e.to_string())?;
                Ok::<String, String>(format!(
                    "$ fastboot erase {partition} -> OKAY {}",
                    out.combined_text()
                ))
            }
            .await;
            sink.send(AppEvent::FastbootCmdDone(res));
        });
    }

    pub fn spawn_fastboot_getvar(&mut self, var: String) {
        self.fastboot.busy = true;
        self.fastboot.status = format!("Querying getvar:{var}...");
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                let fb = FastbootClient::open(None).map_err(|e| e.to_string())?;
                let resp = fb
                    .command(&format!("getvar:{var}"))
                    .await
                    .map_err(|e| e.to_string())?;
                let mut lines = Vec::new();
                lines.push(format!("$ fastboot getvar {var}"));
                for info in resp.info_lines {
                    lines.push(format!("  {info}"));
                }
                if !resp.okay.trim().is_empty() {
                    lines.push(format!("  {var}: {}", resp.okay.trim()));
                }
                Ok::<String, String>(lines.join("\n"))
            }
            .await;
            sink.send(AppEvent::FastbootCmdDone(res));
        });
    }

    pub fn spawn_fastboot_oem(&mut self, cmd: String) {
        self.fastboot.busy = true;
        self.fastboot.status = format!("Running oem {cmd}...");
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                let fb = FastbootClient::open(None).map_err(|e| e.to_string())?;
                let resp = fb.oem(&cmd).await.map_err(|e| e.to_string())?;
                Ok::<String, String>(format!("$ fastboot oem {cmd} -> {}", resp.combined_text()))
            }
            .await;
            sink.send(AppEvent::FastbootCmdDone(res));
        });
    }

    // -------------------------------------------------------------------------
    // Assistant tasks
    // -------------------------------------------------------------------------
    pub fn spawn_assistant_read_info(&mut self) {
        self.assistant.busy = true;
        self.assistant.status = "Reading device info...".into();
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                let mut client = MiAssistantClient::connect(None)
                    .await
                    .map_err(|e| e.to_string())?;
                client.read_device_info().await.map_err(|e| e.to_string())
            }
            .await;
            sink.send(AppEvent::AssistantInfo(res));
        });
    }

    pub fn spawn_assistant_check_roms(&mut self) {
        self.assistant.busy = true;
        self.assistant.status = "Checking official flashable ROMs...".into();
        let sink = self.event_sink();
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
            sink.send(AppEvent::AssistantRoms(res));
        });
    }

    pub fn spawn_assistant_sideload(&mut self, zip_path: PathBuf) {
        self.assistant.busy = true;
        self.assistant.sideload_pct = 0;
        self.assistant.sideload_phase = 0;
        self.assistant.sideload_msg = "Starting...".into();
        let sink = self.event_sink();
        self.rt.spawn(async move {
            set_wake_lock(true);
            let res = async {
                let mut client = MiAssistantClient::connect(None)
                    .await
                    .map_err(|e| e.to_string())?;
                let info = client.read_device_info().await.map_err(|e| e.to_string())?;
                let sink_p = sink.clone();
                flash_official_recovery_rom(&mut client, &info.fields, &zip_path, move |p| {
                    sink_p.send(AppEvent::AssistantSideloadProg(p));
                })
                .await
                .map_err(|e| e.to_string())
            }
            .await;
            set_wake_lock(false);
            sink.send(AppEvent::AssistantActionDone(res));
        });
    }

    pub fn spawn_assistant_action(&mut self, action: AssistantAction) {
        self.assistant.busy = true;
        self.assistant.status = format!("Running {}...", action.label());
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                let mut client = MiAssistantClient::connect(None)
                    .await
                    .map_err(|e| e.to_string())?;
                client.run_action(action).await.map_err(|e| e.to_string())
            }
            .await;
            sink.send(AppEvent::AssistantActionDone(res));
        });
    }

    pub fn spawn_assistant_format_frp(&mut self, signed_token: String) {
        self.assistant.busy = true;
        let sink = self.event_sink();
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
            sink.send(AppEvent::AssistantActionDone(res));
        });
    }

    pub fn spawn_assistant_ls(&mut self, dir: String) {
        self.assistant.busy = true;
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                let mut client = MiAssistantClient::connect(None)
                    .await
                    .map_err(|e| e.to_string())?;
                client.sync_list_v2(&dir).await.map_err(|e| e.to_string())
            }
            .await;
            sink.send(AppEvent::AssistantLs(res));
        });
    }

    pub fn spawn_assistant_pull(&mut self, remote: String, local: PathBuf) {
        self.assistant.busy = true;
        self.assistant.pull_bytes_done = 0;
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = async {
                let mut client = MiAssistantClient::connect(None)
                    .await
                    .map_err(|e| e.to_string())?;
                let sink_p = sink.clone();
                let bytes = client
                    .sync_pull_v2(&remote, &local, move |n| {
                        sink_p.send(AppEvent::AssistantPullProg(n));
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                Ok::<String, String>(format!(
                    "Pulled {} to {}",
                    format_bytes(bytes),
                    local.display()
                ))
            }
            .await;
            sink.send(AppEvent::AssistantActionDone(res));
        });
    }

    // -------------------------------------------------------------------------
    // FCE tasks (batch + cancellation + checksums)
    // -------------------------------------------------------------------------
    pub fn spawn_fce_inspect(&mut self, url: String) {
        self.fce.busy = true;
        self.fce.progress = 0.0;
        self.fce.selected_items.clear();
        self.fce.status = "Inspecting remote firmware archive...".into();
        let sink = self.event_sink();
        self.rt.spawn(async move {
            let res = inspect_remote_archive(&url)
                .await
                .map_err(|e| e.to_string());
            sink.send(AppEvent::FceInspect(res));
        });
    }

    pub fn spawn_fce_extract_batch(
        &mut self,
        url: String,
        filenames: Vec<String>,
        out_dir: PathBuf,
        concurrency: usize,
    ) {
        if filenames.is_empty() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.fce.cancel_flag = cancel.clone();
        self.fce.busy = true;
        self.fce.progress = 0.0;
        self.fce.status = format!("Extracting {} item(s)...", filenames.len());
        let sink = self.event_sink();
        self.rt.spawn(async move {
            set_wake_lock(true);
            let total_items = filenames.len();
            let res = async {
                let mut extracted = Vec::with_capacity(total_items);
                for (idx, filename) in filenames.into_iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("Operation cancelled".into());
                    }
                    let sink_p = sink.clone();
                    let name_clone = filename.clone();
                    let path = extract_remote_item_cancellable(
                        &url,
                        &filename,
                        &out_dir,
                        concurrency,
                        Some(cancel.clone()),
                        move |a, b| {
                            sink_p.send(AppEvent::FceProgress {
                                item: name_clone.clone(),
                                done: a,
                                total: b,
                                batch_idx: idx,
                                batch_total: total_items,
                            });
                        },
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                    let md5 = compute_file_hashes_async(&path, |_, _| {})
                        .await
                        .map(|h| h.md5)
                        .unwrap_or_else(|_| "n/a".into());
                    extracted.push((path, md5));
                }
                Ok::<Vec<(PathBuf, String)>, String>(extracted)
            }
            .await;
            set_wake_lock(false);
            sink.send(AppEvent::FceExtractDone(res));
        });
    }
}
