#!/usr/bin/env bash
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1 LK_ABLATION=7 CARGO_TARGET_DIR="$W/gtest" CARGO_BUILD_JOBS=1
lab=$(pwd)
review=$(dirname "$(cat "$W/fpath")")/consumer-review
mkdir -p "$review/evidence"
cp ../consumer-review/{real.py,current.rs,resumption.rs,oracle.py} "$review/"
cp ../consumer-review/evidence/*.ll "$review/evidence/"
cd "$W/copy"
cargo test --locked --release -p llvmkit-ir --lib --test typed_edit_surface --test ssa_publication --test derived_struct_schema --test builder_typed_call --test address_space_pointers --test instruction_typed_operands --test function_declaration_authority --test semantic_integer_instructions --test builder_typed_memory --test ssa_builder
cd "$review"
python3 real.py
cd "$lab"
for k in 0 1 2 4 7 8; do
  echo "policy $k"
  LK_ABLATION=$k python3 validate.py rust-native fork-native isolate
done
python3 validate.py llvm-native fork-native joint
