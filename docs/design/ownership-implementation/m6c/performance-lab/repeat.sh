#!/usr/bin/env bash
# No concurrent builds or diagnostics during this round.
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1 SAMPLE_HOST="$W/placement.jsonl"
test ! -e "$SAMPLE_HOST"
python3 traverse.py measure
python3 measure.py kernel entity dense-native entity-native
python3 measure.py kernel boundary dense-native opaque-native
python3 measure.py quiet native llvm-native rust-native
python3 measure.py quiet native rust-native ix55-native
python3 measure.py quiet reference llvm-native ix55-native
python3 measure.py tight native llvm-native dense-native
python3 measure.py tight core llvm-core dense-native
python3 measure.py tight core llvm-core ix55-native
python3 measure.py quiet native llvm-native ix55-native jemalloc
cp "$SAMPLE_HOST" evidence/placement.jsonl
