#!/usr/bin/env bash
set -euo pipefail
cargo build --release -p mitool-app
echo "Built Linux binary: target/release/mitool"
echo "Optional: install udev rules for rootless USB access:"
echo "  sudo cp packaging/51-mitool.rules /etc/udev/rules.d/ && sudo udevadm control --reload-rules && sudo udevadm trigger"
