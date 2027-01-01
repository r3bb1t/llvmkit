# Where a value can escape

Snapshot of production at d16a033b. Use the commands below to get the
per-symbol inventory. The [grouped index](surface.md) is ready to read. Counts describe tool results, not independent defects.

## What a consumer actually gets

[baseline.rs](examples/baseline.rs) compiles against the production crate.
One integer constant travels by three paths, through the sealed
`IsValue::as_erased`, through the hidden `IntoErasedValue::into_erased_value`
and through `<ValueId<B> as ViewIn<'m,B>>::View<Mutable>`. The latter
normalizes to the same universal view. The ID can be resolved again.
Changing visibility in the guide or removing the obvious inherent method
would leave the other paths.

A surprising compiler control is [private.rs](private.rs) plus the
[external consumer](supertrait.rs). The external generic caller invokes
`x.raw()` when it imports only the public subtrait. A private module
containing a public supertrait does **not** suffice to hide its methods.
Keep a seal empty. Put privileged lowering in a separate internal operation
or require an unforgeable private argument. Compare `CallArgs::lower`
(which takes CrateOnly) with the callable hidden conversion above. A
matching rustdoc row by itself does not prove reachability.

### Definition and reference evidence

Run `python3 symbols.py` from this directory with the 1.96.0 rust-analyzer
component, or `python3 symbols.py --cli` with the Cloud ra helper. The
latter was measured at d16a033b (research-only changes outside the workspace).
LSP result locations, including declaration locations where returned,
are sensitive to enabled targets and macro expansion.

| Symbol | Reference locations | Implementation locations queried |
| --- | ---: | ---: |
| Value | 2085 | |
| ValueId | 254 | |
| IsValue | 101 | 22 |
| IntoErasedValue | 124 | 24 |
| IsValue::as_erased | 78 | |
| GepPointerId::as_value_id | 7 | |
| Use::erased_operand | 9 | |
| ValueSlot | 1387 | |
| Type | 1152 | |

Go-to-definition resolves factorial's `n.as_erased()` to the *inherent*
IntValue method, separate from the trait count. DCE resolves to Use in
use.rs. Hover and `ra types crates/llvmkit-transforms/src/scalar/dce.rs`
show `pending: Vec<ValueId<B>>`, `queued: HashSet<ValueId<B>>`,
`attached` taking a ValueId and a read-only InstructionView after
resolution. The label in the IR crate root for ValueId resolves to a
macro invocation in value_id.rs. LSP returns source locations even for
an impl generated for multiple types.

### Expanded public signature inventory

From repo root on d16a033b with this lab present, use a disposable target
or your usual Cargo cache. The unstable option is for rustdoc inspection
only. No program depends on nightly features.

```sh
tool=docs/design/ownership-implementation/m6c/erasure/inventory.py
out=$(mktemp -d)
for mode in public hidden; do
  flag=
  if test "$mode" = hidden; then flag=--document-hidden-items; fi
  CARGO_PROFILE_DEV_DEBUG=0 RUSTC_BOOTSTRAP=1 cargo +1.96.0 rustdoc --locked \
    --lib -p llvmkit-ir -- -Z unstable-options --output-format json $flag
  python3 "$tool" "${CARGO_TARGET_DIR:-target}/doc/llvmkit_ir.json" > "$out/$mode.tsv"
done
for crate in asmparser transforms; do
  CARGO_PROFILE_DEV_DEBUG=0 RUSTC_BOOTSTRAP=1 cargo +1.96.0 rustdoc --locked \
    --lib -p "llvmkit-$crate" -- -Z unstable-options --output-format json --document-hidden-items
  python3 "$tool" "${CARGO_TARGET_DIR:-target}/doc/llvmkit_$crate.json" > "$out/$crate.tsv"
done
python3 "$(dirname "$tool")/surface.py" "$out/public.tsv" "$out/hidden.tsv" \
  "$out/asmparser.tsv" "$out/transforms.tsv" > "$out/surface.md"
cut -f1-4 "$out/hidden.tsv" | sort | uniq -c
awk -F '\t' '$1 ~ /^Value(Id)?$/ && $3=="output" {print $5,$6}' "$out/hidden.tsv" | sort -u
git grep -nE '\b(Value(Id|Slot)?|IsValue|IntoErasedValue|as_erased|to_erased|as_value_id|erased_operands?|erase_shape|from_value_unchecked|slot_trusting_same_module)\b' d16a033b -- 'crates/**/*.rs' 'llvmkit/**/*.rs' > "$out/lexical"
```

Each TSV row records target, item kind, position, file, containing impl
or trait where available, and member. A target is counted once per
position in a signature, including nested types, matched by resolved
definition ID. Excludes synthetic and blanket impl headers. Separate
fields from their container by inspecting the source. Generic Self,
aliases, downstream crates, macro inputs and indirect trait implications
need the complementary symbol and source walks. All figures in this table
are stderr from the preceding commands, production d16a033b.

| Target | Normal inputs / outputs | With hidden inputs / outputs | Other signal including hidden |
| --- | --- | --- | --- |
| Value | 288 / 266 | 341 / 337 | 33 trait positions, 10 other positions |
| ValueId | 34 / 50 | 34 / 50 | 9 other positions |
| IntoErasedValue | — | — | 76 function or impl bounds, 38 trait positions |
| IsValue | — | — | 7 bounds, 22 trait positions |
| Type | 106 / 174 | 165 / 210 | 30 trait positions |

The TSV is a work queue. In particular a TryFrom *consumes* a universal
view. Removing it without a replacement classification route would
strand callers. A method whose name includes “erased” may instead
remove only a schema. Read its normalized output.

## Audit by path

Paths below are relative to crates/llvmkit-ir/src unless qualified.

| Entry | Where universality comes back | Required distinction |
| --- | --- | --- |
| lib.rs and llvmkit umbrella | re-exports, type aliases, inferred returns, generic trait bounds | An unnameable return can still be stored or passed on. Check inferred callers too. |
| value.rs, value_id.rs | inherent and trait `as_erased`, `Value::id`, `read_only`, resolver, ViewIn, TryFrom for scalar, aggregate, GEP, function, block, constant and instruction views | Authority restriction alone leaves the full category domain. A typed view's as_dyn can instead keep its family. |
| instruction.rs, instructions.rs, use.rs | `to_erased`, `erased_operands`, store value, select arms, compare operands, cast sources, callee, args, pad inputs, PHI incomings and removal, `Use::{user,operand_id,erased_operand}` | Classification establishes roles. Expose the user as instruction and preserve operand and result relations within a role. |
| access_schema.rs, dynamic_pointer_value.rs, gep_access.rs, value_id.rs | schema ID as_erased, erase_schema then GepPointerId::as_value_id, internal erase_shape | A lost frontend layout still leaves pointer shape, address space and exact LLVM identity. |
| ir_builder.rs, function_signature.rs, element.rs | BlockWithParams, `*_dyn`, CallBuilder::arg, IntoCallArg::Operand, CheckedCallArg tuple field, SelectArm lowering, StaticVecElem::Value bound | Follow the *selected impl*. FunctionParam::Value can be precisely typed. A projection name alone tells little. |
| Constant and folder APIs, pattern matching | as_value/as_erased, dyn fold hooks, field projections, MValue's Matcher::Bindings | Distinguish “any constant”, “a fold result of this exact operation” and “whatever matched”. |
| metadata.rs, analysis/{call_graph,memory_ssa,value_tracking/*}.rs | DebugMetadataOperand::Value, arguments, edge site, instruction, select-pattern lhs/rhs, pointer-analysis fields | A site often just needs an instruction ID. A debug record can require real heterogeneous payloads. |
| transforms/utils/instruction_worklist.rs, region_clone.rs, ssa_repair.rs, phi_insertion.rs, phi_check.rs, cfg_edit_plan.rs | queue, mapping, replacement, inserted PHIs, diagnostics and incoming IDs | Separate identity, definition, bound replacement and edge arguments. Audit errors and public fields too. |
| pass_context.rs and analysis/demanded_bits.rs | erased_operand for current edits, width queries and analysis | Need fresh role targets or an integer/shape projection. Do not turn a snapshot into authority. |
| llvmkit-asmparser and hidden parser-facing methods | forward refs, metadata-as-value, deferred narrowing, PHI wiring | A separate crate is a public caller too. Require restricted input roles. A hidden blanket “parser token” distributed publicly would reopen the same hole. |
| value.rs, value_id.rs, instruction.rs, ir_builder.rs | ValueSlot, ValueKindData, from_parts, from_value_unchecked, trusted slot access, projection to cells | Search for reconstitution as well as erasure. An arena index alone justifies neither shape nor authority. |

The additional rustdoc commands above on d16a033b find Value returns in
AsmParserContext::instruction_at and instruction_at_range. Use a typed
instruction observation there. The transforms TSV has no direct target
mentions within this query's scope despite DCE's inferred use internally.
See also `git grep -nE 'Value(Id)?|as_erased|to_erased' d16a033b -- llvmkit/examples/posix_race_scan/src`.
The race example stores an instruction as ValueId, resolves a mutex
argument to a global and passes a pointer through erasure to compute a
base and offset. These need an instruction identity, a direct global
projection and a pointer-specific query respectively. The public
re-export in llvmkit/src/lib.rs propagates those surfaces.

Explicit conversions include From of Argument, Constant, typed constant
families, SymbolDeltaValue, InlineAsm and even a consumed attached
Instruction to Value. Audit their generated Into implementations too.
A direct conversion and an associated type can defeat a purely lexical
test for `as_erased`.

External pressure is real. At bin_lift 63be22cb on feature-2/redesign-api,
`git grep -n 'type Value\|Self::Value' 63be22cb -- crates/lift-{core/src/ir,llvmkit/src/builder}.rs`
shows one backend-wide associated value. A downstream trait can erase its own
distinctions even when LLVMKit preserves them. Give a new backend trait a
family of results or a finite source-domain sum. Do not bake CPU registers
into LLVMKit. See the [previous consumer study](../emission/refine/session.md).

## Compile the controls

```sh
cargo +1.96.0 run --locked --example baseline
out=$(mktemp -d)
rustc +1.96.0 --edition 2024 --crate-name issuer --crate-type lib private.rs --out-dir "$out"
rustc +1.96.0 --edition 2024 supertrait.rs --extern issuer="$out/libissuer.rlib" --out-dir "$out"
"$out/supertrait"
```
