#!/usr/bin/env bash
# Exact native profile for all packages with the single additional overflow flag.
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1 CARGO_TARGET_DIR="$W/overflow"
RUSTFLAGS="-Ctarget-cpu=native -Coverflow-checks=yes" cargo build --locked --profile native --bin speed -j2
cp "$CARGO_TARGET_DIR/native/speed" "$W/full-checked"
python3 validate.py rust-native full-checked joint >evidence/overflow.txt
export SAMPLE_HOST="$W/checked-placement"
test ! -e "$SAMPLE_HOST"
python3 measure.py joint checked rust-native full-checked
cp "$SAMPLE_HOST" evidence/checked-placement.jsonl
