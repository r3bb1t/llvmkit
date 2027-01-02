#!/usr/bin/env bash
set -euo pipefail
mode=${1:-core}
args=(-O3 -frtti)
if [[ "$mode" == core ]]; then args+=(-march=native -flto=2 "-L$P/core");fi
g++ $(llvm-config --cxxflags) -DNDEBUG "${args[@]}" reference.cpp \
 -L"$W/ref/lib" $(llvm-config --link-static --libs core) -lrt -ldl -lpthread -lm -lz -lzstd -l:libxml2.so.16 \
 -Wl,-Map,"$X/matched-$mode.map" -o "$X/matched-$mode"
grep -m1 libLLVMCore "$X/matched-$mode.map"
for k in many join mixed calls cold chain fan flow; do
 printf 'run_%s 16 2 0\n' "$k" | "$X/matched-$mode" "$X/$k.ll"
done
