use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use crate::error::{MiError, Result};
use crate::usb::sparse::for_each_sparse_chunk;
use crate::usb::transport::{open_usb_interface, UsbDeviceInfo, UsbInterfaceKind, UsbTransport};

const FASTBOOT_CMD_TIMEOUT: Duration = Duration::from_secs(30);
const FASTBOOT_FLASH_TIMEOUT: Duration = Duration::from_secs(300);
const FASTBOOT_DOWNLOAD_CHUNK: usize = 1024 * 1024; // 1 MiB
const DEFAULT_MAX_DOWNLOAD_SIZE: usize = 256 * 1024 * 1024; // 256 MiB fallback

#[derive(Debug, Clone)]
pub struct FastbootResponse {
    pub info_lines: Vec<String>,
    pub okay: String,
}

/// Snapshot of commonly inspected Xiaomi/Android Fastboot device variables.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FastbootDeviceInfo {
    pub product: String,
    pub serialno: String,
    pub unlocked: String,
    pub anti: String,
    pub current_slot: String,
    pub slot_count: String,
    pub max_download_size: String,
    pub secure: String,
    pub version_bootloader: String,
    pub battery_voltage: String,
    pub extra: BTreeMap<String, String>,
}

impl FastbootResponse {
    /// Concatenate multi-line token responses (`INFO...` or `OKAY...`).
    pub fn combined_text(&self) -> String {
        let mut s = String::new();
        for line in &self.info_lines {
            s.push_str(line.trim());
        }
        if !self.okay.trim().is_empty() {
            s.push_str(self.okay.trim());
        }
        s
    }
}

/// Pure-Rust Android Fastboot protocol client running over `nusb`.
pub struct FastbootClient {
    transport: UsbTransport,
}

impl FastbootClient {
    pub fn from_transport(transport: UsbTransport) -> Self {
        Self { transport }
    }

    pub fn open(serial_filter: Option<&str>) -> Result<Self> {
        let transport = open_usb_interface(UsbInterfaceKind::Fastboot, serial_filter)?;
        Ok(Self { transport })
    }

    pub fn device_info(&self) -> &UsbDeviceInfo {
        &self.transport.info
    }

    /// Send an ASCII Fastboot command and collect INFO/TEXT lines until OKAY or FAIL.
    pub async fn command(&self, cmd: &str) -> Result<FastbootResponse> {
        self.command_with_timeout(cmd, FASTBOOT_CMD_TIMEOUT).await
    }

    pub async fn command_with_timeout(
        &self,
        cmd: &str,
        timeout: Duration,
    ) -> Result<FastbootResponse> {
        self.transport.bulk_write(cmd.as_bytes(), timeout).await?;
        self.read_response_loop(timeout).await
    }

    async fn read_response_loop(&self, timeout: Duration) -> Result<FastbootResponse> {
        let mut info_lines = Vec::new();
        loop {
            let packet = self.transport.bulk_read(256, timeout).await?;
            if packet.len() < 4 {
                return Err(MiError::Fastboot(format!(
                    "Short Fastboot status packet ({} bytes)",
                    packet.len()
                )));
            }
            let prefix = &packet[..4];
            let payload = String::from_utf8_lossy(&packet[4..]).to_string();

            match prefix {
                b"INFO" | b"TEXT" => {
                    info_lines.push(payload);
                }
                b"OKAY" => {
                    return Ok(FastbootResponse {
                        info_lines,
                        okay: payload,
                    });
                }
                b"FAIL" => {
                    return Err(MiError::Fastboot(payload.trim().to_string()));
                }
                b"DATA" => {
                    return Err(MiError::Fastboot(format!(
                        "Unexpected DATA response: {payload}"
                    )));
                }
                other => {
                    return Err(MiError::Fastboot(format!(
                        "Unknown Fastboot status prefix: {:?}",
                        String::from_utf8_lossy(other)
                    )));
                }
            }
        }
    }

    pub async fn getvar(&self, name: &str) -> Result<String> {
        let resp = self.command(&format!("getvar:{name}")).await?;
        Ok(resp.okay.trim().to_string())
    }

    pub async fn get_product(&self) -> Result<String> {
        let prod = self.getvar("product").await?;
        if prod.is_empty() {
            return Err(MiError::Fastboot("Device returned empty product name".into()));
        }
        Ok(prod)
    }

    /// Retrieve Xiaomi bootloader unlock token (`oem get_token`, fallback `getvar:token`).
    pub async fn get_device_token(&self) -> Result<String> {
        if let Ok(resp) = self.command("oem get_token").await {
            let token = extract_token_from_response(&resp);
            if !token.is_empty() {
                return Ok(token);
            }
        }
        let resp = self.command("getvar:token").await?;
        let token = extract_token_from_response(&resp);
        if token.is_empty() {
            return Err(MiError::Fastboot(
                "Could not read bootloader token from device".into(),
            ));
        }
        Ok(token)
    }

    pub async fn get_max_download_size(&self) -> usize {
        let Ok(raw) = self.getvar("max-download-size").await else {
            return DEFAULT_MAX_DOWNLOAD_SIZE;
        };
        let cleaned = raw.trim().to_ascii_lowercase();
        if let Some(hex) = cleaned.strip_prefix("0x") {
            usize::from_str_radix(hex, 16).unwrap_or(DEFAULT_MAX_DOWNLOAD_SIZE)
        } else {
            cleaned.parse::<usize>().unwrap_or(DEFAULT_MAX_DOWNLOAD_SIZE)
        }
    }

    /// Send raw bytes to the bootloader via `download:<size_hex>`.
    pub async fn download<F>(&self, data: &[u8], mut on_progress: F) -> Result<()>
    where
        F: FnMut(usize, usize),
    {
        let cmd = format!("download:{:08x}", data.len());
        self.transport
            .bulk_write(cmd.as_bytes(), FASTBOOT_CMD_TIMEOUT)
            .await?;

        // Wait for DATA<8-hex>
        let expected_len = loop {
            let pkt = self
                .transport
                .bulk_read(256, FASTBOOT_CMD_TIMEOUT)
                .await?;
            if pkt.len() < 4 {
                return Err(MiError::Fastboot("Short response to download cmd".into()));
            }
            match &pkt[..4] {
                b"INFO" | b"TEXT" => continue,
                b"FAIL" => {
                    return Err(MiError::Fastboot(
                        String::from_utf8_lossy(&pkt[4..]).trim().to_string(),
                    ));
                }
                b"DATA" => {
                    let hex_len = String::from_utf8_lossy(&pkt[4..]);
                    break usize::from_str_radix(hex_len.trim(), 16).map_err(|_| {
                        MiError::Fastboot(format!("Invalid DATA length: {hex_len}"))
                    })?;
                }
                other => {
                    return Err(MiError::Fastboot(format!(
                        "Expected DATA, got {:?}",
                        String::from_utf8_lossy(other)
                    )));
                }
            }
        };

        if expected_len != data.len() {
            return Err(MiError::Fastboot(format!(
                "Device requested {expected_len} bytes, but buffer has {}",
                data.len()
            )));
        }

        let mut sent = 0;
        while sent < data.len() {
            let end = (sent + FASTBOOT_DOWNLOAD_CHUNK).min(data.len());
            self.transport
                .bulk_write(&data[sent..end], FASTBOOT_FLASH_TIMEOUT)
                .await?;
            sent = end;
            on_progress(sent, data.len());
        }

        self.read_response_loop(FASTBOOT_FLASH_TIMEOUT).await?;
        Ok(())
    }

    /// Stage Xiaomi `encryptData` and execute `oem unlock`.
    pub async fn stage_and_unlock(&self, encrypt_data: &[u8]) -> Result<FastbootResponse> {
        self.download(encrypt_data, |_, _| {}).await?;
        self.command("oem unlock").await
    }

    /// Flash a partition from disk, streaming sparse chunks bounded to avoid OOM on large images.
    pub async fn flash_partition<F>(
        &self,
        partition: &str,
        image_path: &Path,
        mut on_progress: F,
    ) -> Result<()>
    where
        F: FnMut(usize, usize),
    {
        let max_dl = self
            .get_max_download_size()
            .await
            .clamp(16 * 1024 * 1024, 128 * 1024 * 1024);
        let file_len = std::fs::metadata(image_path)?.len() as usize;
        let path_owned = image_path.to_path_buf();

        let (tx, mut rx) = tokio::sync::mpsc::channel::<Result<Vec<u8>>>(1);
        let producer = tokio::task::spawn_blocking(move || {
            let res = for_each_sparse_chunk(&path_owned, max_dl, |chunk, _, _| {
                tx.blocking_send(Ok(chunk))
                    .map_err(|_| MiError::Cancelled)?;
                Ok(())
            });
            if let Err(e) = res {
                let _ = tx.blocking_send(Err(e));
            }
        });

        let mut completed_bytes = 0usize;
        let mut total_est = file_len.max(1);
        while let Some(item) = rx.recv().await {
            let chunk = item?;
            let chunk_base = completed_bytes;
            total_est = total_est.max(chunk_base + chunk.len());
            self.download(&chunk, |sent, _tot| {
                on_progress((chunk_base + sent).min(total_est), total_est);
            })
            .await?;
            self.command_with_timeout(&format!("flash:{partition}"), FASTBOOT_FLASH_TIMEOUT)
                .await?;
            completed_bytes += chunk.len();
            on_progress(completed_bytes.min(total_est), total_est);
        }

        let _ = producer.await;
        on_progress(total_est, total_est);
        Ok(())
    }

    pub async fn erase(&self, partition: &str) -> Result<FastbootResponse> {
        self.command_with_timeout(&format!("erase:{partition}"), FASTBOOT_FLASH_TIMEOUT)
            .await
    }

    pub async fn set_active(&self, slot: &str) -> Result<FastbootResponse> {
        self.command(&format!("set_active:{slot}")).await
    }

    pub async fn oem(&self, args: &str) -> Result<FastbootResponse> {
        self.command(&format!("oem {args}")).await
    }

    pub async fn reboot(&self) -> Result<FastbootResponse> {
        self.command("reboot").await
    }

    pub async fn reboot_bootloader(&self) -> Result<FastbootResponse> {
        self.command("reboot-bootloader").await
    }

    pub async fn reboot_fastboot(&self) -> Result<FastbootResponse> {
        self.command("reboot-fastboot").await
    }

    pub async fn continue_boot(&self) -> Result<FastbootResponse> {
        self.command("continue").await
    }

    /// Query standard Fastboot variables (`product`, `serialno`, `unlocked`, `anti`, slots, etc.).
    pub async fn read_device_info(&self) -> FastbootDeviceInfo {
        let mut info = FastbootDeviceInfo::default();
        let vars = [
            "product",
            "serialno",
            "unlocked",
            "anti",
            "current-slot",
            "slot-count",
            "max-download-size",
            "secure",
            "version-bootloader",
            "battery-voltage",
        ];
        for var in vars {
            if let Ok(val) = self.getvar(var).await {
                let v = val.trim().to_string();
                if v.is_empty() {
                    continue;
                }
                match var {
                    "product" => info.product = v,
                    "serialno" => info.serialno = v,
                    "unlocked" => info.unlocked = v,
                    "anti" => info.anti = v,
                    "current-slot" => info.current_slot = v,
                    "slot-count" => info.slot_count = v,
                    "max-download-size" => info.max_download_size = v,
                    "secure" => info.secure = v,
                    "version-bootloader" => info.version_bootloader = v,
                    "battery-voltage" => info.battery_voltage = v,
                    _ => {
                        info.extra.insert(var.to_string(), v);
                    }
                }
            }
        }
        info
    }
}

/// Extract token text from Fastboot `INFO`/`OKAY` lines (handles optional `token:` prefix).
pub fn extract_token_from_response(resp: &FastbootResponse) -> String {
    let mut parts = Vec::new();
    for line in resp.info_lines.iter().chain(std::iter::once(&resp.okay)) {
        let trimmed = line.trim();
        if let Some((_, rest)) = trimmed.split_once("token:") {
            parts.push(rest.trim());
        } else if !trimmed.is_empty() {
            parts.push(trimmed);
        }
    }
    parts.concat()
}
