use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

use crate::assistant::adb_usb::MiAssistantClient;
use crate::assistant::ota::{
    compute_file_hashes_async, extract_validate, validate_decrypt, validate_request,
};
use crate::error::{MiError, Result};

pub const INFO_FIELDS: &[&str] = &[
    "sn",
    "region",
    "device",
    "branch",
    "version",
    "romzone",
    "language",
    "codebase",
    "carrier",
    "mitoken",
    "recoveryversion",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssistantDeviceInfo {
    pub model: String,
    pub banner_device: String,
    pub banner_name: String,
    pub fields: HashMap<String, String>,
}

impl AssistantDeviceInfo {
    pub fn get(&self, key: &str) -> &str {
        self.fields.get(key).map(String::as_str).unwrap_or("")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlashableRom {
    pub md5: String,
    pub version: String,
    pub filename: String,
    pub download_url: String,
    pub erase: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SideloadProgress {
    pub phase: u8,
    pub percent: u8,
    pub message: String,
}

/// All 18 actions exposed by `MiAssistantTool`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssistantAction {
    FormatData,
    FormatCache,
    FormatStorage,
    FormatDataStorage,
    WipeDataStorage,
    WipeEfs,
    Reboot,
    RebootRecovery,
    RebootFastboot,
    RebootBootloader,
    Shutdown,
    GetMinidump,
}

impl AssistantAction {
    pub fn label(&self) -> &'static str {
        match self {
            Self::FormatData => "Format Data",
            Self::FormatCache => "Format Cache",
            Self::FormatStorage => "Format Storage",
            Self::FormatDataStorage => "Format Data + Storage",
            Self::WipeDataStorage => "Wipe Data Storage",
            Self::WipeEfs => "Wipe EFS (IMEI/Network)",
            Self::Reboot => "Reboot",
            Self::RebootRecovery => "Reboot to Recovery",
            Self::RebootFastboot => "Reboot to Fastboot",
            Self::RebootBootloader => "Reboot to Bootloader",
            Self::Shutdown => "Shutdown",
            Self::GetMinidump => "Get Minidump",
        }
    }

    pub fn adb_command(&self) -> &'static str {
        match self {
            Self::FormatData => "format-data:",
            Self::FormatCache => "format-cache:",
            Self::FormatStorage => "format-storage:",
            Self::FormatDataStorage => "format-data-storage:",
            Self::WipeDataStorage => "wipe-data-storage:",
            Self::WipeEfs => "wipe-efs:",
            Self::Reboot => "reboot:",
            Self::RebootRecovery => "reboot:recovery",
            Self::RebootFastboot => "reboot:fastboot",
            Self::RebootBootloader => "reboot:bootloader",
            Self::Shutdown => "shutdown:",
            Self::GetMinidump => "getminidump:",
        }
    }

    pub fn warning(&self) -> Option<&'static str> {
        match self {
            Self::FormatData => Some("This will erase ALL user data on the device."),
            Self::FormatStorage => Some("This will erase internal storage (photos, files)."),
            Self::FormatDataStorage | Self::WipeDataStorage => {
                Some("This will erase ALL user data AND internal storage.")
            }
            Self::WipeEfs => {
                Some("DANGER: Wiping EFS will permanently break cellular network and delete your IMEI!")
            }
            _ => None,
        }
    }

    pub fn is_power_transition(&self) -> bool {
        matches!(
            self,
            Self::Reboot
                | Self::RebootRecovery
                | Self::RebootFastboot
                | Self::RebootBootloader
                | Self::Shutdown
        )
    }

    pub fn all() -> &'static [AssistantAction] {
        &[
            Self::FormatData,
            Self::FormatCache,
            Self::FormatStorage,
            Self::FormatDataStorage,
            Self::WipeDataStorage,
            Self::WipeEfs,
            Self::Reboot,
            Self::RebootRecovery,
            Self::RebootFastboot,
            Self::RebootBootloader,
            Self::Shutdown,
            Self::GetMinidump,
        ]
    }
}

impl MiAssistantClient {
    /// Query all 11 device info fields plus the sideload banner properties.
    pub async fn read_device_info(&mut self) -> Result<AssistantDeviceInfo> {
        let mut fields = HashMap::new();
        for &key in INFO_FIELDS {
            let val = self.adb_cmd(&format!("get{key}:")).await.unwrap_or_default();
            fields.insert(key.to_string(), val);
        }
        Ok(AssistantDeviceInfo {
            model: self
                .banner
                .get("ro.product.model")
                .cloned()
                .unwrap_or_else(|| "unknown".into()),
            banner_device: self
                .banner
                .get("ro.product.device")
                .cloned()
                .unwrap_or_else(|| "unknown".into()),
            banner_name: self
                .banner
                .get("ro.product.name")
                .cloned()
                .unwrap_or_else(|| "unknown".into()),
            fields,
        })
    }

    pub async fn run_action(&mut self, action: AssistantAction) -> Result<String> {
        let cmd = action.adb_command();
        match self.adb_cmd(cmd).await {
            Ok(out) => Ok(out),
            Err(MiError::Timeout(_)) | Err(MiError::DeviceDisconnected)
                if action.is_power_transition() =>
            {
                Ok(format!("Command sent: {cmd} (connection closed as expected)"))
            }
            Err(e) => Err(e),
        }
    }

    pub async fn format_frp(&mut self, signed_mi_token: &str) -> Result<String> {
        self.adb_cmd(&format!("format-frp:{}", signed_mi_token.trim()))
            .await
    }
}

/// Discover official recovery ROMs that Xiaomi's server allows flashing on this device.
pub async fn check_flashable_roms(info: &HashMap<String, String>) -> Result<Vec<FlashableRom>> {
    let base_resp = validate_request(info, "").await?;
    let candidates = extract_validate(&base_resp);
    let mut valid = Vec::new();

    for entry in candidates {
        let resp = validate_request(info, &entry.md5).await?;
        let pkg = resp.get("PkgRom").unwrap_or(&serde_json::Value::Null);
        if pkg.get("Validate").is_some() {
            let version = pkg
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let filename = pkg
                .get("filename")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let md5 = pkg
                .get("md5")
                .and_then(|v| v.as_str())
                .unwrap_or(&entry.md5)
                .to_string();
            let erase = pkg.get("Erase").map(|v| {
                v.as_str()
                    .map(String::from)
                    .unwrap_or_else(|| v.to_string())
            });
            valid.push(FlashableRom {
                md5,
                download_url: format!("https://bigota.d.miui.com/{version}/{filename}"),
                version,
                filename,
                erase,
            });
        }
    }

    Ok(valid)
}

/// Full official Recovery ROM validation & sideload workflow.
pub async fn flash_official_recovery_rom<F>(
    client: &mut MiAssistantClient,
    info: &HashMap<String, String>,
    zip_path: &Path,
    mut on_progress: F,
) -> Result<String>
where
    F: FnMut(SideloadProgress),
{
    on_progress(SideloadProgress {
        phase: 0,
        percent: 0,
        message: "Computing MD5/SHA1 checksums...".into(),
    });
    let hashes = compute_file_hashes_async(zip_path, |done, total| {
        let pct = (done * 100).checked_div(total).unwrap_or(0) as u8;
        on_progress(SideloadProgress {
            phase: 0,
            percent: pct,
            message: format!("Hashing ROM... {pct}%"),
        });
    })
    .await?;

    on_progress(SideloadProgress {
        phase: 0,
        percent: 100,
        message: "Validating ROM signature with Xiaomi servers...".into(),
    });

    let resp = validate_request(info, &hashes.md5).await?;
    let mut validate_token = resp
        .pointer("/PkgRom/Validate")
        .and_then(|v| v.as_str())
        .map(String::from);

    if let Some(ref tok) = validate_token {
        let decrypted = validate_decrypt(tok)?;
        let srv_sha1 = decrypted.get("SHA1").and_then(|v| v.as_str()).unwrap_or("");
        if !srv_sha1.eq_ignore_ascii_case(&hashes.sha1) {
            return Err(MiError::Validation(format!(
                "SHA1 mismatch: local={} server={srv_sha1}",
                hashes.sha1
            )));
        }
    } else {
        let fallback_resp = validate_request(info, "").await?;
        let entries = extract_validate(&fallback_resp);
        for entry in entries {
            let Ok(dec) = validate_decrypt(&entry.validate) else {
                continue;
            };
            let sha1 = dec.get("SHA1").and_then(|v| v.as_str()).unwrap_or("");
            if !sha1.eq_ignore_ascii_case(&hashes.sha1) {
                continue;
            }
            if entry.md5.eq_ignore_ascii_case(&hashes.md5) {
                validate_token = Some(entry.validate);
            } else {
                let recheck = validate_request(info, &entry.md5).await?;
                let tok = recheck
                    .pointer("/PkgRom/Validate")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| {
                        MiError::Validation("Server did not return a flashable package".into())
                    })?;
                let dec2 = validate_decrypt(tok)?;
                let sha1_2 = dec2.get("SHA1").and_then(|v| v.as_str()).unwrap_or("");
                if !sha1_2.eq_ignore_ascii_case(&hashes.sha1) {
                    return Err(MiError::Validation("SHA1 mismatch after re-validation".into()));
                }
                validate_token = Some(tok.to_string());
            }
            break;
        }
    }

    let validate = validate_token.ok_or_else(|| {
        MiError::Validation(
            "This recovery ROM is not authorized to be flashed on this device.".into(),
        )
    })?;

    client
        .start_sideload(zip_path, &validate, |phase, pct, msg| {
            on_progress(SideloadProgress {
                phase,
                percent: pct,
                message: msg.to_string(),
            });
        })
        .await
}
