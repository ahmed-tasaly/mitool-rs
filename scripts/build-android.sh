#!/usr/bin/env bash
set -euo pipefail
if ! command -v cargo-ndk >/dev/null 2>&1; then
  echo "cargo-ndk is required. Install with: cargo install cargo-ndk"
  exit 1
fi
cargo ndk \
  -t arm64-v8a \
  -t x86_64 \
  -o android/app/src/main/jniLibs \
  build --release -p mitool-app --lib

(cd android && gradle assembleRelease)
echo "Android APK built under android/app/build/outputs/apk/release/"
