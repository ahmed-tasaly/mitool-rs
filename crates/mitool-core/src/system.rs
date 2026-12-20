use serde::{Deserialize, Serialize};
use std::path::Path;

pub const UDEV_RULES_PATH: &str = "/etc/udev/rules.d/51-mitool.rules";

pub const UDEV_RULES_CONTENT: &str = concat!(
    "SUBSYSTEM==\"usb\", ATTR{idVendor}==\"2717\", MODE=\"0666\", GROUP=\"plugdev\"\n",
    "SUBSYSTEM==\"usb\", ATTR{idVendor}==\"05c6\", MODE=\"0666\", GROUP=\"plugdev\"\n",
    "SUBSYSTEM==\"usb\", ATTR{idVendor}==\"18d1\", MODE=\"0666\", GROUP=\"plugdev\"\n",
);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlatformDiagnostics {
    pub os: String,
    pub arch: String,
    pub udev_rules_installed: bool,
    pub notes: Vec<String>,
}

pub fn is_udev_rules_installed() -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Ok(content) = std::fs::read_to_string(Path::new(UDEV_RULES_PATH)) {
            return content.contains("2717") && content.contains("18d1");
        }
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

pub fn platform_diagnostics() -> PlatformDiagnostics {
    let mut notes = Vec::new();
    let udev_ok = is_udev_rules_installed();

    #[cfg(target_os = "linux")]
    {
        if !udev_ok {
            notes.push(
                "Linux udev rules (51-mitool.rules) not found. Install them to access USB devices without root."
                    .into(),
            );
        } else {
            notes.push("Linux udev rules are installed.".into());
        }
    }
    #[cfg(target_os = "windows")]
    {
        notes.push(
            "On Windows, ensure WinUSB driver is bound to your device (Fastboot / Mi Assistant) via Zadig if nusb cannot open it."
                .into(),
        );
    }
    #[cfg(target_os = "android")]
    {
        notes.push(
            "Android USB Host (OTG) mode active. Connect the target device with an OTG cable and grant USB permission when prompted."
                .into(),
        );
    }

    PlatformDiagnostics {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        udev_rules_installed: udev_ok,
        notes,
    }
}

/// Format bytes cleanly for display (e.g. `1.42 GiB`).
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.2} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}
