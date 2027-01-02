#!/usr/bin/env bash
set -euo pipefail
: "${W:?}"
mkdir -p "$W/ref"
cd "$W"
while read -r hash file; do
  if ! test -f "$file"; then
    curl -fsSL --retry 3 "https://conda.anaconda.org/conda-forge/linux-64/$file" -o "$file"
  fi
  echo "$hash  $file" | sha256sum -c -
  unzip -p "$file" 'pkg*' | tar --zstd -C ref -xf -
done <<'PACKAGES'
1c65c8282c12f6242ac4504baf11cc57bb6ae9a182cc2260f40cd303eeb83f23 llvmdev-22.1.4-h3b15d91_0.conda
6cf83bb8084b4b305fd2d6da9e3ab42acc0a01b19d11c4d7e9766dad91afce49 libllvm22-22.1.4-hf7376ad_0.conda
c52e76b94bc891fdf2f3fa979d8cdbdf7a29298f66a86641d8a00d56e588ea3c llvm-tools-22-22.1.4-h3b15d91_0.conda
f943117edb9cd4d9c61cc972eee5a34291dc55ea7a6e9e38da104995841cbcb6 libiconv-1.18-h0cb94f2_3.conda
f8643c36b1db42ca07e0e9eeda10112b2986fc7621ac8233ff0953d47ac15bc0 libxml2-16-2.15.3-hf2a90c1_0.conda
PACKAGES
export LD_LIBRARY_PATH=$W/ref/lib
ref/bin/llvm-config --version
ref/bin/llvm-as-22 --version
ref/bin/lli-22 --version | head -4
