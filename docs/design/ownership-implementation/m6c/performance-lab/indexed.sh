#!/usr/bin/env bash
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1
if [[ ${1:-measure} == build ]];then
    python3 fork.py --index >"$W/ipath"
    cd "$(cat "$W/ipath")"
    cargo build --locked --release --bin speed -j1
    cp "$CARGO_TARGET_DIR/release/speed" "$W/index-release"
    RUSTFLAGS=-Ctarget-cpu=native cargo build --profile native --bin speed --locked -j1
    cp "$CARGO_TARGET_DIR/native/speed" "$W/index-native"
    exit
fi
for k in 7 23 39 55; do python3 measure.py isolate native rust-native ix$k-native;done
python3 measure.py joint native llvm-native ix55-native
python3 measure.py schedule native rust-native ix55-native
python3 measure.py isolate release rust-release ix55-release
