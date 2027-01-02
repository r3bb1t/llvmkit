#!/usr/bin/env bash
set -euo pipefail
mode=$1
flags=(-O3)
if [[ $mode != release ]];then flags+=(-march=native -flto=2);fi
if [[ $mode == core ]];then flags+=(-L"$P/core" -frtti);fi
g++ $(llvm-config --cxxflags) -DNDEBUG -fno-rtti "${flags[@]}" ref.cpp \
 -L"$W/ref/lib" $(llvm-config --link-static --libs passes asmparser) -lrt -ldl -lpthread -lm -lz -lzstd -l:libxml2.so.16 \
 -Wl,-Map,"$P/ref-$mode.map" -o "$P/ref-$mode"
