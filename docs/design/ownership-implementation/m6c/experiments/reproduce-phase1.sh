#!/usr/bin/env bash
# Run from the repository root with Rustup's 1.96.0 toolchain.
# Pass a new directory with room for an isolated Cargo metadata build.
set -euo pipefail

source_revision=ee05047b315a89e1fff16cbe98c0cae0296628b6
evidence="$PWD/docs/design/ownership-implementation/m6c"
mkdir -- "${1:?supply a new output directory}"
output=$(cd -- "$1" && pwd)
mkdir -- "$output/source" "$output/recovery"
git archive "$source_revision" | tar -xf - -C "$output/source"
tar -xzf "$evidence/recovery.tar.gz" -C "$output/recovery"
rustc +1.96.0 -Vv | tee "$output/rustc.log"
cargo +1.96.0 -V > "$output/cargo.log"
export CARGO_TARGET_DIR="$output/target"
export CARGO_PROFILE_TEST_DEBUG=0
(
    cd -- "$output/source"
    cargo +1.96.0 check --locked --offline --jobs 2 -p llvmkit-ir --lib --all-features
) 2>&1 | tee "$output/check.log"

deps="$CARGO_TARGET_DIR/debug/deps"
artifacts=("$deps"/libllvmkit_ir-*.rmeta)
test "${#artifacts[@]}" = 1 && test -s "${artifacts[0]}"
sha256sum "${artifacts[0]}" > "$output/artifact.sha256"
compile() {
    local output_name=$1
    shift
    rustc +1.96.0 --edition 2024 --crate-name "$output_name" --emit metadata \
        -L "dependency=$deps" --extern "llvmkit_ir=${artifacts[0]}" \
        -o "$output/$output_name.rmeta" "$@" > "$output/$output_name.log" 2>&1
}
reject() {
    local test_name=$1 diagnostic=$2
    shift 2
    if compile "$test_name" "$@"; then
        printf 'unexpected compilation success for %s\n' "$test_name" >&2
        exit 1
    fi
    grep -F -- "$diagnostic" "$output/$test_name.log"
}
prior="$output/recovery/prior-variance"
fixture="$evidence/experiments"
sed '/allow(coherence_leak_check)/d' "$prior/probe.rs" > "$output/probe-default.rs"

compile probe --crate-type lib "$prior/probe.rs"
compile variance_default --crate-type lib "$output/probe-default.rs"
grep -F 'warning: conflicting implementations' "$output/variance_default.log"
reject variance_deny 'error: conflicting implementations' --crate-type lib -D warnings "$output/probe-default.rs"
compile nominal --crate-type lib -D warnings "$fixture/nominal.rs"
reject nominal_control 'error[E0308]' --crate-type lib -D warnings --cfg invariant_control "$fixture/nominal.rs"
cat "$prior/probe.rs" "$fixture/variance-runtime-main.rs" > "$output/variance-runtime.rs"
compile variance_runtime -D warnings "$output/variance-runtime.rs"
bash "$evidence/feasibility.sh" | tee "$output/feasibility.log"
