# llvmkit

[![crates.io](https://img.shields.io/crates/v/llvmkit.svg)](https://crates.io/crates/llvmkit)
[![docs.rs](https://docs.rs/llvmkit/badge.svg)](https://docs.rs/llvmkit)
[![License](https://img.shields.io/crates/l/llvmkit.svg)](https://github.com/r3bb1t/llvmkit#license)

llvmkit is an independent, pure-Rust reimplementation of [LLVM](https://llvm.org/).
Its long-term goal is a complete LLVM replacement. Today it can lex, parse,
build, verify, analyze, transform, and print textual LLVM IR. Bitcode support
is still ahead. The build and runtime are independent of `libLLVM`.

## Status

The source tree targets LLVM 22.1.4 (`llvmorg-22.1.4`). This guide describes the
unreleased workspace API. For published versions and milestones, see the
[release roadmap](ROADMAP.md).

- **Textual IR.** Parse compiler-produced `.ll`, construct typed IR, verify
  it, and print it with `Display`. Coverage and known differences are tracked
  in the [fixture inventory](docs/fixture-coverage.md) and
  [divergence ledger](docs/divergences.md).
- **Analyses.** Query the CFG, dominators, KnownBits, demanded bits, aliasing,
  MemorySSA, the eager call graph, and global memory effects. See the
  [pass and analysis guide](docs/pass-authoring.md) for entry points and scope.
- **Transforms.** Run scalar cleanup and load elimination through the Rust
  API, and registered passes through textual module and function pipelines.
  Full LLVM optimization pipelines, bitcode, and code generation remain
  ahead. See the [roadmap](ROADMAP.md) and [open work](docs/future-work.md).

## Quick Start

Parse, verify, and print a module with the umbrella crate:

```rust
use llvmkit::asmparser::parse_dynamic;
use llvmkit::ir::IrResult;

fn main() -> IrResult<()> {
    let source = "define i32 @answer() { ret i32 42 }";
    let module = parse_dynamic(source).expect("sample parses").verify()?;
    print!("{module}");
    Ok(())
}
```

Build the equivalent IR using a typed function and a builder:

```rust
use llvmkit::ir::{IrBuilder, IrResult, Linkage, module_new};

fn main() -> IrResult<()> {
    let mut module = module_new!("demo")?;
    let mut layout = module.layout_token();
    let context = layout.module();
    let function = layout.globals().add_typed_function::<i32, (), _>("answer", Linkage::External)?;
    let entry = context.resolve(function)?.append_basic_block(&mut layout, "entry")?;
    IrBuilder::at_end(&mut layout, entry)?.ret(42i32)?;
    print!("{}", module.verify()?);
    Ok(())
}
```

### Same-module safety

`Module<B, S>` owns its storage. The brand `B` distinguishes modules at compile
time, and the state `S` distinguishes unverified modules from verified ones.
Builders return storable IDs for values. Resolve an ID with `module.resolve(id)?`
or use `module.try_view(id)` for a presence check when you need a borrowing view.

Use `module_new!` for a local brand, `Module::branded` for a brand you can name
in a signature, or `Module::dynamic` and `parse_dynamic` when the set of modules
is known only at runtime. Modules that share a brand are distinguished by a
runtime module tag. See [the ownership and capability model](docs/type-safety-vs-llvm.md).

### More examples

Browse [IR-only examples](crates/llvmkit-ir/examples) and examples combining
parsing, IR construction, and passes under [the umbrella crate](llvmkit/examples).
Each project has a Cargo manifest and a README. Run the commands below from
the workspace root.

| Learn to | Run |
|---|---|
| [Parse and print a file](llvmkit/examples/parse_file/README.md) | `cargo +1.96.0 run --locked -p parse_file -- llvmkit/examples/parse_file/fixtures/parser_demo.ll` |
| [Build calls with Rust-typed signatures and struct fields](crates/llvmkit-ir/examples/derived_struct_function/README.md) | `cargo +1.96.0 run --locked -p derived_struct_function` |
| [Use typed local variables in SSA](crates/llvmkit-ir/examples/factorial_auto_ssa/README.md) | `cargo +1.96.0 run --locked -p factorial_auto_ssa` |
| [Build typed vectors and arrays](crates/llvmkit-ir/examples/typed_vector_array/README.md) | `cargo +1.96.0 run --locked -p typed_vector_array` |
| [Write a pass and query alias analysis](llvmkit/examples/authored_pass/README.md) | `cargo +1.96.0 run --locked -p authored_pass` |
| [Query a function and its callees for global memory effects](llvmkit/examples/global_memory_effects/README.md) | `cargo +1.96.0 run --locked -p global_memory_effects` |
| [Scan for possible POSIX worker races](llvmkit/examples/posix_race_scan/README.md) | `cargo +1.96.0 run --locked -p posix_race_scan -- llvmkit/examples/posix_race_scan/fixtures/workers.ll` |
| [Spill an invoke result or clone a loop](crates/llvmkit-ir/examples/checked-transforms/README.md) | `cargo +1.96.0 run --locked -p checked-transforms -- spill-invoke` or `cargo +1.96.0 run --locked -p checked-transforms -- clone-loop` |

For the Rust struct schema API, see the [IrStruct guide](docs/ir-struct-derive.md).
For users coming from inkwell, see the [migration guide](docs/inkwell-migration.md).

## Built-in Analyses and Custom Passes

Write new passes as ordinary Rust functions. A handler's typed parameters
declare what it needs. In this example, the adapter prepares the cached
dominator tree before it calls the handler:

```rust
use llvmkit::asmparser::parse_dynamic;
use llvmkit::ir::{
    Analyses, Dominators, DynBrand, FunctionView, IrResult, inspect_function, run_function_pass,
};

fn report_entry(function: FunctionView<'_, DynBrand>, dominators: Dominators<'_, DynBrand>) {
    if let Some(entry) = function.entry_block() {
        println!("entry reachable: {}", dominators.result().is_reachable_from_entry(entry));
    }
}

fn main() -> IrResult<()> {
    let module = parse_dynamic("define i32 @answer() { ret i32 42 }")
        .expect("sample parses")
        .verify()?;
    let function = module.function::<i32>("answer")?.expect("sample defines @answer");
    let mut analyses = Analyses::new();
    run_function_pass(inspect_function(report_entry), module, function, &mut analyses)?;
    Ok(())
}
```

Use a read-only handler for inspection, an inspect-then-edit adapter to apply
a plan made of owned data, or an iterative adapter to query again after an
edit. The driver derives analysis invalidation and the returned module's
verification state from the pass's capabilities and observed edits. See the
[pass and analysis guide](docs/pass-authoring.md) for runnable examples,
textual pipelines, and the underlying trait API.

## Project Structure

| Crate | Role |
|---|---|
| `llvmkit` | Umbrella with `ir`, `asmparser`, `transforms`, and `support` modules |
| `llvmkit-ir` | IR, builder, printer, verifier, analysis and pass infrastructure |
| `llvmkit-asmparser` | LLVM assembly lexer and parser |
| `llvmkit-transforms` | Optimization passes and textual pipeline construction |
| `llvmkit-support` | Source locations and related utilities |
| `llvmkit-macros` | `Branded` and `IrStruct` derives |
| `llvmkit-tablegen` | Build-time intrinsic table generation |

See the [documentation index](docs/README.md), [contributor rules](AGENTS.md),
and [upstream test provenance](UPSTREAM.md).

## Design Principles

- **Track LLVM's behavior.** The Rust port aims to match upstream observable
  behavior on a per-file basis. Disagreements are bugs unless explicitly
  documented as Rust-side improvements.
- **Make invalid IR unrepresentable.** LLVM often relies on runtime checks;
  `llvmkit` pushes those distinctions into the Rust type system whenever the
  modeled surface can support it.
- **No FFI, no `bindgen`, no `llvm-sys`.** All functionality is implemented in
  Rust. Nothing links against `libLLVM`.
- **Safe Rust only.** Every workspace crate uses `#![forbid(unsafe_code)]`.
- **One concept, one representation.** CFG queries, dominance, analysis
  invalidation, and pass sequencing live in dedicated modules instead of being
  reimplemented ad hoc in verifier or examples.

## Type-Safety Doctrine

These principles summarize the [published D1–D11 baseline](https://github.com/r3bb1t/llvmkit/blob/036b399c/README.md#type-safety-doctrine)
with the approved D10 clarification. The
[D1–D18 specification](docs/design/ownership-implementation/m6c/architecture.md) is the proposed migration
reference, including the approved D7 and D10 clarifications.
[D18](docs/design/ownership-implementation/m6c/architecture.md#d18-panic-freedom-across-safe-calls)
is mandatory for contributors. Existing API coverage remains incomplete.
See [Type Safety: llvmkit vs. LLVM C++](docs/type-safety-vs-llvm.md) for worked
examples that map common LLVM C++ failure modes to Doctrine IDs and compile-fail
locks.

- **D1. State machines are typestates.** If a value has more than one
  operational state, those states are distinct types.
- **D2. Linear-typed handles for irreversible operations.** Irreversible
  actions consume `self` on non-`Copy` handles.
- **D3. Keep values in their semantic family.** Public APIs must not expose
  a reusable arbitrary LLVM value or universally resolvable value ID, even
  by combining traits, conversions, projections or classified access.
  Allow explicit omission of a static dimension within a family or projection
  to a particular role. Preserve the identity, exact runtime type and
  applicable relationships on the typed path. Optional owner-aware keys
  support equality and hashing only. They grant no resolution, narrowing,
  operand or editing authority.
- **D4. Preserve established operand and result relationships.** Reject
  statically incompatible inputs at compile time wherever Rust can express
  the constraint. Check missing premises at their first boundary. A common
  dynamic marker alone proves no equality. Carry established facts through
  helpers, folding, insertion, observation and typed IDs. Never require
  narrowing to recover an operation's known result. Distinguish the result
  from insertion and give effect-only operations no invented SSA result.
- **D5. Operand registration is structural.** Use-list and operand traversal
  updates live in one exhaustive place per construction / mutation primitive.
- **D6. Preserve shape components independently.** Keep known elements,
  counts, fixed or scalable form, field paths, address spaces, nominal
  identities and signature relationships even when another dimension is
  dynamic. Preserve order and corresponding arguments in heterogeneous
  schemas. An opaque pointer supplies no implicit pointee.
- **D7. Cross-module mixing is rejected.** Every handle, id, and builder carries
  the owning module's brand — a `'static` *type* parameter `B`. Two modules with
  **distinct** brand types cannot exchange operands: that is a type error, caught
  at compile time, with no runtime check involved. A process-global registry
  admits at most one live `Module` per brand. Named construction can refuse an
  in-use or retired brand. Every constructor reserves a unique runtime tag
  and reports exhaustion if the last tag has already been issued.
  Where two modules deliberately **share** a brand type — every
  `Module::dynamic` module is `DynBrand`, and a named brand is re-issued after
  the previous module drops — the compile-time half cannot apply, and a mix-up
  is instead caught at the arena boundary by the runtime `ModuleId` tag every id
  carries (`IrError::ForeignValueId`). Compile-time separation is the guarantee;
  the runtime tag is the backstop that keeps the erased case sound rather than
  silently miscompiling. See [Same-module safety](#same-module-safety).
  **Metadata is included.** It used to be the one currency outside D7 — a bare
  arena index with neither a brand nor a tag, so an in-range node from another
  module mis-resolved silently. Since 0.0.4 the public currency is
  `MetadataId<B>`, which carries both halves like every other id: a mix-up
  across named brands is a compile error, and within one brand it is
  `IrError::ForeignMetadataId`. `IrError::UnknownMetadataSlot` now reports only
  a *native* id whose slot is out of range.
  Apply admission before local lookup throughout the implementation,
  including function-local queries. Moving an owner preserves identity.
  A distinct cloned object gets a fresh identity. Erasure and slot reuse
  must never redirect an old ID or comparison key to another object.
- **D8. Verified guarantees are explicit.** Verification consumes an
  unverified token and produces `Module<B, Verified>`. A pass pipeline's
  output typestate is *derived* from its members' capability rungs: an
  all-read-only (`Inspect`) run preserves that verified state at the type level,
  while any mutating pass returns `Module<B, Unverified>`, so their output
  must be verified again before another verified-only pipeline can consume it.
- **D9. Iteration safety is structural.** Mutating-while-iterating uses
  dedicated cursor APIs rather than relying on caller discipline.
- **D10. Preserve LLVM semantics.** Safe Rust construction must respect
  LLVM's structural and semantic rules. Valid IR may still have undefined
  execution for some inputs. A frontend models its own traps. LLVMKit must
  preserve defined behavior during transformation. D18 governs host panics.
- **D11. Tests and fixtures are ported, not invented.** A test's expectations
  come from an upstream unit test, verifier fixture, or assembler fixture —
  never from an oracle computed by another route, which would test the
  derivation instead of LLVM's answer — and its source is recorded in
  [UPSTREAM.md](UPSTREAM.md) in the commit that adds it. A genuinely
  llvmkit-specific test (an internal representation choice, a parse/print
  idempotence law, a compile-fail lock) is legitimate, but its row has to *say*
  it has no upstream counterpart rather than implying one.
  **Coverage of the existing suite is a ratchet, not a finished job:** tests
  predating the registry are listed in
  `crates/llvmkit-ir/tests/fixtures/upstream_provenance_debt.txt`, and
  `tests/upstream_registry_drift.rs` fails when a test has neither a row nor a
  line there — so the debt can be paid down but never grown. A line in that
  file means missing *provenance*, never "no upstream counterpart". The fixture
  and runtime paths do not depend on `orig_cpp`.

**Migration status.** D3, D4, D6 and the internal scope of D7 are design
requirements. The current API still exposes universal values and has
[documented gaps](docs/design/ownership-implementation/m6c/erasure/README.md).
See the [open production findings](docs/design/ownership-implementation/m6c/production-findings.md). LLVMKit supplies general IR contracts. Frontend policies,
machine semantics and application state layouts belong to consumers.

## References

- [LLVM Project](https://llvm.org/)
- [LLVM Language Reference](https://llvm.org/docs/LangRef.html)
- [Using the New Pass Manager](https://llvm.org/docs/NewPassManager.html)
- [Writing an LLVM New PM Pass](https://releases.llvm.org/22.1.0/docs/WritingAnLLVMNewPMPass.html)
- [LLVM 22.1.4 release](https://github.com/llvm/llvm-project/releases/tag/llvmorg-22.1.4)

## License

This project is a derivative work of the [LLVM Project](https://llvm.org/) and
is licensed under the [Apache License v2.0 with LLVM Exceptions](LICENSE)
(`Apache-2.0 WITH LLVM-exception`) — the same license LLVM ships under.
