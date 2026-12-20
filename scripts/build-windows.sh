#!/usr/bin/env bash
set -euo pipefail
TARGET="${1:-x86_64-pc-windows-msvc}"
echo "Building MiTool-RS for Windows ($TARGET)..."
echo "On Windows host: cargo build --release -p mitool-app"
echo "Cross-compile from Linux (requires mingw-w64): rustup target add x86_64-pc-windows-gnu && cargo build --release --target x86_64-pc-windows-gnu -p mitool-app"
cargo build --release --target "$TARGET" -p mitool-app
