#!/usr/bin/env bash
# Native rebuild of every member of the distributed LLVMCore archive.
set -euo pipefail
: "${W:?}" "${LLVM_SOURCE:?}"
mkdir -p "$W/core"
cd "$W/core"
ar t "$W/ref/lib/libLLVMCore.a" > members
export flags="$(llvm-config --cxxflags) -DNDEBUG -march=native -O3 -flto -fPIC -fno-rtti -D_GNU_SOURCE -D__STDC_FORMAT_MACROS -DLLVM_BUILD_STATIC"
xargs -P 3 -n1 bash -c '
file=$1
if [ ! -s "$file" ]; then
  g++ $flags -c "$LLVM_SOURCE/lib/IR/${file%.o}" -o "$file" || exit 1
fi' _ <members
gcc-ar crs libLLVMCore.a $(cat members)
diff members <(ar t libLLVMCore.a)
