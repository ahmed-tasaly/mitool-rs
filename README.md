# MiTool-RS

A unified, production-grade **Rust GUI + CLI** application for **Linux**, **Windows**, and **Android** combining:

- **[MiTool](https://github.com/MiForge/MiTool)** (including **MiFlash**, **MiAssistantTool**, and **fcetool**)
- **[MiUnlockTool](https://github.com/MiForge/MiUnlockTool)**
- **[MiCommunityTool](https://github.com/MiForge/MiCommunityTool)** (`micommunity` + `miapply`)
- **[migate](https://github.com/MiForge/migate)** (Xiaomi Account Authentication Gateway)

## Features (100% Pure Rust Core)

- **Account (MiGate)**: Pixel-exact vector QR Code, Browser long-poll (cancellable), and ID/Email/Phone login with aspect-preserving CAPTCHA (with Refresh) and SMS/Email 2FA. Persists sessions with `0600` Unix permissions and auto-detects region & DataCenterZone.
- **Bootloader Unlock (MiUnlockTool)**: Full AES-128-CBC + HMAC-SHA1 + SHA-1 signed API client, single-use nonce refresh, clear-data confirmation, pure-Rust Fastboot `download` + `oem unlock`, and searchable error code reference (`10000`–`30002`).
- **Fastboot Toolkit**: Live bootloader variable inspector (`product`, `unlocked`, `anti`, active slot, `max-download-size`, battery), power controls (System/Bootloader/Fastbootd/Continue), single-partition flasher & confirmed eraser, A/B slot switching, and raw `getvar`/`oem` console.
- **Mi Community & Auto-Apply (MiCommunityTool)**: Cached Play Store version scraper, account info & unlock state check, instant manual Apply, and precision **00:00:00 GMT+8 SNTP midnight auto-apply scheduler** with 10-second HTTP keep-alive warm-up.
- **Fastboot ROM Flasher (MiFlash)**: Non-blocking ROM scanner, safe atomic `.tgz` extraction (path-traversal protected & cancellable), `.sh`/`.bat` flash script parser, Android sparse image splitter, and native pure-Rust Fastboot execution with live MiB/s transfer telemetry.
- **Mi Assistant (MiAssistantTool)**: Pure-Rust ADB-over-USB protocol (`CNXN`/`OPEN`/`OKAY`/`WRTE`/`CLSE`), official OTA `miotaV3` AES-128-CBC + RSA-2048 PKCS#1 Type 1 validation, one-click official ROM handoff to FCE, two-pass sideloading, recovery actions (Format/Wipe/Reboot/FRP/Minidump), and Sync v2 (`LIS2`/`RCV2`) file browsing & pulling with live byte progress.
- **Firmware Content Extractor (fcetool)**: `fasturl` OSS mirror rewriting, HTTP Range/SubFile client, remote ZIP & ZIP64 parser, batch multi-select & boot-image preset extraction with MD5 checksum verification, and Android OTA `payload.bin` protobuf parser (`REPLACE`/`BZ2`/`XZ`/`ZSTD`).
- **Refined Dark UI + Full CLI**: Professional obsidian dark `eframe`/`egui` interface with system fonts, custom vector iconography, persisted settings, keyboard shortcuts (`Ctrl+1..9`, `F5`), desktop sidebar (Linux/Windows), and mobile bottom bar (Android). Every feature is also accessible via CLI subcommands.

## Quick Start

```bash
# Run GUI
cargo run --release -p mitool-app

# Run CLI
cargo run --release -p mitool-app -- --help
cargo run --release -p mitool-app -- devices
cargo run --release -p mitool-app -- fastboot info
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
