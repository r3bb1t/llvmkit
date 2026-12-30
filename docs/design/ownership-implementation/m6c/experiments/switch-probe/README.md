# Pausing an LLVM switch in Rust

An isolated compiler experiment against the design under discussion at
[llvmkit 83d7b0c0](https://github.com/r3bb1t/llvmkit/commit/83d7b0c0a7b8554265d5ed3bfcd6861bfdc604d9).
Start with [the short example](examples/switch.rs). The crate models typed
control flow in a small in-memory graph. It has no llvmkit dependency and
does not generate LLVM IR.

## What the caller sees

```rust
let (selector, arg) = f.parameters();
let (fallback, fallback_body) = f.append_block::<()>()?;
let (join, body) = f.append_block::<(i64,)>()?;

let mut switch = entry.switch(&mut f, selector, &fallback)?;
switch.add_case(&mut f, 1_i32, join.incoming((arg,)))?;
body.ret(&mut f, 42)?;
fallback_body.ret(&mut f, 0)?;
switch.with_cases(&mut f, |cases| cases.add_case(2_i32, join.incoming((arg,))))?;
switch.add_case(&mut f, 3_i32, &fallback)?;
let id = switch.finish(&mut f)?;
```

The example keeps a PHI whose result is unused. It isolates the rules for
**supplying** incoming edges. The constant return does not read the PHI.

| Name | What it means in this experiment |
| --- | --- |
| `BasicBlock` | Use as a destination. Pass `&block` for a plain target or `block.incoming((value,))` for a block with one PHI. Calling `seal` closes the set of predecessors. |
| `BlockBuilder` | Finish the body with `br`, `switch` or `ret`. Each takes ownership. |
| `SwitchInst` | Keep adding constant cases across short function loans. Consume it with `finish`. |
| `BlockId`, `SwitchId` | Keep an identity for queries. An ID cannot reopen a finished object. |

LLVM C++ uses `SwitchInst::addCase(ConstantInt *, BasicBlock *)` in
`llvm/include/llvm/IR/Instructions.h`. Here a Rust integer can be known
only at runtime and still denote a concrete LLVM case constant. A function
argument of that same width is meaningful as the switch selector or an
incoming PHI value. It is rejected as the case constant.

The caller supplies a single guard for the function. There are no separate
guards for blocks, cases or loans. The [inferred types](results/hover.txt)
show the function lifetime and the relevant integer or tuple type.
`Function::with` offers a scoped alternative. `SwitchInst::cases` lends an
ordinary mutable view. `with_cases` lends the same type to a closure.
The shared helper `add_branch` in [the driver](src/main.rs) exercises both.

## What distinguishes the working model from the weaker one

A prepared destination temporarily borrows its open block. An edge that
has been attached holds only the recorded identity and arguments.
Consequently the builder can seal the block after the last attachment,
and the compiler rejects saving a pending edge, sealing, then using it.
The rejection also holds for a pending edge kept in a map or used by a
closure. Holding the open block itself in a map across loans is fine.

[The weak comparison](weak.rs) deliberately copies only the destination
ID into a pending edge. It compiles and accepts a stale destination even
though the function identities match. The negative control
`stale_target` in [check.py](check.py) tests the stronger design.

For an incremental change, `late_phi` starts with a plain destination,
adds edges and terminates the body. `add_phi::<i64>` consumes the old shape.
Future edges must provide the new type. A pending edge prepared using the
old shape cannot be used after that transition. Earlier edges remain an
explicit obligation in the graph. A failed seal returns the open destination
with the error. Supply the missing value and retry. The ordinary example
also demonstrates sealing one target while the switch remains open to others.

## Follow-up on completion

The [alternative completion method](src/completion.rs) uses the same
graph. The [new driver](examples/completion.rs) exercises the proposed
`finish` rule under the name `complete` so the earlier explicit-seal
experiment stays runnable. This is a comparison of contracts. Only the
automatic rule is proposed. See the [decision and limits](../../decisions.md#function-completion).

```sh
cargo +1.96.0 run --locked --example completion
cargo +1.96.0 test --locked --doc
cargo +stable run --locked --example completion
cargo +stable test --locked --doc
```

## Evidence

Run from the extracted directory with Python 3, rustup and the two compiler
versions. In these captures, `stable` resolves to Rust 1.101.0. If that alias
moves, pass `1.101.0` with that toolchain installed. Cargo needs the locked
dependency cached or access to the Rust registry.

```sh
python3 check.py 1.96.0
python3 check.py stable
cargo +1.96.0 run --locked --example switch
cargo +1.96.0 fmt --all -- --check
cargo +1.96.0 clippy --locked --all-targets -- -D warnings
```

- [Rust 1.96.0](results/1.96.0.txt) and [Rust 1.101.0](results/1.101.0.txt)
  report 58 accepted/rejected pairs per compiler. The script runs the graph
  driver, compiles ordinary downstream Rust files and checks each expected
  diagnostic category, plus targeted checks on diagnostic text. It also
  builds and executes the weak comparison. Generated files live under
  `target/<toolchain>/fixtures`. Representative pairs and error messages
  are archived under `results`.
- On x86-64 Linux, the measured handles in the driver each took 8 bytes.
  This says nothing about total graph storage or throughput. The simple
  implementation scans recorded cases to validate uniqueness and parallel
  edges. It uses no runtime function-identity comparison.
- Compare `SwitchInst::add_case` and `validate_case` in
  `crates/llvmkit-ir/src/instructions.rs`, `SsaBuilder::switch` in
  `crates/llvmkit-ir/src/ssa_builder.rs` and the existing
  `crates/llvmkit-ir/tests/compile_fail/open_switch_borrows_layout.rs`.
  LLVM's `Verifier::visitBasicBlock` in `llvm/lib/IR/Verifier.cpp` checks
  edge multiplicity and identical PHI values from a repeated source.

## Boundaries

- The append-only graph has a fixed signature `(i32, i64) -> i64`.
  It models empty, one-value and two-value destination signatures with
  i32/i64 values. The late transition models one PHI added to a plain
  block. It does not explore arbitrary shape changes, local SSA definitions,
  dominance, edge-defined values, dynamic widths or target-specific rules.
- `Function::finish` checks construction obligations. It is not an LLVM
  verifier. The probe does not implement full PHI instructions, dataflow,
  folding, use lists, editing, panic recovery or production publication.
  In particular it does not decide the semantics of an unreachable block
  with no predecessors and a PHI.
- Rust enforces move and borrow rules. It cannot require a caller to finish
  a builder. The ledger catches forgotten authorities. Duplicate keys,
  conflicting PHI values on parallel edges, predecessor membership and
  late missing values require runtime checks here. Choosing the wrong
  otherwise legal destination from a map is an application decision.
  Distinct blocks of equal shape have the same Rust type. A map retaining
  the precise shape must use a separate collection or explicit enum for
  blocks of different shapes.
- The model uses checked graph lookup and fallible growth. `MissingRecord`
  is a defensive storage error in this experiment. The examples' question
  marks do not imply that each corresponding production operation must
  remain fallible. Application test code uses assertions and ordinary maps.
- The experiment forbids unsafe code in its own Rust sources. Its external
  `generativity` 1.2.1 guard macro uses unsafe operations internally. A
  caller-created guard bounds the lifetime of a stored worklist. An owner
  mismatch can produce an indirect lifetime diagnostic at the guard.
  The experiment does not decide the final library dependency or names.
