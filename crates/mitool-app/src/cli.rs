use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use mitool_core::assistant::{
    check_flashable_roms, flash_official_recovery_rom, AssistantAction, MiAssistantClient,
};
use mitool_core::auth::{
    get_region, get_service, region_to_zone, zone_to_unlock_domain, AuthClient, SessionStore,
    SID_COMMUNITY, SID_UNLOCK,
};
use mitool_core::community::{
    run_auto_apply, CommunityClient, SchedulerEvent,
};
use mitool_core::fce::{extract_remote_item, inspect_remote_archive};
use mitool_core::flash::{
    available_flash_scripts, execute_flash_script, extract_rom_tgz, find_roms, parse_flash_script,
    FlashEvent,
};
use mitool_core::system::{format_bytes, platform_diagnostics, UDEV_RULES_CONTENT, UDEV_RULES_PATH};
use mitool_core::unlock::{all_unlock_codes, fetch_clear_notice, run_full_unlock};
use mitool_core::usb::{enumerate_usb_devices, FastbootClient};

#[derive(Parser, Debug)]
#[command(
    name = "mitool",
    version,
    about = "Unified Xiaomi toolkit in Rust: MiTool + MiUnlockTool + MiCommunityTool + MiFlash + MiAssistant + FCE"
)]
pub struct Cli {
    /// Launch interactive CLI instead of GUI when no subcommand is given
    #[arg(long)]
    pub cli: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Inspect connected USB devices and platform diagnostics
    Devices,
    /// Manage Xiaomi account sessions (MiGate)
    Account {
        #[command(subcommand)]
        action: AccountCmd,
    },
    /// Unlock Xiaomi bootloader (MiUnlockTool)
    Unlock {
        /// Optional manual dataCenterZone (Singapore, China, India, Russia, Europe)
        #[arg(long)]
        zone: Option<String>,
        /// Skip interactive clear-data confirmation prompt
        #[arg(long)]
        yes: bool,
        /// Show error code reference table instead of unlocking
        #[arg(long)]
        codes: bool,
    },
    /// Mi Community unlock permission check & midnight auto-apply (MiCommunityTool)
    Apply {
        /// Check current status only (do not apply)
        #[arg(long)]
        status_only: bool,
        /// Send a single apply request immediately
        #[arg(long)]
        now: bool,
        /// Delay in milliseconds before 00:00:00 GMT+8 for auto-apply
        #[arg(long, default_value_t = 500)]
        delay_ms: i64,
        /// Keep retrying daily until approved
        #[arg(long)]
        repeat: bool,
    },
    /// Flash Fastboot ROM (.tgz or extracted directory) (MiFlash)
    Flash {
        /// Path to ROM .tgz archive or extracted folder (defaults to scanning current dir)
        path: Option<PathBuf>,
        /// Flash script stem (flash_all, flash_all_lock, flash_all_except_data_storage, flash_all_except_storage)
        #[arg(long, default_value = "flash_all")]
        script: String,
    },
    /// Pure-Rust Fastboot device toolkit (info, getvar, flash-part, erase, set-active, oem, reboot)
    Fastboot {
        #[command(subcommand)]
        action: FastbootCmd,
    },
    /// Xiaomi Mi Assistant recovery mode operations (MiAssistantTool)
    Assistant {
        #[command(subcommand)]
        action: AssistantCmd,
    },
    /// Extract files/partitions from remote firmware ZIPs without full download (fcetool)
    Fce {
        #[command(subcommand)]
        action: FceCmd,
    },
    /// Print Linux udev rules for Xiaomi/Qualcomm/Google USB access
    UdevRules,
}

#[derive(Subcommand, Debug)]
pub enum FastbootCmd {
    /// Read common bootloader variables (product, serial, unlocked, anti, slot, max-download-size)
    Info,
    /// Query a single Fastboot variable
    Getvar { name: String },
    /// Flash a single partition image (.img)
    FlashPart { partition: String, image: PathBuf },
    /// Erase a partition
    Erase { partition: String },
    /// Switch active A/B slot (a or b)
    SetActive { slot: String },
    /// Run a Fastboot OEM command
    Oem { args: Vec<String> },
    /// Reboot into Android system
    Reboot,
    /// Reboot back into bootloader
    RebootBootloader,
    /// Reboot into userspace fastbootd
    RebootFastboot,
    /// Continue booting without resetting
    ContinueBoot,
}

#[derive(Subcommand, Debug)]
pub enum AccountCmd {
    /// List saved account sessions
    List,
    /// Log out (delete saved session)
    Logout {
        #[arg(default_value = SID_UNLOCK)]
        sid: String,
    },
    /// Start a browser/QR long-polling login and save session
    LoginQr {
        #[arg(default_value = SID_UNLOCK)]
        sid: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum AssistantCmd {
    /// Read device info in Mi Assistant mode
    Info,
    /// Check official recovery ROMs flashable on this device
    CheckRoms,
    /// Validate and sideload an official recovery ROM .zip
    Sideload { zip_path: PathBuf },
    /// List remote directory using Sync v2 LIS2
    Ls {
        #[arg(default_value = "/cache/")]
        path: String,
    },
    /// Pull remote file using Sync v2 RCV2
    Pull {
        remote: String,
        #[arg(default_value = ".")]
        local: PathBuf,
    },
    /// Format FRP with signedMiToken
    FormatFrp { signed_token: String },
    /// Run a recovery action (format-data, format-cache, format-storage, reboot, reboot-recovery, reboot-fastboot, reboot-bootloader, shutdown, getminidump, wipe-efs)
    Action { name: String },
}

#[derive(Subcommand, Debug)]
pub enum FceCmd {
    /// List all files and payload.bin partitions inside a remote firmware ZIP
    List { url: String },
    /// Extract a specific file or payload.bin partition (e.g. boot.img)
    Extract {
        url: String,
        filename: String,
        #[arg(default_value = ".")]
        out_dir: PathBuf,
        #[arg(long, default_value_t = 12)]
        concurrency: usize,
    },
}

pub fn run_cli(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async move {
        let Some(cmd) = cli.command else {
            // `--cli` with no subcommand prints quick summary & help
            println!("MiTool-RS CLI v{}", env!("CARGO_PKG_VERSION"));
            println!("Run `mitool --help` to see all subcommands, or `mitool` without flags for GUI.");
            return Ok(());
        };

        match cmd {
            Commands::Devices => {
                let diag = platform_diagnostics();
                println!("Platform: {} ({})", diag.os, diag.arch);
                for note in diag.notes {
                    println!("  Note: {note}");
                }
                let devs = enumerate_usb_devices()?;
                if devs.is_empty() {
                    println!("No Fastboot or Mi Assistant USB devices detected.");
                } else {
                    println!("\nConnected devices ({}):", devs.len());
                    for d in devs {
                        println!(
                            "  [{}] {}  serial={}",
                            d.kind,
                            d.display_name(),
                            d.serial_number.as_deref().unwrap_or("-")
                        );
                    }
                }
            }
            Commands::UdevRules => {
                println!("# Save to {UDEV_RULES_PATH}");
                print!("{UDEV_RULES_CONTENT}");
            }
            Commands::Account { action } => match action {
                AccountCmd::List => {
                    let store = SessionStore::default_store();
                    let list = store.list_all();
                    if list.is_empty() {
                        println!("No saved Xiaomi sessions found.");
                    } else {
                        for (sid, tok) in list {
                            println!("  {sid}: userId={} deviceId={}", tok.user_id, tok.device_id);
                        }
                    }
                }
                AccountCmd::Logout { sid } => {
                    let removed = SessionStore::default_store().delete(&sid)?;
                    println!(
                        "{}",
                        if removed {
                            format!("Logged out of {sid}.")
                        } else {
                            format!("No session found for {sid}.")
                        }
                    );
                }
                AccountCmd::LoginQr { sid } => {
                    let mut client = AuthClient::new()?;
                    let init = client.init_service_login(&sid, sid == SID_UNLOCK).await?;
                    let qr = client.start_qr_login(&init).await?;
                    println!("{}", qr.qr_tips);
                    println!("Login URL: {}", qr.login_url);
                    crate::platform::open_url(&qr.login_url);
                    println!("Waiting for login completion...");
                    let token = client.poll_qr_login(&qr).await?;
                    SessionStore::default_store().save(&sid, &token)?;
                    println!("Login successful! userId={}", token.user_id);
                }
            },
            Commands::Unlock { zone, yes, codes } => {
                if codes {
                    for c in all_unlock_codes() {
                        println!("[{}] {}\n  Cause: {}\n  Solution: {}\n", c.code, c.title, c.cause, c.solution);
                    }
                    return Ok(());
                }
                let store = SessionStore::default_store();
                let pass = store
                    .load(SID_UNLOCK)?
                    .ok_or("Not logged in for unlockApi. Run `mitool account login-qr unlockApi` first.")?;
                let service = get_service(&pass, SID_UNLOCK, true).await?;
                let selected_zone = match zone {
                    Some(z) => z,
                    None => {
                        let region = get_region(&pass).await.unwrap_or_else(|_| "US".into());
                        println!("Account region: {region}");
                        region_to_zone(&region).to_string()
                    }
                };
                let domain = zone_to_unlock_domain(&selected_zone)
                    .ok_or_else(|| format!("Invalid zone: {selected_zone}"))?;
                println!("Using zone: {selected_zone} ({domain})");

                let fastboot = FastbootClient::open(None)?;
                let product = fastboot.get_product().await?;
                println!("Connected Fastboot device product: {product}");

                let notice = fetch_clear_notice(domain, &product, &service).await?;
                println!("Notice: {}", notice.notice);
                println!(
                    "{}",
                    if notice.will_erase_data {
                        "WARNING: Unlocking will ERASE all user data!"
                    } else {
                        "Unlocking this device will NOT erase user data."
                    }
                );
                if !yes {
                    println!("Press Enter to continue unlocking, or Ctrl+C to cancel...");
                    let mut buf = String::new();
                    std::io::stdin().read_line(&mut buf)?;
                }

                let res = run_full_unlock(domain, &service, &fastboot, &product, |stage| {
                    println!("Stage: {stage:?}");
                })
                .await?;
                println!("Unlock successful! Output: {}", res.fastboot_output);
            }
            Commands::Apply {
                status_only,
                now,
                delay_ms,
                repeat,
            } => {
                let store = SessionStore::default_store();
                let pass = store
                    .load(SID_COMMUNITY)?
                    .ok_or("Not logged in for 18n_bbs_global. Run `mitool account login-qr 18n_bbs_global` first.")?;
                let service = get_service(&pass, SID_COMMUNITY, false).await?;
                let client = CommunityClient::new(&service, None).await?;
                println!("Mi Community app version: {}", client.version.name());

                if status_only {
                    let st = client.fetch_state().await?;
                    println!("[code={}] {}", st.code, st.message);
                    return Ok(());
                }
                if now {
                    let outcome = client.apply().await?;
                    println!("[code={}] {}", outcome.code, outcome.message);
                    return Ok(());
                }

                let cancel = Arc::new(AtomicBool::new(false));
                run_auto_apply(client, delay_ms, repeat, cancel, |ev| match ev {
                    SchedulerEvent::Status(s) => println!("[STATUS] {s}"),
                    SchedulerEvent::StateChecked(st) => println!("[STATE] {}", st.message),
                    SchedulerEvent::NtpSynced {
                        beijing_time,
                        target_time,
                        server,
                        rtt_ms,
                    } => println!(
                        "[NTP] {server} (rtt={rtt_ms}ms) | Beijing={} | Target={}",
                        beijing_time.format("%H:%M:%S%.3f"),
                        target_time.format("%Y-%m-%d %H:%M:%S%.3f")
                    ),
                    SchedulerEvent::Countdown {
                        remaining_ms,
                        warmed_up,
                        ..
                    } => {
                        if remaining_ms % 5000 < 250 || remaining_ms < 5000 {
                            println!(
                                "[WAIT] {:.2}s remaining{}",
                                remaining_ms as f64 / 1000.0,
                                if warmed_up { " (warmed)" } else { "" }
                            );
                        }
                    }
                    SchedulerEvent::WarmupSent => println!("[WARMUP] Sent pre-flight state ping"),
                    SchedulerEvent::Sending { send_time } => {
                        println!("[SEND] Fired at {}", send_time.format("%H:%M:%S%.6f"))
                    }
                    SchedulerEvent::Result(r) => println!("[RESULT code={}] {}", r.code, r.message),
                    SchedulerEvent::Stopped => println!("[STOPPED]"),
                })
                .await?;
            }
            Commands::Flash { path, script } => {
                let target = match path {
                    Some(p) => p,
                    None => {
                        let roms = find_roms(std::path::Path::new("."));
                        roms.into_iter()
                            .next()
                            .ok_or("No ROM found in current directory. Pass a path explicitly.")?
                            .path
                    }
                };
                let rom_dir = if target.is_file() {
                    println!("Extracting {}...", target.display());
                    extract_rom_tgz(&target, |done, total, name| {
                        let pct = (done * 100) / total.max(1);
                        print!("\rExtracting: {pct}% ({name})          ");
                    })?
                } else {
                    target
                };
                println!("\nUsing ROM folder: {}", rom_dir.display());
                let scripts = available_flash_scripts(&rom_dir);
                let chosen = scripts
                    .iter()
                    .find(|s| s.stem == script)
                    .or_else(|| scripts.first())
                    .ok_or("No flash scripts found in ROM folder")?;
                println!("Script: {} ({})", chosen.stem, chosen.label);
                let steps = parse_flash_script(&chosen.path)?;
                println!("Parsed {} Fastboot steps.", steps.len());

                let fastboot = FastbootClient::open(None)?;
                let cancel = Arc::new(AtomicBool::new(false));
                execute_flash_script(&fastboot, &steps, cancel, |ev| match ev {
                    FlashEvent::StepStarted {
                        index,
                        total,
                        summary,
                    } => println!("[{}/{}] {summary}", index + 1, total),
                    FlashEvent::StepCompleted { message, .. } => println!("  OK: {message}"),
                    FlashEvent::StepProgress {
                        sent_bytes,
                        total_bytes,
                        ..
                    } => {
                        let pct = (sent_bytes * 100) / total_bytes.max(1);
                        print!("\r  Transferring: {pct}%");
                    }
                    FlashEvent::Log(l) => println!("  {l}"),
                    FlashEvent::Completed => println!("\nFlashing complete!"),
                })
                .await?;
            }
            Commands::Fastboot { action } => {
                let fastboot = FastbootClient::open(None)?;
                match action {
                    FastbootCmd::Info => {
                        let info = fastboot.read_device_info().await;
                        println!("Product:            {}", info.product);
                        println!("Serial:             {}", info.serialno);
                        println!("Unlocked:           {}", info.unlocked);
                        println!("Anti-Rollback:      {}", info.anti);
                        println!("Current Slot:       {}", info.current_slot);
                        println!("Slot Count:         {}", info.slot_count);
                        println!("Max Download Size:  {}", info.max_download_size);
                        println!("Secure Boot:        {}", info.secure);
                        println!("Bootloader Version: {}", info.version_bootloader);
                        println!("Battery Voltage:    {}", info.battery_voltage);
                    }
                    FastbootCmd::Getvar { name } => {
                        let resp = fastboot.command(&format!("getvar:{name}")).await?;
                        for l in resp.info_lines {
                            println!("{l}");
                        }
                        if !resp.okay.trim().is_empty() {
                            println!("{name}: {}", resp.okay.trim());
                        }
                    }
                    FastbootCmd::FlashPart { partition, image } => {
                        fastboot
                            .flash_partition(&partition, &image, |sent, tot| {
                                let pct = (sent * 100) / tot.max(1);
                                print!("\rFlashing {partition}: {pct}%");
                            })
                            .await?;
                        println!("\nFlashed {partition} successfully.");
                    }
                    FastbootCmd::Erase { partition } => {
                        let resp = fastboot.erase(&partition).await?;
                        println!("Erased {partition}: {}", resp.combined_text());
                    }
                    FastbootCmd::SetActive { slot } => {
                        let resp = fastboot.set_active(&slot).await?;
                        println!("Active slot set to {slot}: {}", resp.combined_text());
                    }
                    FastbootCmd::Oem { args } => {
                        let joined = args.join(" ");
                        let resp = fastboot.oem(&joined).await?;
                        println!("{}", resp.combined_text());
                    }
                    FastbootCmd::Reboot => {
                        let _ = fastboot.reboot().await;
                        println!("Reboot command sent.");
                    }
                    FastbootCmd::RebootBootloader => {
                        let _ = fastboot.reboot_bootloader().await;
                        println!("Reboot-bootloader command sent.");
                    }
                    FastbootCmd::RebootFastboot => {
                        let _ = fastboot.reboot_fastboot().await;
                        println!("Reboot-fastboot command sent.");
                    }
                    FastbootCmd::ContinueBoot => {
                        let _ = fastboot.continue_boot().await;
                        println!("Continue-boot command sent.");
                    }
                }
            }
            Commands::Assistant { action } => {
                let mut client = MiAssistantClient::connect(None).await?;
                match action {
                    AssistantCmd::Info => {
                        let info = client.read_device_info().await?;
                        println!("Model: {}", info.model);
                        println!("Banner device: {}", info.banner_device);
                        println!("Banner name: {}", info.banner_name);
                        for (k, v) in info.fields {
                            println!("  {k}: {v}");
                        }
                    }
                    AssistantCmd::CheckRoms => {
                        let info = client.read_device_info().await?;
                        let roms = check_flashable_roms(&info.fields).await?;
                        if roms.is_empty() {
                            println!("No flashable official ROMs returned for this device.");
                        } else {
                            for r in roms {
                                println!("  {} ({})\n    md5: {}\n    url: {}", r.version, r.filename, r.md5, r.download_url);
                            }
                        }
                    }
                    AssistantCmd::Sideload { zip_path } => {
                        let info = client.read_device_info().await?;
                        let msg = flash_official_recovery_rom(&mut client, &info.fields, &zip_path, |p| {
                            print!("\r[phase {}] {}% - {}        ", p.phase, p.percent, p.message);
                        })
                        .await?;
                        println!("\n{msg}");
                    }
                    AssistantCmd::Ls { path } => {
                        let entries = client.sync_list_v2(&path).await?;
                        for e in entries {
                            let kind = if e.is_dir() { "d" } else { "-" };
                            println!("{kind} {:>12}  {}", e.size, e.name);
                        }
                    }
                    AssistantCmd::Pull { remote, local } => {
                        let bytes = client.sync_pull_v2(&remote, &local, |n| {
                            print!("\rPulled {}", format_bytes(n));
                        }).await?;
                        println!("\nDone ({})", format_bytes(bytes));
                    }
                    AssistantCmd::FormatFrp { signed_token } => {
                        println!("{}", client.format_frp(&signed_token).await?);
                    }
                    AssistantCmd::Action { name } => {
                        let act = match name.as_str() {
                            "format-data" => AssistantAction::FormatData,
                            "format-cache" => AssistantAction::FormatCache,
                            "format-storage" => AssistantAction::FormatStorage,
                            "format-data-storage" => AssistantAction::FormatDataStorage,
                            "wipe-data-storage" => AssistantAction::WipeDataStorage,
                            "wipe-efs" => AssistantAction::WipeEfs,
                            "reboot" => AssistantAction::Reboot,
                            "reboot-recovery" => AssistantAction::RebootRecovery,
                            "reboot-fastboot" => AssistantAction::RebootFastboot,
                            "reboot-bootloader" => AssistantAction::RebootBootloader,
                            "shutdown" => AssistantAction::Shutdown,
                            "getminidump" => AssistantAction::GetMinidump,
                            other => return Err(format!("Unknown action: {other}").into()),
                        };
                        println!("{}", client.run_action(act).await?);
                    }
                }
            }
            Commands::Fce { action } => match action {
                FceCmd::List { url } => {
                    let info = inspect_remote_archive(&url).await?;
                    println!(
                        "Archive size: {} | Effective URL: {}",
                        format_bytes(info.archive_size),
                        info.effective_url
                    );
                    for item in info.items {
                        println!("  {:>12}  {}", format_bytes(item.size_bytes), item.display_path);
                    }
                }
                FceCmd::Extract {
                    url,
                    filename,
                    out_dir,
                    concurrency,
                } => {
                    let out = extract_remote_item(&url, &filename, &out_dir, concurrency, |a, b| {
                        let pct = (a * 100) / b.max(1);
                        print!("\rExtracting {filename}: {pct}% ({a}/{b})");
                    })
                    .await?;
                    println!("\nSaved to {}", out.display());
                }
            },
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })
}
