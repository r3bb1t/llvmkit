#!/usr/bin/env bash
set -euo pipefail
: "${CARGO_TARGET_DIR:?}" "${W:?}"
export RUSTUP_TOOLCHAIN=1.96.0
time cargo build --release --locked -j2 --bin speed
cp "$CARGO_TARGET_DIR/release/speed" "$W/rust-release"
time env RUSTFLAGS=-Ctarget-cpu=native cargo build --profile native --locked -j2 --bin speed
cp "$CARGO_TARGET_DIR/native/speed" "$W/rust-native"
time bash core.sh
for p in release native core;do time bash cpp.sh "$p";done
