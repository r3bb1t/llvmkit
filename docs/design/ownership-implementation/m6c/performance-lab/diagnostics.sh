#!/usr/bin/env bash
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1
g++ -O2 counter.cpp -o "$W/counter"
"$W/counter" 2>&1
if ! test -f "$W/diag/usr/bin/valgrind";then
  curl -fsSL "https://deb.debian.org/debian/pool/main/v/valgrind/valgrind_3.24.0-3_amd64.deb" -o "$W/vg.deb"
  echo "0359e30820ccee7ee5c8d4c951ca276e3978b18f157d71bd77981de05b344907  $W/vg.deb" | sha256sum -c -
  dpkg-deb -x "$W/vg.deb" "$W/diag"
fi
cargo build --locked --release --bin speed --features rustix/use-libc
cp "$CARGO_TARGET_DIR/release/speed" "$W/rust-val"
(cd "$(cat "$W/fpath")"; cargo build --release --locked --bin speed --features rustix/use-libc)
cp "$CARGO_TARGET_DIR/release/speed" "$W/fork-val"
python3 profiles.py
