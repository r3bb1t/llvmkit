# llvmkit-ir

[![crates.io](https://img.shields.io/crates/v/llvmkit-ir.svg)](https://crates.io/crates/llvmkit-ir)
[![docs.rs](https://docs.rs/llvmkit-ir/badge.svg)](https://docs.rs/llvmkit-ir)
[![License](https://img.shields.io/crates/l/llvmkit-ir.svg)](https://github.com/r3bb1t/llvmkit#license)

LLVM IR data model in pure safe Rust.

This crate mirrors the relevant `llvm/lib/IR/` and `llvm/include/llvm/IR/`
surfaces from LLVM 22.1.4. The shipped layer includes typed IR construction,
LLVM-style function-local value-name uniquing, AsmWriter support, `ApInt` /
`ApFloat` arithmetic, `DataLayout` parsing and type-layout queries, represented
ConstantExpr construction/folding, the default ConstantFolder matching
`ConstantFolder.h` for the modeled IR surface, target-independent pure-constant
folds ported from `ConstantFold.cpp`, structural verification, shared CFG
queries, recompute-on-demand dominance, a Braun-style auto-SSA frontend
(`SsaBuilder`), a `PatternMatch.h`-style matcher DSL, and a capability-graded
new-pass-manager-inspired analysis / pass layer: a pass declares a capability
*rung* and the pipeline's output typestate is derived from it — an all-read-only
(`Inspect`) run preserves `Module<B, Verified>`, while any mutating pass yields
`Module<B, Unverified>`, so over-claiming what a pass preserves is a compile
error. A first set of built-in transforms (`DcePass`, `InstSimplifyPass`,
`SimplifyDemandedBitsPass`) ships on top of it. Raw `ModuleCore` storage stays
crate-private; public APIs use branded `Module` tokens and gate saved-handle
mutators on `&Module<B, Unverified>`.

DataLayout / TLI-dependent folds stay in the analysis-only `constant_folding`
APIs; full optimization-pipeline, bitcode, debug info, broad transform-library,
and full KnownBits / ValueTracking parity are not claimed here.

## Ids, views, and handles

This section describes the migration baseline. Follow the
[D1–D18 specification](../../docs/design/ownership-implementation/m6c/architecture.md)
for the proposed typed ID and construction boundary.

A `Module<B, S>` has no lifetime parameter. It owns its storage, is `Send`, and
can be moved into a struct, a `Vec`, or another thread — so a lifter can suspend,
change threads, and resume.

What you store are **ids**: `Copy + Send + 'static` values carrying a module tag
and an arena slot (`ValueId<B>`, `IntValueId<W, B>`, `FunctionId<R, B>`,
`GlobalId<B>`, `BlockId<R, B, Params>`, …). Declarations and value-producing
builders hand them back, and each lookup returns the same currency its `add_*`
twin does — lookups are bare nouns (`m.global(name)`, `m.function::<R>(name)`),
with `get_` reserved for the `get_or_insert_*` entry points. Resolve an id into a
short-lived borrowing **view** with `m.resolve(id)?`. Use `m.try_view(id)`
only when any failure is intentionally treated as absence.

Not everything is an id, by design. Appending a block gives you a linear,
non-`Copy` `BasicBlock` insertion token (call `.id()` for the storable
`BlockId`), and the terminator builders consume the builder by value and return
a borrowing `(BasicBlock<Terminated>, Instruction)` pair — which is what makes
a second terminator on one block a compile error.

Instruction lifecycle mutation likewise uses linear `Instruction<Attached>`
handles: erase, detach, move, and RAUW consume the handle. Copyable rediscovery
paths return `InstructionView`, and cursor-driven mutation goes through
`BlockCursor::step` on an unterminated block.

Inserting or moving *relative to* an instruction takes one more thing: a
`PlacedInstruction`, the instruction paired with the block it was in. An
instruction can be in no block at all (`InstructionView::parent` is `Option`,
as upstream's `getParent` is nullable), and `IrBuilder::position_before` /
`Instruction::move_before` / `move_after` / `insert_before` / `insert_after`
take the witness instead of a bare view, so that case cannot reach them. Mint
one with `view.placed()`, `attached.placed()` or `block.placed_instructions()?`.
The snapshot checks block liveness and owner coherence once. Each item
records historical placement. An edit refuses a subsequently detached anchor.

Phis are not written by hand. The raw `int_phi` / `fp_phi` / `pointer_phi` +
`add_incoming` pair is crate-private; author merges with **block arguments**
instead (`append_block_with_params` / `append_block_typed`, branched to with
`br_with_args` / `cond_br_with_args`), or let `SsaBuilder` discover
them for you. Inside a pass, `FnReshape::insert_phi` is the third route.

## Building types

LLVM's type constructors `assert` what may go inside a type — a vector holds
integers, floats and pointers, and has at least one lane — and an `assert` is
compiled out of a release build. llvmkit's vector constructors check instead.
`VectorType::of` / `VectorType::scalable_of` take an integer, float or pointer
handle and a lane count from `lanes::<N>()`, and cannot fail; the wrong program
does not compile. Any runtime `Type` goes through `vector_type` /
`scalable_vector_type`, which return `IrResult`:

```rust
use llvmkit_ir::{IrError, Module, VectorType, lanes};

fn main() -> Result<(), llvmkit_ir::ModuleIdExhausted> {
    let m = Module::dynamic("types")?;
    let _v4i32 = VectorType::of(m.i32_type(), lanes::<4>()); // <4 x i32>
    // `lanes::<0>()` and `VectorType::of(m.void_type(), …)` do not compile.

    let refused = m.vector_type(m.void_type(), lanes::<4>());
    assert!(matches!(refused, Err(IrError::InvalidTypeComponent { .. })));
    Ok(())
}
```

The array, struct and function-type constructors do not check their
components yet: `llvmkit-asmparser`'s `tests/type_validity.rs` lists each type
the builder makes and the parser refuses.

## Module brands

Every module carries a compile-time brand — a `'static` type that names it.
`module_new!("name")` mints a fresh one per expansion site,
`Module::branded::<B, _>` takes a brand you name, and `Module::dynamic` opts out in
favour of the runtime module tag alone. A brand you declare yourself is a
bare unit struct plus an empty impl — `ModuleBrand` requires nothing but
`'static`:

```rust
struct LiftedBin;
impl llvmkit_ir::ModuleBrand for LiftedBin {}
```

Normal users do not write the brand at handle types: builder, type, constant,
global, and block APIs infer it from the `Module` or type receiver. Two modules
with **distinct** brand types cannot exchange operands — that is a type error,
caught by Rust with no runtime check involved. Where two modules deliberately
share a brand (every `Module::dynamic` module is `DynBrand`, and a named brand
is re-issued once the previous module drops), the compile-time half cannot
apply, and the runtime module tag every id carries is the backstop:
`IrError::ForeignValueId` from `resolve` or `None` from `try_view`.
Metadata is covered on the same terms. `MetadataId<B>` and
`NamedMetadataId<B>` each carry a brand and a `ModuleId` tag, so mixing two
named brands is a type error and the same-brand case is caught at runtime.

Advanced extension APIs, such as generic pass or folder helpers, may name
`B: ModuleBrand` when they intentionally abstract over any module brand.

Use the umbrella `llvmkit` crate when you want one dependency that also exposes
the textual IR parser and shared support utilities.

## License

Apache-2.0 WITH LLVM-exception. See [`LICENSE`](LICENSE).
