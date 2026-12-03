#!/usr/bin/env bash
# Build on WSL with MinGW, Rust's Windows GNU target, and the Windows 10+ SDK.
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/vi-radio-target}"
export VI_FXC="${VI_FXC:-$(find '/mnt/c/Program Files (x86)/Windows Kits/10/bin' -path '*/x64/fxc.exe' | sort -V | tail -1)}"
[[ -f "$VI_FXC" ]] || { echo 'Windows SDK x64 fxc.exe is required' >&2; exit 1; }
export RUSTC_WRAPPER="$PWD/scripts/wsl-rustc.sh"
cargo build --locked --release --target x86_64-pc-windows-gnu --bin vi-radio
mkdir -p target/release
cp "$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release/vi-radio.exe" target/release/vi-radio.exe
