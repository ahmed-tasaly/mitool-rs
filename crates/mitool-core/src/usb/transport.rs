use nusb::transfer::RequestBuffer;
use nusb::Interface;
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::error::{MiError, Result};

pub const FASTBOOT_CLASS: u8 = 0xFF;
pub const FASTBOOT_SUBCLASS: u8 = 0x42;
pub const FASTBOOT_PROTOCOL: u8 = 0x03;

pub const ADB_CLASS: u8 = 0xFF;
pub const ADB_SUBCLASS: u8 = 0x42;
pub const ADB_PROTOCOL: u8 = 0x01;

pub const KNOWN_VENDOR_IDS: &[u16] = &[0x2717, 0x05C6, 0x18D1]; // Xiaomi, Qualcomm, Google

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UsbInterfaceKind {
    Fastboot,
    AdbOrAssistant,
}

impl std::fmt::Display for UsbInterfaceKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UsbInterfaceKind::Fastboot => write!(f, "Fastboot"),
            UsbInterfaceKind::AdbOrAssistant => write!(f, "Mi Assistant / ADB"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbDeviceInfo {
    pub bus_number: u8,
    pub device_address: u8,
    pub vendor_id: u16,
    pub product_id: u16,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial_number: Option<String>,
    pub kind: UsbInterfaceKind,
    pub interface_number: u8,
}

impl UsbDeviceInfo {
    pub fn vid_pid(&self) -> String {
        format!("{:04x}:{:04x}", self.vendor_id, self.product_id)
    }

    pub fn display_name(&self) -> String {
        let mfg = self.manufacturer.as_deref().unwrap_or("");
        let prod = self.product.as_deref().unwrap_or("Android Device");
        let name = if !mfg.is_empty() && !prod.to_lowercase().contains(&mfg.to_lowercase()) {
            format!("{mfg} {prod}")
        } else {
            prod.to_string()
        };
        format!("{name} ({})", self.vid_pid())
    }
}

/// Pure-Rust USB bulk transport wrapping an opened `nusb::Interface`.
pub struct UsbTransport {
    interface: Interface,
    pub ep_in: u8,
    pub ep_out: u8,
    pub info: UsbDeviceInfo,
}

impl UsbTransport {
    pub async fn bulk_write(&self, data: &[u8], timeout: Duration) -> Result<usize> {
        let fut = self.interface.bulk_out(self.ep_out, data.to_vec());
        let completion = tokio::time::timeout(timeout, fut)
            .await
            .map_err(|_| MiError::Timeout(format!("USB write timed out after {:?}", timeout)))?;
        completion
            .status
            .map_err(|e| map_transfer_error(e, "USB write"))?;
        Ok(completion.data.actual_length())
    }

    pub async fn bulk_read(&self, max_len: usize, timeout: Duration) -> Result<Vec<u8>> {
        let fut = self
            .interface
            .bulk_in(self.ep_in, RequestBuffer::new(max_len));
        let completion = tokio::time::timeout(timeout, fut)
            .await
            .map_err(|_| MiError::Timeout(format!("USB read timed out after {:?}", timeout)))?;
        completion
            .status
            .map_err(|e| map_transfer_error(e, "USB read"))?;
        Ok(completion.data)
    }

    pub async fn bulk_read_exact(&self, len: usize, timeout: Duration) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        let deadline = tokio::time::Instant::now() + timeout;
        while out.len() < len {
            let rem = deadline
                .checked_duration_since(tokio::time::Instant::now())
                .ok_or_else(|| MiError::Timeout("USB read_exact timed out".into()))?;
            let chunk = self.bulk_read(len - out.len(), rem).await?;
            if chunk.is_empty() {
                return Err(MiError::DeviceDisconnected);
            }
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }

    /// Perform a blocking write using the current or temporary runtime.
    pub fn bulk_write_blocking(&self, data: &[u8], timeout: Duration) -> Result<usize> {
        futures::executor::block_on(self.bulk_write(data, timeout))
    }

    pub fn bulk_read_blocking(&self, max_len: usize, timeout: Duration) -> Result<Vec<u8>> {
        futures::executor::block_on(self.bulk_read(max_len, timeout))
    }
}

fn map_transfer_error(err: nusb::transfer::TransferError, ctx: &str) -> MiError {
    use nusb::transfer::TransferError;
    match err {
        TransferError::Disconnected => MiError::DeviceDisconnected,
        other => MiError::Usb(format!("{ctx} failed: {other}")),
    }
}

/// Enumerate all connected Fastboot and ADB/Mi Assistant USB devices.
pub fn enumerate_usb_devices() -> Result<Vec<UsbDeviceInfo>> {
    let iter = nusb::list_devices().map_err(|e| MiError::Usb(format!("list_devices failed: {e}")))?;
    let mut found = Vec::new();

    for dev in iter {
        for intf in dev.interfaces() {
            let kind = match (intf.class(), intf.subclass(), intf.protocol()) {
                (FASTBOOT_CLASS, FASTBOOT_SUBCLASS, FASTBOOT_PROTOCOL) => {
                    Some(UsbInterfaceKind::Fastboot)
                }
                (ADB_CLASS, ADB_SUBCLASS, ADB_PROTOCOL) => Some(UsbInterfaceKind::AdbOrAssistant),
                _ => None,
            };
            if let Some(kind) = kind {
                found.push(UsbDeviceInfo {
                    bus_number: dev.bus_number(),
                    device_address: dev.device_address(),
                    vendor_id: dev.vendor_id(),
                    product_id: dev.product_id(),
                    manufacturer: dev.manufacturer_string().map(String::from),
                    product: dev.product_string().map(String::from),
                    serial_number: dev.serial_number().map(String::from),
                    kind,
                    interface_number: intf.interface_number(),
                });
            }
        }
    }

    Ok(found)
}

/// Optional Android USB Host FD provider (wired by `android_bridge::init` via JNI).
#[cfg(target_os = "android")]
static ANDROID_FD_PROVIDER: std::sync::OnceLock<Box<dyn Fn() -> Option<i32> + Send + Sync>> =
    std::sync::OnceLock::new();

#[cfg(target_os = "android")]
pub fn set_android_fd_provider(provider: Box<dyn Fn() -> Option<i32> + Send + Sync>) {
    let _ = ANDROID_FD_PROVIDER.set(provider);
}

/// Open the first matching USB interface (optionally filtered by serial number).
pub fn open_usb_interface(
    target_kind: UsbInterfaceKind,
    serial_filter: Option<&str>,
) -> Result<UsbTransport> {
    #[cfg(target_os = "android")]
    if let Some(provider) = ANDROID_FD_PROVIDER.get() {
        if let Some(raw_fd) = provider() {
            use std::os::fd::FromRawFd;
            // SAFETY: Android's `UsbDeviceConnection.getFileDescriptor()` owns the fd while
            // open; duplicate it so `OwnedFd` can safely close independently.
            let dup_fd = unsafe { libc_dup(raw_fd) };
            if dup_fd >= 0 {
                let owned = unsafe { std::os::fd::OwnedFd::from_raw_fd(dup_fd) };
                if let Ok(t) = open_from_android_fd(owned, target_kind, 0, 0) {
                    return Ok(t);
                }
            }
        }
    }

    let iter = nusb::list_devices().map_err(|e| MiError::Usb(format!("list_devices failed: {e}")))?;

    for dev_info in iter {
        if let Some(serial) = serial_filter {
            if dev_info.serial_number() != Some(serial) {
                continue;
            }
        }

        let matched = dev_info.interfaces().find(|intf| {
            let kind = match (intf.class(), intf.subclass(), intf.protocol()) {
                (FASTBOOT_CLASS, FASTBOOT_SUBCLASS, FASTBOOT_PROTOCOL) => {
                    Some(UsbInterfaceKind::Fastboot)
                }
                (ADB_CLASS, ADB_SUBCLASS, ADB_PROTOCOL) => Some(UsbInterfaceKind::AdbOrAssistant),
                _ => None,
            };
            kind == Some(target_kind)
        });

        let Some(matched_intf) = matched else {
            continue;
        };
        let intf_num = matched_intf.interface_number();

        let device = dev_info.open().map_err(|e| {
            MiError::Usb(format!(
                "Failed to open USB device {:04x}:{:04x} (check udev rules on Linux or WinUSB driver on Windows): {e}",
                dev_info.vendor_id(),
                dev_info.product_id()
            ))
        })?;

        let (ep_in, ep_out) = find_bulk_endpoints(&device, intf_num)?;

        let interface = device.detach_and_claim_interface(intf_num).or_else(|_| {
            device.claim_interface(intf_num)
        }).map_err(|e| {
            MiError::Usb(format!("Failed to claim USB interface {intf_num}: {e}"))
        })?;

        let info = UsbDeviceInfo {
            bus_number: dev_info.bus_number(),
            device_address: dev_info.device_address(),
            vendor_id: dev_info.vendor_id(),
            product_id: dev_info.product_id(),
            manufacturer: dev_info.manufacturer_string().map(String::from),
            product: dev_info.product_string().map(String::from),
            serial_number: dev_info.serial_number().map(String::from),
            kind: target_kind,
            interface_number: intf_num,
        };

        return Ok(UsbTransport {
            interface,
            ep_in,
            ep_out,
            info,
        });
    }

    Err(MiError::DeviceNotFound(format!(
        "No {target_kind} device found. Ensure the device is connected and in {target_kind} mode."
    )))
}

fn find_bulk_endpoints(device: &nusb::Device, intf_num: u8) -> Result<(u8, u8)> {
    let config = device
        .active_configuration()
        .map_err(|e| MiError::Usb(format!("Failed to read active USB config: {e}")))?;

    for intf in config.interfaces() {
        if intf.interface_number() != intf_num {
            continue;
        }
        for alt in intf.alt_settings() {
            let mut ep_in = None;
            let mut ep_out = None;
            for ep in alt.endpoints() {
                if ep.transfer_type() == nusb::transfer::EndpointType::Bulk {
                    match ep.direction() {
                        nusb::transfer::Direction::In => ep_in = Some(ep.address()),
                        nusb::transfer::Direction::Out => ep_out = Some(ep.address()),
                    }
                }
            }
            if let (Some(i), Some(o)) = (ep_in, ep_out) {
                return Ok((i, o));
            }
        }
    }

    Err(MiError::Usb(format!(
        "Could not locate bulk IN/OUT endpoints on interface {intf_num}"
    )))
}

#[cfg(target_os = "android")]
extern "C" {
    #[link_name = "dup"]
    fn libc_dup(fd: i32) -> i32;
}

/// Open a USB transport from an already-permitted Android raw file descriptor (`UsbDeviceConnection.getFileDescriptor()`).
#[cfg(target_os = "android")]
pub fn open_from_android_fd(
    fd: std::os::unix::io::OwnedFd,
    target_kind: UsbInterfaceKind,
    vendor_id: u16,
    product_id: u16,
) -> Result<UsbTransport> {
    let device = nusb::Device::from_fd(fd)
        .map_err(|e| MiError::Usb(format!("nusb::Device::from_fd failed: {e}")))?;
    let config = device
        .active_configuration()
        .map_err(|e| MiError::Usb(format!("active_configuration failed: {e}")))?;

    for intf in config.interfaces() {
        for alt in intf.alt_settings() {
            let kind = match (alt.class(), alt.subclass(), alt.protocol()) {
                (FASTBOOT_CLASS, FASTBOOT_SUBCLASS, FASTBOOT_PROTOCOL) => {
                    Some(UsbInterfaceKind::Fastboot)
                }
                (ADB_CLASS, ADB_SUBCLASS, ADB_PROTOCOL) => Some(UsbInterfaceKind::AdbOrAssistant),
                _ => None,
            };
            if kind != Some(target_kind) {
                continue;
            }
            let mut ep_in = None;
            let mut ep_out = None;
            for ep in alt.endpoints() {
                if ep.transfer_type() == nusb::transfer::EndpointType::Bulk {
                    match ep.direction() {
                        nusb::transfer::Direction::In => ep_in = Some(ep.address()),
                        nusb::transfer::Direction::Out => ep_out = Some(ep.address()),
                    }
                }
            }
            if let (Some(i), Some(o)) = (ep_in, ep_out) {
                let intf_num = alt.interface_number();
                let interface = device
                    .claim_interface(intf_num)
                    .map_err(|e| MiError::Usb(format!("claim_interface failed: {e}")))?;
                return Ok(UsbTransport {
                    interface,
                    ep_in: i,
                    ep_out: o,
                    info: UsbDeviceInfo {
                        bus_number: 0,
                        device_address: 0,
                        vendor_id,
                        product_id,
                        manufacturer: None,
                        product: Some("Android USB Device".into()),
                        serial_number: None,
                        kind: target_kind,
                        interface_number: intf_num,
                    },
                });
            }
        }
    }

    Err(MiError::DeviceNotFound(format!(
        "Opened Android USB FD does not expose a {target_kind} interface"
    )))
}
