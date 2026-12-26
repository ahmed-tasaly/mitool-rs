use clap::Parser;
use mitool_app::cli::{Cli, Commands, FastbootCmd};
use mitool_app::events::AppPreferences;
use mitool_app::icons::{generate_window_icon, QrMatrix};

#[test]
fn test_qr_matrix_and_window_icon() {
    let qr = QrMatrix::from_data("https://account.xiaomi.com/pass/serviceLogin").unwrap();
    assert!(qr.width >= 21);
    assert_eq!(qr.modules.len(), qr.width * qr.width);
    assert!(qr.modules.iter().any(|&m| m));
    assert!(qr.modules.iter().any(|&m| !m));

    let icon = generate_window_icon();
    assert_eq!(icon.width, 64);
    assert_eq!(icon.height, 64);
    assert_eq!(icon.rgba.len(), 64 * 64 * 4);
    // Verify both transparent rounded corners and opaque interior pixels exist
    assert_eq!(icon.rgba[3], 0);
    let center_alpha = icon.rgba[(32 * 64 + 32) * 4 + 3];
    assert_eq!(center_alpha, 255);
}

#[test]
fn test_preferences_roundtrip() {
    let prefs = AppPreferences::default();
    let json = serde_json::to_string(&prefs).unwrap();
    let decoded: AppPreferences = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.selected_zone, "Singapore");
    assert_eq!(decoded.fce_concurrency, 12);
    assert!(decoded.auto_scan_usb);
}

#[test]
fn test_cli_fastboot_subcommands() {
    let cli = Cli::try_parse_from(["mitool", "fastboot", "info"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Commands::Fastboot {
            action: FastbootCmd::Info
        })
    ));

    let cli2 = Cli::try_parse_from(["mitool", "fastboot", "set-active", "a"]).unwrap();
    assert!(matches!(
        cli2.command,
        Some(Commands::Fastboot {
            action: FastbootCmd::SetActive { ref slot }
        }) if slot == "a"
    ));

    let cli3 = Cli::try_parse_from([
        "mitool",
        "fastboot",
        "flash-part",
        "boot",
        "/tmp/boot.img",
    ])
    .unwrap();
    assert!(matches!(
        cli3.command,
        Some(Commands::Fastboot {
            action: FastbootCmd::FlashPart { ref partition, .. }
        }) if partition == "boot"
    ));
}
