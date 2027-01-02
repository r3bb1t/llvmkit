#!/usr/bin/env bash
set -euo pipefail
: "${W:?}"
mode=$1
src=${2:-llvm}
flags=()
case $mode in
release) flags=(-O3);;
native) flags=(-O3 -march=native -flto=3);;
core) flags=(-O3 -march=native -flto=3 -L"$W/core");test -s "$W/core/libLLVMCore.a";;
*) exit 1;;
esac
g++ $(llvm-config --cxxflags) -DNDEBUG -fno-rtti "${flags[@]}" "$src.cpp" \
   -L"$W/ref/lib" $(llvm-config --link-static --libs core) -lrt -ldl -lpthread -lm -lz -lzstd -l:libxml2.so.16 \
   -Wl,-Map,"$W/$src-$mode.map" -o "$W/$src-$mode"
