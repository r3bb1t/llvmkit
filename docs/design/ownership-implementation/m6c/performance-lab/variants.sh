#!/usr/bin/env bash
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1
# fork.py needs a fresh $W/copy. Do this before the worker runs.
if [[ ${1:-measure} == build ]];then
  python3 fork.py >"$W/fpath"
  cd "$(cat "$W/fpath")"
  cargo build --release --bins --locked -j2
  cp "$CARGO_TARGET_DIR/release/speed" "$W/fork-release"
  "$CARGO_TARGET_DIR/release/layout" >"$W/layout"
  RUSTFLAGS=-Ctarget-cpu=native cargo build --profile native --bin speed --locked -j2
  cp "$CARGO_TARGET_DIR/native/speed" "$W/fork-native"
  exit
fi
for k in 0 1 2 4 7 8;do python3 measure.py isolate native rust-native ab$k-native;done
python3 measure.py joint native llvm-native ab7-native
python3 measure.py isolate release rust-release ab7-release
