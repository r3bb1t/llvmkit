#!/usr/bin/env bash
set -euo pipefail
name=$1;shift
if [[ $name != kit ]];then
 dir=$P/$name/docs/design/ownership-implementation/m6c/pass-lab
 mkdir -p "$dir" "$dir/../performance-lab/src"
 cp Cargo.toml Cargo.lock bench.rs "$dir/"
 cp ../performance-lab/src/timer.rs "$dir/../performance-lab/src/"
 cd "$dir"
fi
for m in "$@";do
 options=()
 fmt=$m
 if [[ $m == val ]];then fmt=release;options=(--features rustix/use-libc);fi
 if [[ $m == native ]];then export RUSTFLAGS=-Ctarget-cpu=native;else unset RUSTFLAGS;fi
 cargo build --locked --profile "$fmt" -j2 "${options[@]}"
 cp "$CARGO_TARGET_DIR/$fmt/passlab" "$P/$name-$m"
done
