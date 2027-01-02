#!/usr/bin/env bash
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1
for p in native release;do python3 measure.py main $p llvm-$p rust-$p;done
python3 measure.py core core llvm-core rust-native
python3 measure.py allocator native llvm-native rust-native jemalloc
python3 measure.py schedule native llvm-native rust-native
python3 measure.py scale native llvm-native rust-native
