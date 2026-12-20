# MiTool-RS

A unified, production-grade **Rust GUI + CLI** application for **Linux**, **Windows**, and **Android** combining:

- **[MiTool](https://github.com/MiForge/MiTool)** (including **MiFlash**, **MiAssistantTool**, and **fcetool**)
- **[MiUnlockTool](https://github.com/MiForge/MiUnlockTool)**
- **[MiCommunityTool](https://github.com/MiForge/MiCommunityTool)** (`micommunity` + `miapply`)
- **[migate](https://github.com/MiForge/migate)** (Xiaomi Account Authentication Gateway)

## Features (100% Pure Rust Core)

- **Account (MiGate)**: QR Code (rendered inline), Browser long-poll, and ID/Email/Phone login with inline CAPTCHA image and SMS/Email 2FA (quota, cooldown, verify). Auto-detects region & DataCenterZone with manual override.
- **Bootloader Unlock (MiUnlockTool)**: Full AES-128-CBC + HMAC-SHA1 + SHA-1 signed API client, single-use nonce refresh, clear-data confirmation, pure-Rust Fastboot `download` + `oem unlock`, and searchable error code reference (`10000`–`30002`).
- **Mi Community & Auto-Apply (MiCommunityTool)**: Play Store version scraper, account info & unlock state check, instant manual Apply, and precision **00:00:00 GMT+8 SNTP midnight auto-apply scheduler** with 10-second HTTP keep-alive warm-up.
- **Fastboot ROM Flasher (MiFlash)**: Recursive ROM scanner, safe `.tgz` extraction (path-traversal protected), `.sh`/`.bat` flash script parser, Android sparse image splitter, and native pure-Rust Fastboot execution (works identically on Linux, Windows, and Android).
- **Mi Assistant (MiAssistantTool)**: Pure-Rust ADB-over-USB protocol (`CNXN`/`OPEN`/`OKAY`/`WRTE`/`CLSE`), official OTA `miotaV3` AES-128-CBC + RSA-2048 PKCS#1 Type 1 validation, two-pass sideloading, all recovery actions (Format/Wipe/Reboot/FRP/Minidump), and Sync v2 (`LIS2`/`RCV2`) file browsing & pulling.
- **Firmware Content Extractor (fcetool)**: `fasturl` OSS mirror rewriting, HTTP Range/SubFile client, remote ZIP & ZIP64 parser, parallel direct extraction, and Android OTA `payload.bin` protobuf parser with `REPLACE`/`BZ2`/`XZ`/`ZSTD` decompression.
- **Responsive GUI + Full CLI**: Dark Xiaomi-inspired `eframe`/`egui` interface that adapts between desktop sidebar (Linux/Windows) and mobile bottom bar (Android). Every feature is also accessible via CLI subcommands.

## Quick Start

```bash
# Run GUI
cargo run --release -p mitool-app

# Run CLI
cargo run --release -p mitool-app -- --help
cargo run --release -p mitool-app -- devices
cargo run --release -p mitool-app -- unlock --codes
cargo run --release -p mitool-app -- fce list https://bigota.d.miui.com/.../rom.zip
```

## Platform Builds

- **Linux**: `./scripts/build-linux.sh` (install `packaging/51-mitool.rules` for rootless USB access)
- **Windows**: `cargo build --release -p mitool-app` (bind WinUSB driver via Zadig if needed)
- **Android**: `./scripts/build-android.sh` (requires `cargo-ndk`, Android SDK/NDK, and Gradle)

## Testing

```bash
cargo test --workspace
```

## License

Apache-2.0
