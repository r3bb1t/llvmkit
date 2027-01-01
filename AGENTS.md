# Repository Guidelines

This file is the binding contributor reference for API design, LLVM ports,
testing, and commits. [CLAUDE.md](CLAUDE.md) is a short entry point to these
rules and the current guides.

## Project Overview

`llvmkit` is an independent, pure-Rust reimplementation of LLVM. Its long-term
goal is a complete LLVM replacement. The build and runtime are independent of
`libLLVM` and `llvm-sys`.

Priorities for the current IR development program:

1. **Read and write LLVM IR** (textual `.ll` first, bitcode later) with idiomatic Rust I/O traits.
2. **Provide an `IRBuilder` analog** (llvmkit's `IrBuilder`) for programmatic IR construction.
3. **Mirror LLVM's logic exactly**, using the C++ source under `orig_cpp/` as the canonical reference for behavior.
4. **Make invalid IR unrepresentable** at the type level wherever LLVM uses runtime checks. Where C++ forces `if (v->getType()->isFloatTy())`, Rust should expose a sum type whose variants already encode the answer.

Pass and analysis infrastructure, textual module and function pipelines, and
built-in transforms such as `dce()`, `InstSimplifyPass`, and
`simplify_demanded_bits_pass()` are in-tree. Broader optimization coverage, loop
and CGSCC pass managers, and bitcode remain future work. Code generation,
target backends, object emission, and linking are unscheduled.

**Python and Java bindings to `llvmkit` are planned.** Keep the conditions
that make wrappers possible. Storable types have no lifetime, owned entry
points are available without closures, wrapper modules can use `DynBrand`,
and handle or ID misuse yields an `IrError` or a deterministic panic.

## Project Status

The repo is a Cargo workspace at the repo root, at **0.0.4** (unreleased),
tracking LLVM 22.1.4.

### The handle model — read this before writing new API

- `Module<B: ModuleBrand, S = Unverified>` has **no lifetime parameter**. It
  owns its storage (`Box<ModuleCore>`), is `Send` — the brand rides as
  `PhantomData<fn(B) -> B>`, so even a `!Send` brand type leaves the module
  `Send` — and can be moved into a struct, a `Vec`, or another thread. `S` is
  the verification typestate (`Unverified` / `Verified`).
- A module's identity is the brand *type*:
  `pub trait ModuleBrand: 'static {}`. It is **unsealed** — users declare their
  own — and demands nothing of the type: a brand is a bare unit struct.
  `'static` is the only bound, and only because the uniqueness registry keys
  brands by `TypeId`. A user-declared brand is two lines:

  ```rust
  struct LiftedBin;
  impl llvmkit_ir::ModuleBrand for LiftedBin {}
  ```

  It carried `Copy + Debug + Eq + Hash` until the 0.0.4 freeze, not because
  anything called those methods on a brand but because the brand-generic
  containers used std `#[derive]`, which bounds every type parameter whether or
  not a field uses it. **Those containers now use `#[derive(Branded)]`** from
  `llvmkit-macros`: identical impls with the item's generics copied verbatim
  and no inferred bounds. When you add a branded type, derive `Branded`, not
  the std traits — a std derive silently reintroduces the bounds the brand no
  longer satisfies, and the compiler will point at the *use* site, not yours.

- Three ways to make a module, all returning an owned value:
  `module_new!("name")` (emits the struct above under an unnameable name, one
  fresh brand per expansion site), `Module::branded::<B, _>(name) ->
  Result<Module<B, Unverified>, BrandError>` (named brand; a process-global
  registry admits at most one live module per brand — `BrandError::InUse`, and
  `branded_once::<B>` retires it permanently — `BrandError::Retired`. The claim
  returns `BrandError`, not `IrError`: it produces exactly those two outcomes,
  and declaring 56 forced its one consumer to write a catch-all it filled with
  an invented I/O error), and
  `Module::dynamic(name) -> Module<DynBrand, Unverified>` (infallible,
  registry-exempt, many live modules legal). None of the three is
  closure-scoped; the one closure-shaped entry left is the parser's
  `parse_assembly*` family (see **Generic I/O via traits** below), and
  `parse_dynamic` / `parse_into` are its owned twins.
- **Ids** are the storable currency: `Copy + Send + 'static`, payload private,
  carrying `(ModuleId, slot)`. `ValueId<B>`, `IntValueId<W, B>`,
  `FloatValueId<K, B>`, `PointerValueId<B>`, `FunctionId<R, B>`, `GlobalId<B>`,
  `BlockId<R, B, Params>`, and the instruction ids.
- **Views** are the ephemeral borrowing layer: `m.view(id)` (deterministic
  panic on a foreign tag or absent slot) and `m.try_view(id)` (`None`). Views
  are never stored.
- **A view carries a capability.** Most borrowing handles — `ModuleRef<'ctx, B,
  C>`, `Value`, `IntValue`, `Type`, `IntType`, `BasicBlock`, `InstructionView`,
  `FunctionValue`, `GlobalVariable`, … — take a trailing `C: Capability =
  Mutable` (`capability.rs`). `Mutable` is what `&Module<B, Unverified>` mints;
  `ReadOnly` is what a `Module<B, Verified>`, a `ModuleView`, or a read-only
  pass context mints. A mutator is bounded `C: CanMutate` (only `Mutable`
  implements it), so mutating through a verified module's handle is a type
  error rather than a convention. Ids carry no capability: `Module::view`
  returns `I::View<S::Capability>` and `ModuleView::view` returns
  `I::View<ReadOnly>`, so the module an id is viewed through decides it. A
  spelling that omits `C` means `Mutable`, which is why signatures in this file
  write `IntValue<'ctx, W, B>`; the linear lifecycle handle
  `Instruction<'ctx, S, B>` has no `C` and is `Mutable` only.
- **Layout edits borrow the layout token.** Builders and operations that move
  or remove instructions borrow `&mut LayoutToken`. `PlacedInstruction`
  witnesses that the anchor was placed when observed. Insertion and movement
  check the anchor's current placement again. See the
  [layout design](docs/design/layout-token-design.md).
- Declarations and **value-producing** builders return ids —
  `Module::add_global -> IrResult<GlobalId<B>>`,
  `int_add -> IrResult<IntValueId<W, B>>`,
  `call -> IrResult<TypedCallInstId<Ret, B>>`. **Not every builder does:**
  block appenders mint linear `!Copy` handles
  (`FunctionValue::append_basic_block -> BasicBlock<'ctx, R, Unterminated, B>`;
  `IrBuilder::append_block_with_params -> IrResult<BlockWithParams<'ctx, R, B>>`,
  a `(block, params)` pair) — reach the storable `BlockId` via `.id()`, since no
  API hands one back directly. Terminator builders consume the builder by value
  and return borrowing handles, not ids: `br` / `cond_br` /
  `ret` yield `TerminatedBlockInst<'ctx, R, B>`, the type alias for
  `(BasicBlock<'ctx, R, Terminated, B>, Instruction<'ctx, Attached, B>)`.
  Constructors that create in no block return linear handles too, since what
  they make must be inserted or discarded exactly once:
  `CallInst::create_detached` / `InvokeInst::create_detached` and every
  `CallBase::with_operand_bundles` yield `DetachedCallSite<'ctx, C, B>`, the
  alias for `(Instruction<'ctx, Detached, B>, C)` with `C` the typed view, and
  `BasicBlock::create_orphan` yields a `BasicBlock<'ctx, Dyn, Unterminated, B>`.
- Lookups are bare nouns (C-GETTER — no `get_` prefix), and each returns the
  same currency its `add_*` twin does:
  `global -> Option<GlobalId<B>>`, likewise `alias` / `ifunc`,
  `function_dyn -> Option<FunctionId<Dyn, B>>`, and
  `function::<R> -> IrResult<Option<FunctionId<R, B>>>` (a signature
  mismatch stays `IrError::ReturnTypeMismatch`, never a widened id). All are
  state-generic and take `&self`. `comdat -> Option<ComdatRef<'ctx, B>>` is
  the one deliberate exception: a comdat is not a `Value`, `ComdatId` carries
  neither tag nor brand, and `view` cannot resolve it — compare comdats with
  `ComdatRef`'s `PartialEq`.
- `BlockId<R, B, Params>` is the storable branch-target / phi-predecessor
  currency; `BasicBlockLabel` is the borrowing view it resolves to, and
  `IntoBasicBlockLabel` accepts either (plus a `BasicBlock`).
- Internal arena indices are named `*Slot` (`ValueSlot`, `TypeSlot`,
  `MetadataSlot`) — **never** `*Id` — and all are crate-private.
  `handle.id()` mints the public tagged id. A handle's or id's slot leaves it
  only through the crate-private doors `slot_in(owner)` (checked: refuses
  another module's with its `Foreign*` error) and
  `slot_trusting_same_module()` (unchecked, for reads within one module).
  `BlockId` has no unchecked door; a caller's block id read at a counted
  `// boundary (F1)` / `// boundary (F2)` site goes through the named
  exception `slot_unchecked_at_marked_boundary()`, pinned to those markers
  by `tests/boundary_door_drift.rs`.
- **Phis are not authored by hand.** `IrBuilder::int_phi` /
  `fp_phi` / `pointer_phi` and every `PhiInst::add_incoming` are
  `pub(crate)` and unnameable from outside the crate (locked by
  `tests/compile_fail/raw_phi_builder_is_unnameable.rs`). There are exactly
  three public routes: **block arguments** — `append_block_with_params` /
  `append_block_with_named_params` / `append_block_typed`, branched to with
  `br_with_args` / `cond_br_with_args` / `switch_with_args` /
  `switch_dyn_with_args` / `invoke_with_args` /
  `invoke_dyn_with_args`, or the compile-checked `br_call` /
  `cond_br_call` — which is the one to reach for. A plain terminator
  aimed at a block that was *created with* parameters is rejected up front
  (`IrError::PhiArgArityMismatch`), so an edge cannot silently skip its
  incomings; `indirectbr`, `callbr`, and the indirect-callee `invoke` shapes
  are reject-only, since their edges are selected at run time. Then
  `SsaBuilder`, which discovers the phis for you; and
  `FnReshape::insert_phi` inside a pass. Only the erased escape hatches
  (`phi_dyn`, `int_phi_dyn`, `fp_phi_dyn`,
  `pointer_phi_in_addrspace`) are public builder methods.

### Navigation

The [pass guide](docs/pass-authoring.md) is the source of truth for current
pass authoring. Use typed handler parameters for new passes. The inspect,
two-phase, and iterative adapters share the existing analysis managers and
capability rungs. Specify an owned plan when passing data from inspection
to mutation. Keep live query views within the read that minted them.

See the [README](README.md) for user-facing capabilities, the
[roadmap](ROADMAP.md) for milestones, and the [documentation index](docs/README.md)
for design records and coverage ledgers. Earlier workstream summaries remain
in the [repository history](https://github.com/r3bb1t/llvmkit/blob/f12c85b04de9cf10581fc23df389182118632e0e/AGENTS.md).

## Reference C++ Tree (`orig_cpp/`)

The canonical implementation lives at:

```
orig_cpp/llvm-project-llvmorg-22.1.4/llvm/
```

Only the `llvm/` subdirectory matters. `clang/`, `mlir/`, `lld/`, `lldb/`, `flang/`, `polly/`, `bolt/`, `compiler-rt/`, `libc*/`, `libcxx*/`, `runtimes/`, and friends are **out of scope** — do not read them when porting features.

When porting, anchor the work on these files:

### IR core data model

| Concept | Headers | Implementation |
|---|---|---|
| `LLVMContext` (interning, uniquing) | `llvm/include/llvm/IR/LLVMContext.h` | `llvm/lib/IR/LLVMContext.cpp` |
| `Type`, `IntegerType`, `FunctionType`, `StructType`, `ArrayType`, `VectorType`, `PointerType` | `llvm/include/llvm/IR/Type.h`, `DerivedTypes.h` | `llvm/lib/IR/Type.cpp` |
| `Value` / `User` / `Use` | `llvm/include/llvm/IR/{Value,User,Use}.h` | `llvm/lib/IR/{Value,User,Use}.cpp` |
| `Constant`, `ConstantInt`, `ConstantFP`, `ConstantExpr`, `ConstantData*` | `llvm/include/llvm/IR/{Constant,Constants}.h` | `llvm/lib/IR/Constants.cpp` |
| `Module`, `Function`, `BasicBlock`, `Argument` | `llvm/include/llvm/IR/{Module,Function,BasicBlock,Argument}.h` | `llvm/lib/IR/{Module,Function,BasicBlock}.cpp` |
| `GlobalValue`, `GlobalObject`, `GlobalVariable`, `GlobalAlias`, `GlobalIfunc` | `llvm/include/llvm/IR/Global*.h` | `llvm/lib/IR/Globals.cpp` |
| `Instruction` (base) | `llvm/include/llvm/IR/Instruction.h`, `InstrTypes.h` | `llvm/lib/IR/Instruction.cpp` |
| Concrete instructions (Load, Store, Alloca, Br, Phi, Switch, Call, …) | `llvm/include/llvm/IR/Instructions.h` (~5k lines) | `llvm/lib/IR/Instructions.cpp` |
| Operator wrappers (`Operator`, `OverflowingBinaryOperator`, …) | `llvm/include/llvm/IR/Operator.h` | `llvm/lib/IR/Operator.cpp` |
| `IntrinsicInst` (memcpy, dbg.value, …) | `llvm/include/llvm/IR/IntrinsicInst.h` | `llvm/lib/IR/IntrinsicInst.cpp` |
| `IRBuilder` + folders | `llvm/include/llvm/IR/IRBuilder.h`, `IRBuilderFolder.h`, `ConstantFolder.h`, `NoFolder.h` | `llvm/lib/IR/IRBuilder.cpp` |
| `Verifier` | `llvm/include/llvm/IR/Verifier.h` | `llvm/lib/IR/Verifier.cpp` |

### Textual IR (`.ll`)

| Concept | Headers | Implementation |
|---|---|---|
| Lexer | `llvm/include/llvm/AsmParser/{LLLexer,LLToken}.h` | `llvm/lib/AsmParser/LLLexer.cpp` |
| Parser (entry: `parseAssembly*`) | `llvm/include/llvm/AsmParser/{LLParser,Parser}.h` | `llvm/lib/AsmParser/{LLParser,Parser}.cpp` (LLParser.cpp is ~11k lines) |
| Slot numbering / mapping | `llvm/include/llvm/AsmParser/{SlotMapping,NumberedValues}.h`, `llvm/include/llvm/IR/ModuleSlotTracker.h` | `SlotTracker` lives **inside** `llvm/lib/IR/AsmWriter.cpp` (not exported) |
| Optional source-location capture | `llvm/include/llvm/AsmParser/{AsmParserContext,FileLoc}.h` | `llvm/lib/AsmParser/AsmParserContext.cpp` |
| Module summary index (`^N` entries) | `llvm/include/llvm/IR/ModuleSummaryIndex.h` | parsed by the summary members of `llvm/lib/AsmParser/LLParser.cpp`, printed by `AssemblyWriter::printModuleSummaryIndex` in `llvm/lib/IR/AsmWriter.cpp`. The **model** lives in `IR`, not in `AsmParser` — llvmkit follows: `crates/llvmkit-ir/src/module_summary_index.rs` |
| Global value GUIDs | `llvm/include/llvm/Support/MD5.h`, `llvm/include/llvm/IR/GlobalValue.h` | `GlobalValue::getGUIDAssumingExternalLinkage` is `MD5Hash(getGlobalIdentifier(...))`; llvmkit ports MD5 into `crates/llvmkit-ir/src/support/md5.rs` because the index is keyed by it |
| Printer / `Module::print` / `Value::print` | `llvm/include/llvm/IR/AssemblyAnnotationWriter.h` | `llvm/lib/IR/AsmWriter.cpp` (~5.5k lines) |
| Format-dispatch wrapper (sniffs bitcode magic, falls back to `.ll`) | `llvm/include/llvm/IRReader/IRReader.h` | `llvm/lib/IRReader/IRReader.cpp` |

Bitcode magic is detected via `isBitcode()` in `llvm/include/llvm/Bitcode/BitcodeReader.h`. Wrapper magic (`isBitcodeWrapper`): the bytes `0xDE 0xC0 0x17 0x0B` — the `0x0B17C0DE` header word, little-endian; raw magic (`isRawBitcode`): the bytes `'B' 'C' 0xC0 0xDE`.

### Bitcode (deferred, but mapped)

| Concept | Headers | Implementation |
|---|---|---|
| Bitstream framing | `llvm/include/llvm/Bitstream/{BitstreamReader,BitstreamWriter,BitCodeEnums,BitCodes}.h` | `llvm/lib/Bitstream/Reader/BitstreamReader.cpp` |
| Bitcode reader | `llvm/include/llvm/Bitcode/BitcodeReader.h` | `llvm/lib/Bitcode/Reader/{BitcodeReader,MetadataLoader,ValueList}.cpp` |
| Bitcode writer | `llvm/include/llvm/Bitcode/BitcodeWriter.h` | `llvm/lib/Bitcode/Writer/{BitcodeWriter,ValueEnumerator}.cpp` |
| Record / block IDs | `llvm/include/llvm/Bitcode/{LLVMBitCodes,BitcodeCommon,BitcodeConvenience}.h` | — |

### Support utilities (cherry-pick only what IR/AsmParser needs)

Do **not** port the whole of `llvm/Support/`. The narrow slice that matters:

| Header | Purpose | Rust counterpart |
|---|---|---|
| `Support/MemoryBuffer.h`, `MemoryBufferRef.h` | File / buffer loading | `std::io::Read` / `BufRead`, `&[u8]`, `Cow<[u8]>` |
| `Support/raw_ostream.h` | Buffered text output | `std::io::Write`, `std::fmt::Write` |
| `Support/Error.h`, `ErrorOr.h`, `ErrorHandling.h` | Recoverable + fatal errors | `Result<T, E>` with crate-level error enum (`thiserror` is acceptable but not required) |
| `Support/SourceMgr.h`, `SMDiagnostic` | Diagnostic locations | Custom `Diagnostic { span, severity, message }` struct |
| `Support/Casting.h` (`isa`/`cast`/`dyn_cast`) | RTTI-free polymorphism | `match` on the relevant Rust enum — usually unnecessary because variants are explicit |
| `Support/Endian.h`, `MathExtras.h` | Bit twiddling for bitstream | `u*::from_le_bytes`, `byteorder` crate (or hand-rolled) |
| `ADT/StringRef.h`, `ArrayRef.h`, `SmallVector.h` | Borrowed / small-buffer collections | `&str`, `&[T]`, `Vec<T>`, `smallvec::SmallVec` |

## Workspace Layout

Each implementation crate's `src/` directory mirrors the matching LLVM C++
tree **file-for-file**: `Foo.h` + `Foo.cpp` collapse into `foo.rs` (snake_case).
If a translation unit genuinely benefits from a split, use the modern Rust
2018 module form: `foo.rs` at the parent level **plus** a `foo/` directory
containing private helper files — the parent `foo.rs` stays the canonical
navigation entry-point.

A crate's primary LLVM library maps to its `src/` root. Files from other
upstream groups use subdirectories named for those groups. For example,
`llvmkit-ir/src/analysis/memory_ssa.rs` follows
`llvm/lib/Analysis/MemorySSA.cpp`, while `llvmkit-ir/src/asm_writer.rs`
follows `llvm/lib/IR/AsmWriter.cpp`. Keep Rust-specific files in the crate
and module that own the feature. Vendored fixtures in `tests/upstream/`
or `tests/fixtures/upstream/` use the suite path under `llvm/test/`, and
derived cases can use the original fixture's stem as a subdirectory.

| Location | Responsibility |
|---|---|
| `llvmkit/` | Umbrella crate re-exporting IR, parsing, transforms, and support |
| `crates/llvmkit-ir/src/` | IR model, builders, verifier, printer, and pass infrastructure |
| `crates/llvmkit-ir/src/analysis/` | LLVM analysis ports and typed query APIs |
| `crates/llvmkit-ir/src/pass_handler.rs` | Handler adapters and phased reads and edits |
| `crates/llvmkit-ir/src/pass_manager/` | Analysis managers, caches, and preservation |
| `crates/llvmkit-transforms/src/` | LLVM transformation ports and textual pass registry |
| `crates/llvmkit-asmparser/src/` | Textual IR lexer and parser |
| `crates/llvmkit-tablegen/` | Build-time intrinsic emitter and vendored TableGen inputs |
| `crates/llvmkit-macros/src/` | `Branded` and `IrStruct` derives |
| `crates/llvmkit-support/src/` | Spans and source locations |

Crate examples live in Cargo projects under `examples/<name>/`. Each has a
manifest, a README with run instructions, and an entry point under `src/`.
Examples using one llvmkit crate live under that crate's `examples/`.
Examples combining multiple llvmkit crates use the public umbrella API
and live under `llvmkit/examples/`.
Tests live under `tests/` or beside the implementation. The
[documentation index](docs/README.md) points to current guides and design
records. Add source files when they implement behavior. Record future
implementation work in [the roadmap](ROADMAP.md) or
[the backlog](docs/future-work.md).

## Type-Safety Doctrine (D1-D11)

Eleven rules govern every API in `llvmkit`. They are NOT optional and are NOT graded by API. Cite them by id (`D1`-`D11`) in code reviews and commit messages. The full prose lives in `README.md`; the short version:

1. **D1.** State machines are typestates (no `is_attached()` predicates).
2. **D2.** Linear-typed handles for irreversible operations (`!Copy` + consume `self`).
3. **D3.** Preserve typed families. No public arbitrary-value carrier or universally resolvable ID, including indirect access. Explicit family projections retain the actual object. Optional owner-aware equality and hash keys have no inverse.
4. **D4.** Reject known incompatibilities statically where expressible. Preserve established operand, result and role relationships through folding and reuse without requiring narrowing.
5. **D5.** Operand registration is structural (one place per primitive; exhaustive `match`).
6. **D6.** Preserve each known shape dimension, nominal identity and schema relationship independently, including partly dynamic vectors.
7. **D7.** Cross-module mixing is rejected. Every handle and id carries the owning module's brand — a `'static` *type* `B` — so two modules with **distinct** brand types cannot exchange operands: a type error, no runtime check. Where two modules deliberately **share** a brand (every `Module::dynamic` is `DynBrand`; a named brand is re-issued after the previous module drops), the compile-time half cannot apply and the `ModuleId` tag on every id is the backstop — `IrError::ForeignValueId`, `None` from `try_view`, or a deterministic `view` panic. **Metadata is in scope too**, as of the 0.0.4 freeze: the public currency is `MetadataId<B>` (`{ tag: ModuleId, slot: MetadataSlot }`), so a mix-up across named brands is a type error and within one brand it is `IrError::ForeignMetadataId`, raised at a single arena choke point (`MetadataId::into_stored` / `ModuleCore::metadata_slot_of`). `IrError::UnknownMetadataSlot` now reports only a *native* id whose slot is out of range. The remaining carve-out is the same-brand one above: two `DynBrand` modules are separated by the tag, not by the type.
8. **D8.** Verified guarantees flow through typestate: verified-only analyses require `Module<B, Verified>`, and a pass pipeline's output module is Verified iff every member ran at the read-only (`Inspect`) rung — any mutating pass derives `Module<B, Unverified>` until `verify()` runs again. The output typestate is derived from the passes' capability rungs, never hand-declared.
9. **D9.** Iteration safety is structural (`BlockCursor`'s consume-on-step).
10. **D10.** No undefined behaviour, by design (Cranelift-style; no silent bad-codegen).
11. **D11.** Tests are ported, not invented (every `#[test]` cites upstream; registry at `UPSTREAM.md`).

Violating any of these is a defect, not a stylistic gap. New code that introduces a new state machine, a new operand-bearing instruction, or a new aggregate type **MUST** check itself against the relevant doctrine bullet before landing.


D7 also applies to internal lookups. Admit the correct owner, function where relevant and live incarnation before local indexing. Cloning or reusing a slot cannot redirect an existing ID. See the [migration record](docs/design/ownership-implementation/m6c/erasure/README.md) for outstanding gaps. Application-specific conventions stay in consumers.

## Rust Idioms & Translation Patterns

These are the rules that turn a literal C++ port into idiomatic Rust. Apply them consistently.

### Make invalid states unrepresentable

C++:

```cpp
llvm::Value *v = ...;
if (v->getType()->isFloatTy()) {
    // user must remember to check
}
```

Rust:

```rust
match value.ty() {
    Type::Float(FloatKind::F32) => { /* the check IS the match arm */ }
    _ => { /* every other case forced into existence by the compiler */ }
}
```

When LLVM uses `getOpcode()` + downcasting, prefer a single `enum Instruction { Add(BinOp), Load(LoadInst), ... }` over a trait-object hierarchy. Reach for `Box<dyn Trait>` only when an open set of plugins is genuinely required — IR opcodes are a closed set.

### `Result` instead of `bool` + out-params

C++ patterns like `bool parseFoo(Foo &out, SMDiagnostic &err)` become:

```rust
fn parse_foo(input: impl AsRef<[u8]>) -> Result<Foo, ParseError>;
```

(`impl AsRef<[u8]>`, not `impl BufRead` — see §*Generic I/O via traits, not file
paths* below: the lexer needs the whole buffer, so no streaming form exists in
either tree.)

**Each crate has one root error enum; a failure mode with its own vocabulary
gets its own type and is nested into that root with `#[from]`.** The root is the
type a caller of the crate's main surface matches on (`IrError`, `ParseError`);
it is *not* a flat list of every failure mode the crate can have. When a family
of failures shares payload, invariants, or a `Display` register that the root
does not — a brand claim, a `target datalayout` string, an inline-`asm`
constraint — it becomes a named enum, and the root carries it as a single
transparent variant. Both halves are load-bearing: the narrow type is what code
that *handles* that family matches on and what a narrow API returns directly,
and the `#[from]` variant is what makes `?` work through the root. The tree does
this today with `IrError::Brand(#[from] BrandError)`,
`IrError::DataLayout(#[from] DataLayoutError)` and
`ParseError::Lex(#[from] LexError)`; `ConstraintParseError`,
`InlineAsmVerifyError`, `PhiCoherenceError`, `UseListOrderError`, `AddError`
and `LocationError` are returned directly by the narrow APIs that produce them
and are not flattened into any root. Wrap third-party errors with
`#[from]` too, but only errors the operation genuinely produces — a variant that
no code path can construct is the over-declaration §*Fallibility honesty*
forbids, wearing an error type's clothes.

Derive the enumeration above rather than copying it:
`grep -rnE "^pub (enum|struct) [A-Za-z]*Error\b" --include=*.rs crates/ llvmkit/`
lists the error types (12 at `256dcb6`), and
`grep -rn "#\[from\] [A-Za-z]*Error" --include=*.rs crates/` lists the nested
ones (3 at `256dcb6`).

### Generic I/O via traits, not file paths

C++ takes `const char *Filename` or `MemoryBufferRef`. Rust takes:

- `impl AsRef<[u8]>` for the parser itself (`parse_dynamic` / `parse_into` / `parse_assembly`, and the fragment parsers `parse_type` / `parse_type_at_beginning` / `parse_constant_value`). A `&str` satisfies `AsRef<[u8]>` directly, so there is no separate `_string` twin. The fragment parsers no longer thread an `Option<&SlotMapping>` parameter — the slot-consuming variants are the explicit `*_with_slots` twins (`parse_type_with_slots` / `parse_type_at_beginning_with_slots` / `parse_constant_value_with_slots`). There is no `impl AsRef<Path>` entry point anywhere in the parser facade: reading a file is the caller's job (`std::fs::read` before parsing), the same split upstream draws between `lib/AsmParser` (`MemoryBufferRef`-only) and Support's `MemoryBuffer::getFileOrSTDIN`.
- A `Read` source is drained by the **caller** into owned bytes before the borrowed slice reaches the lexer or parser. The crate ships no helper for this and deliberately names no `std::io` at all: `std::io::Read::read_to_end` is the whole operation, and a wrapper around it would put I/O back in a crate whose upstream counterpart has none. Locked by `tests/compile_fail/parse_error_is_not_an_io_error.rs`, which proves `?` on an `io::Result` cannot reach a `ParseResult`.
- `fmt::Display` (`format!("{module}")`) for printers until a dedicated `Write` facade exists.

Prefer the closure-free entry points: `parse_dynamic` / `parse_into` return the **owned** `Module<B, Unverified>`. The `parse_assembly*` family still takes a closure, and the reason is not the brand — `ParsedModule` holds borrowing handles into the module, so handing both back would be a self-reference.

**There is no streaming form to default to, in either tree.** The lexer needs the
whole buffer: it does pointer arithmetic over it, keeps `PrevTokEnd` to bound the
previous token, and every `Span` is a byte offset into it — so a `Read`-shaped
parser cannot exist without buffering the input anyway. Upstream draws the same
line: `lib/AsmParser` takes a `MemoryBufferRef` and the file read lives in
Support's `MemoryBuffer::getFileOrSTDIN`. The caller reads (`std::fs::read`), the
parser takes `&[u8]`; `parse_into` is the primitive and `parse_assembly_with_name`
the closure form.

### Conversions via `From` / `TryFrom`

- Infallible widening (`i32 → ConstantInt`) → `From`.
- Fallible narrowing (`Type → IntegerType`) → `TryFrom` returning `Result<_, TypeMismatch>`.

Avoid bespoke `as_int_type()` / `is_int_type()` pairs when `TryFrom` covers the same intent.

### Interning and identity

LLVM's `LLVMContext` interns types and constants so pointer equality means semantic equality. This is settled, not an open choice: the arenas live in a crate-private `ModuleCore`, identity is an arena index, and the public surface is the id/view split described under **Project Status**.

- Internally: a `*Slot` index (`TypeSlot`, `ValueSlot`, `MetadataSlot`) into a module-owned arena. Cheap `Copy`, no lifetime.
- Borrowing handle: `(slot, ModuleRef<'ctx, B, C>)` — `Type<'ctx, B, C>`, `IntValue<'ctx, W, B, C>`, and friends, `C` being the defaulted capability. The borrow checker enforces "no handle outliving its module" (locked by `tests/compile_fail/view_cannot_outlive_its_module.rs`).
- Storable id: `(ModuleId, ValueSlot)` plus the brand — `ValueId<B>` and family. `Copy + Send + 'static`, resolved back through `m.view(id)`.

Apply the same three-layer shape to any new subsystem. Mixing the layers within one subsystem is a smell. Metadata was the last subsystem that had not finished the job — it was slot-only, with neither a tag nor a brand — and the 0.0.4 freeze closed it: `MetadataSlot` is crate-internal, `MetadataId<B>` is the public currency, and the arena holds the same vocabulary types at a crate-private `StoredBrand` so there is one definition per concept rather than a public type and a private twin. New metadata work keeps that shape.

### No `unsafe`, ever

Every workspace crate opens with `#![forbid(unsafe_code)]`. This is a hard rule, not a default to weigh against performance. LLVM C++ uses tagged pointers, hung-off operands, intrusive lists, and `union`-via-bitfields; **do not** transcribe these tricks — use safe Rust equivalents (`Vec`, `Box`, `Option`, `enum`, `Cell`). If a design appears to need `unsafe`, the design is wrong; dependencies (`boxcar`) may use it behind their own boundaries, we do not.

### No FFI, no `bindgen`, no `llvm-sys`

If a problem feels solvable only by linking against `libLLVM`, the answer is "read the C++ and reimplement it." This is the explicit point of the project.

### Multi-source operand traits

For every operand slot in the IR builder, the lift trait accepts every source that is *statically* the right shape, and only those. For `IntoIntValue<'ctx, W, B>` that is: the typed handle `IntValue<'ctx, W, B>` (identity), its storable id `IntValueId<W, B>`, the matching constant handle `ConstantIntValue<'ctx, W, B>`, and the Rust scalar literals that lift to `W`. `IntoFloatValue` / `IntoPointerValue` mirror that shape. The `try_into()?` boilerplate disappears at the call site, and the handle and id spellings are interchangeable there.

**What the trait deliberately does *not* accept** (the "no silent erasure" cut): an erased `Value`, an `Argument`, or an `Instruction` cannot fill a typed operand slot on its own — narrow it first (`let p: PointerValue = v.try_into()?;`, `IntValue::<W>::try_from`) or use the erased `_dyn` builder family. There is likewise no `IntValue<IntDyn> -> IntValue<W>` lift, and no implicit literal widening: `2i32` is `i32`, `2i64` is `i64`. These three traits are **sealed** — the accepted set is closed and cannot be extended downstream. `IntoCallArg` stays *open* (derive-emitted impls for struct-schema slots need it), but inherits the cut transitively: its int / float / pointer impls are blanket impls bounded by the sealed lift traits.

Each impl is a *concrete-type* impl - no overlap with the identity blanket, no `dyn` dispatch. Cross-module rejection lives inside the lift trait's `into_*_value(module)` method, not at every IrBuilder call site - one check, reused everywhere; a foreign id or handle is `IrError::ForeignValueId`. A handle impl makes that check through the crate-private checked door `ValueSlotAccess::slot_in` (`value.rs`), the one place the comparison is written for values.

### Typed forms paired with `_dyn` fallbacks

Every method that produces a typed result ships in two shapes:

- the static-marker form (`int_load::<W>(ptr, name) -> IrResult<IntValueId<W, B>>`);
- the erased fallback (`int_load_dyn(ty, ptr, name)` takes an explicit `IntType<'ctx, IntDyn, B>` and returns `IrResult<IntValueId<IntDyn, B>>`).

Same posture for trunc / zext / sext / fp loads. (Phi is the exception: the pair exists, but only the `_dyn` half is public — see the phi bullet under **The handle model**.) The dyn form keeps the runtime check; the typed form pins the invariant at compile time. `_dyn` marks the `Dyn`-marker member of such a pair and nothing else; where a third, fully-erased shape exists (`Value` operands plus a runtime opcode — the vector-capable forms), it is spelled `_erased` (`int_binop_erased`, `fp_cmp_erased`). Never abbreviate an unrelated name to either suffix, and never suffix the typed form — the full three-tier vocabulary is the naming law under **Code Conventions**.

### Builder pattern for variable-shape ops

Calls, GEPs, allocas, and any op with several optional knobs ship a chainable builder alongside the flat method:

- `b.call(typed_callee, (a, b), "r")?` for schema-typed construction — the argument tuple is compile-checked position-by-position against the callee's parameter schema.
- `b.call_dyn(callee, args, name)?` for homogeneous pre-widened arguments on runtime-shaped callees (parsed IR); validates arity/types at build time.
- `b.call_builder(callee).arg(a).arg(b).tail().calling_conv(cc).name("r").build()?` for mixed-type / mixed-flag construction on the erased path. `.arg<V: IntoErasedValue<'ctx, B>>(value)` is generic per call so heterogeneous argument lists work without trait objects.

The builder is a plain struct that accumulates state: each `.arg(..)` is admitted by its operand lift, whose module check parks the first failure, and `.build()` replays that failure, admits the callee, the function type and every operand-bundle input through the checked door, and only then emits the instruction.

**Builder-entry naming law.** A builder is opened by a method on the thing it builds into and closed by a **terminal**. The entry is either the `*_builder()` suffix where the flat form already owns the bare noun (`call_builder`, `typed_call_builder`, `intrinsic_call_builder`, `alloca_builder`, `function_builder`, `global_builder`) or a preposition phrase where it does not (`load_from(ptr)`, `store_to(value, ptr)`); it is never spelled `build_*` and never `new_*`. The terminal is `.build()`, except where the result *shape* is the choice being made — [`crate::LoadBuilder`] terminates on `.int::<W>(name)` / `.fp::<K>(name)` / `.pointer(name)` / `.typed::<T>(name)` / `.erased(ty, name)`, which is what keeps D4's typed results out of a runtime narrow. Every setter takes `self` by value, returns `Self`, and is `#[must_use]` (or the builder type itself is, which subsumes it — `clippy::double_must_use` rejects both). Builders exist **only** where several orthogonal optional knobs do; a two-knob op keeps its flat method, and adding a builder never removes one.

### Sealed sum-of-categories traits

Where a single concept (`select`, future `freeze`) accepts any of int / float / pointer arms, define **one** sealed trait with an associated `Output` and ship **one** method:

```rust
pub trait SelectArm<'ctx, B: ModuleBrand>: Sized + select_arm_sealed::Sealed {
    type Output;
    #[doc(hidden)]
    fn from_select_value(v: Value<'ctx, B>, narrow: &SelectNarrow<'_>) -> Self::Output;
    #[doc(hidden)]
    fn arm_value(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>>;
}
// Each category is implemented for BOTH the borrowing handle and the storable
// id, and `Output` is the *id* either way, so the two spellings are
// interchangeable at the call site and at the binding.
impl<'ctx, W: IntWidth,  B: ModuleBrand + 'ctx> SelectArm<'ctx, B> for IntValue<'ctx, W, B>   { type Output = IntValueId<W, B>;     ... }
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx> SelectArm<'ctx, B> for FloatValue<'ctx, K, B> { type Output = FloatValueId<K, B>;   ... }
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx> SelectArm<'ctx, B> for PointerValue<'ctx, A, B> { type Output = PointerValueId<A, B>; ... }
impl<'ctx, W: IntWidth,  B: ModuleBrand + 'ctx> SelectArm<'ctx, B> for IntValueId<W, B>       { type Output = IntValueId<W, B>;     ... }
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx> SelectArm<'ctx, B> for FloatValueId<K, B>     { type Output = FloatValueId<K, B>;   ... }
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx> SelectArm<'ctx, B> for PointerValueId<A, B>   { type Output = PointerValueId<A, B>; ... }
```

Each impl is concrete; the method monomorphises per arm category. Beats N per-category overload methods. `arm_value` takes a `ModuleRef` and returns `IrResult` for the same reason `IntoBasicBlockLabel::into_basic_block_label` does: every arm has to be module-checked, and a foreign id or handle is `IrError::ForeignValueId` rather than a silently same-numbered slot.

### Compile-time invariants via `const { assert!(...) }`

Stable Rust does not allow const-evaluated bounds in `where` clauses (`{ M > N }` needs unstable `generic_const_exprs`). The stable analogue is `const { assert!(...) }` inside the trait method body - monomorphisation evaluates the assertion at instantiation time. Under-spec'd instantiations are *compile* errors.

Used today by `Width<const N: u32>` for arbitrary integer widths:

```rust
impl<'ctx, const N: u32> IntoConstantInt<'ctx, Width<N>> for i32 {
    type Error = Infallible;
    fn into_constant_int(self, ty: IntType<'ctx, Width<N>>) -> Result<...> {
        const { assert!(N >= 32, "i32 lift to Width<N> requires N >= 32"); }
        // ...
    }
}
```

And by `Module::int_type_n::<N>()` for the range check (`MIN_INT_BITS..=MAX_INT_BITS`). Prefer this over runtime `IrError::InvalidIntegerWidth` when `N` is statically known.

## Code Conventions

- **Use types for semantic choices.** Closed sets are exhaustive enums. Use
  named structs for fields that travel together, private fields for
  ordinary public results, and `Option` for genuine absence. Do not use
  `#[non_exhaustive]`, stringly typed errors, integer sentinels, or new
  public tuple results. Use a named enum for a public behavior flag.
  Boolean setters such as `set_dso_local(bool)` are the flag-setter
  exception. `tests/loose_type_ratchet.rs` checks the existing patterns.
- **Follow the porting and evidence skills.** Read
  [porting-from-orig-cpp](.claude/skills/porting-from-orig-cpp/SKILL.md) before
  changing upstream-derived behavior,
  [claims-and-counts](.claude/skills/claims-and-counts/SKILL.md) before
  publishing counts or completeness claims, and
  [briefs-and-premises](.claude/skills/briefs-and-premises/SKILL.md) before
  writing task briefs another agent will execute.
- **Edition**: 2024. Use 2024-only features (e.g. `let chains` in stable form) when they help.
- **Naming**: standard Rust (`snake_case` items, `PascalCase` types, `SCREAMING_SNAKE_CASE` consts). Drop the `LLVM` prefix from ported names — `LLVMContext` becomes `Context`, `LLVMModule` becomes `Module`. The crate name already namespaces them.
- **Naming law: full words, no abbreviations.** Spell it out — `instruction`, not `inst`; `predecessor`, not `pred`; `metadata`, not `md` — in every new public and internal name. Upstream's abbreviated spellings are not a licence to copy them. The sanctioned suffix vocabulary is **three-tier**: the typed form carries **no suffix** (`int_add`, `int_load::<W>`); **`_dyn`** marks the `Dyn`-marker member of a typed/erased pair — the form whose result or operand marker is `IntDyn` / `FloatDyn` / `LenDyn` / `Dyn` (`int_load_dyn`, `call_dyn`); **`_erased`** marks the fully-erased third tier — `Value` operands, plus a runtime opcode or predicate where the family has one; these are the vector-capable forms (`int_binop_erased`, `fp_cmp_erased`, `select_erased`). Never abbreviate an unrelated name to `_dyn` or `_erased`, and never suffix the typed form. Internal arena indices are `*Slot` (`ValueSlot`, `TypeSlot`, `MetadataSlot`); the public tagged ids are `*Id`. Do not blur the two.
- **A public enum variant that shares a name with a public type un-trims that type's diagnostics.** rustc prints a type's *short* name in an error only while that name resolves to exactly one item in the crate; add a variant with the same spelling and every diagnostic mentioning the type — in this crate and in every downstream one — switches to the fully-qualified path. This is not cosmetic in a repo with blessed `.stderr` fixtures: naming a `VerifierSubject` variant `Module` moved 12 spellings of `Module<B, S>` to `llvmkit_ir::Module<B, S>` across **8** `tests/compile_fail/*.stderr` files, none of them about verification, and the diff looks exactly like the "environmental trybuild drift" this file elsewhere says does not exist. It is not drift; it is the rename. The variant became `WholeModule` and all 87 fixtures went green with no re-blessing. Twenty such collisions already exist and are fine because the types were already un-trimmed when the fixtures were blessed — derive the list with the type-vs-variant scan rather than copying it (`^pub (enum|struct) ([A-Z]\w+)` over `crates/llvmkit-ir/src` intersected with the variant names inside each `pub enum`; 482 public types, 874 variant names, 20 collisions at `325dd26`). The rule is not "never collide": it is **check the intersection before choosing the name**, and if a fixture diff shows only a path lengthening, look for a new variant before touching a `.stderr`.
- **Lookup law (C-GETTER): lookups are bare nouns.** A by-name or by-key lookup is the noun itself — `global(name)`, `alias(name)`, `ifunc(name)`, `comdat(name)`, `function::<R>(name)`, `function_dyn(name)`, `named_struct(name)`, `named_metadata(name)` — never `get_<noun>`. The `get_` prefix survives in exactly one shape, the std-consistent get-or-insert entry points, mirroring `HashMap`-family precedent, and the list is closed: `get_or_insert_comdat`, `get_or_insert_global`, `get_or_insert_intrinsic_declaration`, `get_or_insert_intrinsic_declaration_by_id`, `get_or_insert_intrinsic_declaration_by_name`, `get_or_insert_intrinsic_declaration_by_signature`, `get_or_insert_named_metadata`, `get_or_insert_named_struct`, `get_or_insert_struct_of`. Accessors never take a `get_` prefix either (`field()`, not `get_field()`).
- **Be honest about fallibility.** A signature's return type is a claim. Do not return `IrResult<T>` from an operation that cannot fail (`Module::dynamic` is infallible and says so), and never make a real failure disappear — no silent no-op, no swallowed error, no `Option` standing in for a diagnosable one. Cycle E fixed two of these: `Module::metadata_set` used to no-op on a bad slot and `named_metadata_add_operand` used to panic; both now return `IrError::UnknownMetadataSlot { index, len }`. The 0.0.4 freeze applied the same rule to the tag: every metadata API that *accepts* a `MetadataId` became fallible rather than silently resolving a foreign id (`IrError::ForeignMetadataId`). When a function's contract genuinely permits a panic, it is documented under a `# Panics` heading and paired with a fallible twin. The over-declaring half is enforced: `clippy::unnecessary_wraps` is denied workspace-wide (root `Cargo.toml`), public functions included (`clippy.toml`), so a `Result` / `Option` that is always `Ok` / `Some` fails clippy.
- **No silent erasure.** A typed handle or id never widens to an erased one implicitly, at an operand position or a return position. Erasure is spelled: `as_dyn()` / `as_erased()`, or a call to the `_dyn` or `_erased` method. If a generic narrow is involved, re-check the runtime type at the point of construction rather than trusting a caller-supplied marker.
- **Modules**: one concept per file; let modules grow before splitting them. `Instructions.h` is 5k lines because it pays for itself; do not pre-split into 40 stub files.
- **Errors**: one root enum per crate, with a failure family that has its own vocabulary nested into it as a `#[from]` variant — the full rule, its two halves and the tree's examples are in §*`Result` instead of `bool` + out-params* above. Avoid `Box<dyn std::error::Error>` in public signatures.
- **Comments**: explain *why*, not *what*.
- **Cite by symbol, never by line number — upstream *and* our own tree.** This holds *everywhere* a reference appears: code comments, rustdoc, test doc comments, `UPSTREAM.md`, and the files under `docs/`. Name the file and the symbol: `// Mirrors LLParser::parseTopLevelEntities (LLParser.cpp)`. A line number is correct only against one LLVM release; the vendored tree will move, and a coordinate written as a file name with a line appended silently becomes a lie the moment it does. A symbol name survives the bump and is what a reader greps for anyway. **Self-citation is included**, and is the half that rots fastest: `crates/.../foo.rs` plus a line number is stale by the next refactor of that file, and `docs/divergences.md` already carries an instance ("cited 49-79 is minor line drift"). Both spellings count — a `line N` / `lines N-M` phrase after a path or symbol, and a path with a colon and a number.
  Three guards enforce this, all in `crates/llvmkit-ir/tests/upstream_registry_drift.rs`: one over `UPSTREAM.md`, one over every Rust comment, one over the live `.md` pages. **One exemption is deliberate** and the tests know about it — a *dated evidence block* (`<details>` / `Correction from verification` in `docs/divergences.md`, and everything under `docs/design/`) is a snapshot of one verification pass rather than a standing claim. Do not "clean it up"; the numbers there are the record.
  Prose that discusses line numbering as its subject is not a citation and keeps its numbers — `parser_corpus.rs` explains a `split-file` off-by-one entirely in terms of which line a part's content lands on. If you need to write the forbidden shape as an example, phrase it so the guard's matcher does not fire on your own sentence, the way this bullet does.
- **Public API**: re-export from `lib.rs`. Keep internal modules non-public until an external use case appears. Prefer the narrowest visibility that compiles: private first, then `pub(in super::some_module)` for a specific parent scope, then `pub(super)`, then `pub(crate)`, and plain `pub` only for real public API. Do not use `pub(crate)` as the default for intra-module sharing.
- **Public API shape**: user-facing alternate operations are separate methods, not `Option<T>` inputs (`set_*`/`clear_*`, `*_within_none`, `*_to_caller`). Public config/result structs keep fields private and expose constructors plus Rust API Guidelines C-GETTER accessors (`field()`, never `get_field()`). **Error types are the exception: their fields are public**, because an error is destructured in a `match` rather than encapsulated — `ParseError`, `DataLayoutError` and `BrandError` all rely on this, and hiding the payload behind accessors would defeat the exhaustive matching those types exist to allow. Internal ids and fields may stay direct when they are not user-facing; user-facing ids and other public data use idiomatic getters such as `id()`. Public signatures use imported type names instead of `crate::...` / `super::...`.
- **Prefer imports over fully qualified paths, and prefer precise parent-relative imports.** Import types, traits, and helper functions at the top of the module (`use super::metadata::MetadataKind;` from same-crate modules) instead of spelling `crate::metadata::MetadataKind` inline. For same-crate code, prefer direct `super::<sibling>` imports over `crate::...`, especially in `use` items; avoid broad `super::super::...` hops unless the file is genuinely nested two module levels below the target and there is no clearer local re-export/import path. Reserve `crate::...` for crate-root re-exports, doctest/user-facing examples, or paths that would become unclear or invalid parent-relative imports. Fully qualified paths are reserved for one-off disambiguation, macro hygiene, macro-generated code where imports would be misleading, or cases where an import would create a real name conflict. When editing code, do not introduce new fully qualified `crate::...` / `super::...` paths in signatures or ordinary expressions; add or extend a `use` item and use the imported name instead.
- **No `as` casts.** Use `From`/`Into` for infallible widening, `TryFrom`/`TryInto` for fallible narrowing, and method-style conversions (e.g. `u32::from(x)`, `usize::try_from(x)`) elsewhere. The `as` keyword silently truncates, changes signedness, and loses precision — every site is a footgun. If a conversion has no idiomatic counterpart (rare, e.g. deliberate truncation), wrap it in a small named helper with a one-line invariant comment.
- **No pointer-based identity in our code.** Identity flows through typed integer indices (`TypeSlot`, `ValueSlot`, `ModuleId`, and the public `*Id` family). No `core::ptr::eq`, no `&T as *const T`, no address hashing in user-written code. Library internals like `boxcar` may use raw pointers safely behind their `unsafe` boundaries — we do not. Identity comparisons derive from `PartialEq`/`Hash` on the index types.
- **No runtime panics in production code.** `expect`, `unwrap`, `panic!`, `unimplemented!`, `todo!` are forbidden in non-test paths. Real failures use `IrError` returned via `IrResult<T>`. `unreachable!("…invariant…")` is permitted **only** when the branch is provably dead by construction *and* there is no reasonable way to remove it via the type system; the message names the invariant in plain English. Test code (`#[cfg(test)]`, `tests/`, `examples/`) is exempt. The one deliberate exception in the public surface is `Module::view` / `ModuleView::view`, whose contract *is* a deterministic panic on a foreign tag or absent slot; it carries a `# Panics` section and `try_view` is its fallible twin. Do not add a second exception without the same pairing.
- **Rust scalar types double as IR markers** where natural. The integer-width markers are the Rust types themselves (`bool` for i1, `i8`/`i16`/`i32`/`i64`/`i128`); the IEEE binary32/binary64 float kinds are `f32`/`f64`. Marker structs (`int_width::IntDyn`, `float_kind::{Half, Bfloat, Fp128, X86Fp80, PpcFp128, FloatDyn}`) cover only the cases without a Rust counterpart. `IntDyn` and `FloatDyn` are distinct types so trait coherence stays sane (a single shared `Dyn` would simultaneously implement `IntWidth` and `FloatKind`). The top-level [`marker::Dyn`] / [`marker::Ptr`] / `()` mark fully-erased / pointer / void return shapes respectively; the bare type acts as the [`ReturnMarker`] (no wrapper structs). Pointer handles carry an address-space marker the same way integers carry a width: `addr_space::Space<N>` when the call fixes the space, `addr_space::SpaceDyn` when only run-time data knows it; `marker::Ptr` is `Ptr<const AS: u32 = 0>`, so plain `Ptr` means address space 0.
- **Name parameters use named generics**: function and IrBuilder instruction names are `Name: AsRef<str>` when an empty-name fast path can avoid allocation; module / function / block / parameter names are `Name: Into<String>` when stored unconditionally. Public argument-position polymorphism is spelled with named generics so explicit turbofish call sites remain possible.
- **Compile-time invariants on cast widths** flow through sealed marker traits. `int_width::WiderThan<W>` is implemented for every `(Wider, Narrower)` pair of static markers, and the IR builder uses it as a bound on `trunc<Src: WiderThan<Dst>, Dst>` (and inversely on `zext` / `sext`). The `_dyn`-flavoured fallbacks keep the runtime check for the genuinely-erased path.

- **No `#[allow(...)]` attributes anywhere.** Not `#[allow(dead_code)]`, not `#[allow(clippy::...)]`, not `#[allow(unused_imports)]`, not `#[allow(non_upper_case_globals)]`, not anything else. The compiler / clippy is a teammate; silencing it is silencing the codebase. If a lint fires, fix the code (rename the symbol, drop the dead code, restructure the type) instead of suppressing the lint. The only exception is per-bullet `#[deny(...)]` and `#![forbid(unsafe_code)]` which *strengthen* lints.
- **Static dispatch only in the public IR / builder surface.** All polymorphism flows through monomorphised named generics (`<T: Trait>` / `where T: Trait`) or sealed-trait blanket impls. **No `dyn Trait`, no `Box<dyn>`, no `&dyn`** in any IR-builder, value, type, or instruction surface. Where homogeneity forces a slice (e.g. `param_types: &[Type<'ctx, B>]`), the slice element is a concrete handle - never a trait object.
- **Per-opcode flag types over shared flag bags.** When LLVM's `Operator.h` distinguishes flag classes per opcode (`OverflowingBinaryOperator`, `PossiblyExactOperator`, ...), each flag class gets its own Rust struct exposing only the flags LLVM permits for it (`AddFlags { nuw, nsw }`, `UdivFlags { exact }`, ...). Don't ship a single `BinopFlags` requiring runtime validation against the opcode - the type system should make invalid combinations *unspellable*.
- **AsmWriter print form matches `lib/IR/AsmWriter.cpp` byte-for-byte.** Read the matching `printInstruction` arm before adding an opcode formatter, and lock at least one fixture against the upstream-canonical text via `assert_eq!(format!("{m}"), expected)`. Flag print order, whitespace, and trailing punctuation all match the C++ reference.

- **No emojis**, no decorative comments, no boilerplate `mod tests` blocks unless they contain real tests.

## Development Commands

Run from the repository root.

**Pin the toolchain: CI installs rustc 1.96.0 (`dtolnay/rust-toolchain@1.96.0`
in `.github/workflows/ci.yml`), so every gate runs as `cargo +1.96.0`.** This is
not optional hygiene, and it is not automatic: there is **no
`rust-toolchain.toml`** in the repo, so a bare `cargo` picks up whatever
default toolchain is installed. `rust-version = "1.96"` in
`[workspace.package]` is the MSRV declaration, not a pin. Spell the `+1.96.0`
every time. The trybuild `.stderr` fixtures under
`crates/llvmkit-ir/tests/compile_fail/` are blessed against that compiler, and a
newer rustc rewords diagnostics — running the suite unpinned produces mismatches
that look like real regressions and are not. If you ever see a `.stderr` diff,
re-run on `+1.96.0` before touching a fixture. There is **no** category of
"environmental" trybuild drift; that claim was investigated and disproved.

```bash
cargo +1.96.0 build                                                   # compile
cargo +1.96.0 build --release                                         # optimized build
cargo +1.96.0 test --workspace --all-targets --all-features           # run all tests
cargo +1.96.0 test <name>                                             # run tests matching a name
cargo +1.96.0 check --workspace --bins                                # type-check (fastest feedback)
cargo +1.96.0 clippy --workspace --all-targets --all-features -- -D warnings
cargo +1.96.0 fmt                                                     # format
cargo +1.96.0 fmt -- --check                                          # CI-style format check
cargo +1.96.0 test --workspace --doc --all-features                   # doctests
cargo +1.96.0 doc --workspace --no-deps --all-features                # rustdoc (CI runs with RUSTDOCFLAGS=-D warnings)
```

The CI gate is a *subset* of that list, in this order
(`.github/workflows/ci.yml`): `fmt -- --check`; a per-package license check
(`cmp LICENSE <dir>/LICENSE` for each workspace package in the workflow);
`check --workspace --bins`; `clippy`; `doc`
under `RUSTDOCFLAGS=-D warnings`; `test --workspace --all-targets
--all-features`; `test --workspace --doc --all-features`; `cargo audit`. The
two `test` steps run on a push to `master`, a pull request, the merge queue and
the weekly schedule, and are skipped on a push to `dev` (they are most of a
run's minutes), so a green `dev` run means the fast checks passed, not the
suite. The plain `build` / `build --release` / `test <name>` lines above are
local conveniences. Use the workflow as the check matrix before pushing.
It also runs the strict upstream optimizer fixtures with FileCheck.
Compare any failures against the same tests on the base commit before
attributing them to a change.

**Do not set `CARGO_INCREMENTAL=0`.** Leave the cache alone; the gates are fast
enough without disabling it, and forcing full rebuilds on every run wastes
wall-clock on a machine that may be running other work.

`llvmkit-ir/build.rs` calls `llvmkit-tablegen` to generate the intrinsic
tables from vendored LLVM 22.1.4 `.td` files. Keep `orig_cpp/` read-only and
outside the build.

## Commits

- Conventional Commits: `type(scope): summary` — `feat`, `fix`, `docs`, `test`, `refactor`, `chore`. Append `!` after the scope for a breaking change (`refactor(ir,asmparser)!: lookups are bare nouns`). The scope names the workstream or cycle slice.
- Cite the doctrine id (`D1`–`D11`) in the body whenever a change turns on one.
- `CHANGELOG.md` is a placeholder until the next version is released — write no entries in it. The project is pre-1.0, so breaking changes are expected: the commit flags each one (`!`) and its body spells out what broke and what replaces it.
- Every new `#[test]` gets its `UPSTREAM.md` row in the same commit (Doctrine D11).

## Testing & QA

The workspace has integration tests, module tests, and doctests. Per-test
provenance lives in [UPSTREAM.md](UPSTREAM.md). Use the pinned test commands
above for current results.

**Tests are ported, not invented.** Every new opcode, predicate, or instruction lands with tests sourced from one of the upstream LLVM trees:

1. **`orig_cpp/.../llvm/test/Assembler/*.ll`** - the canonical round-trip / format fixtures. Each `.ll` is `RUN: llvm-as | llvm-dis | FileCheck %s` upstream; the `; CHECK:` directives spell the canonical AsmWriter output. The `.ll` parser now reads ordinary compiler output, so a fixture can be driven end-to-end — parse it, verify it, and assert `format!("{m}")` byte-for-byte — as `tests/parser_corpus.rs` does; building the module programmatically and asserting the printed form is still the right shape for a construct the parser deliberately does not model. Vendor the fixture under `crates/llvmkit-asmparser/tests/fixtures/upstream/` and add a row to `crates/llvmkit-asmparser/tests/fixtures/parser_corpus_manifest.txt` citing the upstream path (its header documents the row format); there is no `tests/fixtures/llvm/` directory.
2. **`orig_cpp/.../llvm/unittests/{IR,ADT}/*Test.cpp`** - GoogleTest-flavoured unit tests for `IRBuilder::Create*`, `ConstantInt::get`, `APFloat`, `APInt`, etc. Each `TEST(*, Foo)` translates to a Rust `#[test]` mirroring the structural assertions (operand wiring, flag bits, result types).
3. **`orig_cpp/.../llvm/test/Verifier/*.ll`** - negative tests: malformed IR that LLVM's verifier rejects. Useful for `IrError` coverage on builder methods that surface domain rules.

**Port faithfully: no deviation in logic.** "Ported" means the Rust test makes the *same assertions about the same values* as the upstream one — same inputs, built the way upstream builds them; same expected results, spelled the way upstream spells them; same comparison. Do not substitute your own oracle for upstream's. Precomputing the expected values by another route (a script, a hand-derived bit pattern, a different API) turns a port into an invention that merely looks like one, and it silently tests your derivation instead of LLVM's answer. If the port is blocked because llvmkit cannot yet express what the fixture is written in, that gap is the finding — close it, or record it — rather than routing around it. Only the surface syntax may change.

**Do not invent `.ll` strings or test scenarios** unless upstream genuinely lacks coverage for the construct. When that happens, say so inline — state what upstream does not cover and why the case still needs pinning — and cite the closest upstream test family (e.g. `IRBuilderTest::CreateStepVectorI3` for arbitrary-width tests). A test that pins an *llvmkit-specific* property (an internal representation choice, a parse/print idempotence law) is legitimate under this rule, but it must say that it has no upstream counterpart rather than implying one.

**Test provenance registry.** Every new `#[test]` ships with a doc comment citing the upstream LLVM file, fixture, or `TEST(...)` it ports. The registry lives at `UPSTREAM.md` (repo root) and is the authoritative answer to "where does this test come from?" for every test that has a row; its coverage is not total, and the tests that still carry no row are the frozen `crates/llvmkit-ir/tests/fixtures/upstream_provenance_debt.txt`. After adding a new test, append the row in the same commit. Doctrine D11 (full prose in `README.md`, worked examples in `docs/type-safety-vs-llvm.md`) makes this rule mechanical — `crates/llvmkit-ir/tests/upstream_registry_drift.rs` fails a test with neither a row nor a debt line: a test without a citation is a defect, not a stylistic gap.

**Every count and every completeness claim carries its derivation.** A number, or an "all / every / none / the rows now say so" claim, written into `docs/`, `UPSTREAM.md`, a commit message or a test doc comment must sit next to the command that produced it and the commit it was measured at. Nothing in CI reads any of these files, so a figure that was true once decays silently, and a sweep that covered part of a class reads as though it covered all of it. This has gone wrong repeatedly: the 2026-08-20 fix rounds corrected such claims in this registry's own header, in `docs/divergences.md` entry 88, in `docs/future-work.md`'s `mirror`-rows section and in `CHANGELOG.md` — several of them written by the same commit that repaired an earlier one, and one of them stale on the day it was written because a sibling commit in the same round had already moved the tree. So: re-derive rather than copy, including from this file, and when a claim cannot be made exactly true, write the measured figure and the reason instead of rounding the claim up.

**A fix lands with whatever should have caught the bug — resolve, never patch.** Before calling a finding done, ask it out loud: *what would have failed if this were wrong?* If the answer is "nothing", or "something that exists but is too weak", **that gap is part of the finding and lands in the same commit** — not as a follow-up, not as a row in `docs/future-work.md`. A recorded weakness is not a resolved one; being written down is exactly what lets one keep hiding defects while looking handled. Two shipped this way in the 2026-08-21 rounds: a diagnostic carrying upstream's message verbatim but anchored at an unrelated line, because the corpus `error=` oracle matches message text by containment and ignores position — a weakness already recorded — and a regression test that pinned its bug with a *named* value when only an unnamed value reproduced it. Both fixes were correct; both detections stayed blind. **This binds hardest on findings that look trivial.** Severity governs how loudly a finding is reported, never how deeply it is fixed.

**An assertion of absence is a claim and needs a command.** "This is unrecorded", "nothing pins this", "no caller does X", "there is no entry to delete", "no upstream fixture covers it" — run the search, paste it beside the claim, or do not write the sentence. This has shipped twice: a task brief declared a defect unrecorded while `docs/divergences.md` entry 108 had named it for a day, and a routine was called uncalled because the grep used a name it does not have. The converse matters as much: when a search *does* find something, read what it actually asserts before counting it as coverage. Entry 108 named its defect exactly and covered two of that defect's eight parts. **Recorded is not covered, and existing is not sufficient.**

Categories below are the *shape* of testing; their content always sources from the upstream tree above.

- **Unit tests** (`#[cfg(test)] mod tests` in each module) for type interning, constant folding, instruction construction.
- **Round-trip tests** — `crates/llvmkit-asmparser/tests/parser_corpus.rs` drives `tests/fixtures/parser_corpus_manifest.txt`: each row names a fixture, its upstream provenance, an optional `expect=<file>` of canonical AsmWriter output, and `status=pass|reject|xfail-parse|xfail-verify` (a `reject` row also takes `error=` and `loc=` pins; the manifest's header defines every option). Passing rows must parse, verify, and print/re-parse/print to the same bytes, and match the checked-in expected output byte-for-byte where one is named. The LLVM repo's own `llvm/test/Assembler/*.ll` files are good seed material — copy specific files in as needed; do not pull the whole `test/` tree.
- **Compile-fail tests** — `crates/llvmkit-ir/tests/typestate_compile_fail.rs` drives the trybuild fixtures in `tests/compile_fail/` (`llvmkit-asmparser` has its own driver, `crates/llvmkit-asmparser/tests/parse_error_compile_fail.rs`). A new type-level law lands with a fixture that proves the *wrong* program does not compile; the blessed `.stderr` is part of the lock. Bless only on `+1.96.0`.
- **Byte-lock tests** — a printed-IR example under `examples/` is paired with a test asserting `format!("{m}")` against the expected text, so a formatting regression cannot land silently.
- **Conformance tests** for the parser by comparing against the C++ behavior described in `LLParser.cpp`. When the Rust parser disagrees with the reference, the reference wins unless the disagreement is a deliberate, documented Rust-side improvement.
- **Property tests** (`proptest`, a dev-dependency of `llvmkit-ir`; used today by `tests/ssa_builder.rs`) for generative coverage: build a random valid module, print it, parse it, assert structural equality.

Do not commit code that breaks any gate in **Development Commands** above — run them as `cargo +1.96.0`.

## Important Files

- Root `Cargo.toml` — workspace definition: `[workspace]` members + `[workspace.package]` (version, edition 2024, `rust-version = "1.96"`) + `[workspace.dependencies]`.
- `crates/<crate>/Cargo.toml` — per-crate manifest; pulls shared values via `workspace = true`.
- `crates/<crate>/src/lib.rs` — crate root. Each crate begins with `#![forbid(unsafe_code)]`. No workspace crate uses FFI or `llvm-sys`, and there is no `unsafe` block anywhere in our code.
- `.github/workflows/ci.yml` — the gate. Pins rustc **1.96.0**; run everything locally as `cargo +1.96.0`.
- `README.md` — user-facing docs and the authoritative prose for Doctrine D1–D11.
- `UPSTREAM.md` / `ROADMAP.md` / `docs/` — per-test provenance, roadmap, design notes. (`CHANGELOG.md` is a placeholder until the next release; the commit history is the record of changes.)
- `.gitignore` — ignores `/target`, `/orig_cpp/`, `/build/`, plus the local tooling scratch dirs (`/.worktrees/`, `/.superpowers/`, `/docs/superpowers/`). `Cargo.lock` is **committed** (the workspace ships binaries / examples).
- `orig_cpp/llvm-project-llvmorg-22.1.4/llvm/` — read-only LLVM 22.1.4 reference. Treat as documentation, not as code.
- `build/llvm/compile_commands.json` — generated for clangd cross-navigation; do not commit.

## What an AI Assistant Should Do First

1. **Read the reference before editing.** When asked to port `Foo`, open the C++ header *and* the matching `.cpp` listed in the table above. The `.cpp` files contain invariants the `.h` doesn't show.
2. **Read the current signature, not a doc's memory of it.** The API froze at 0.0.4 after a broad reshape; any prose — including this file's historical workstream summaries — can lag the tree. `grep` the `pub fn` before you call it, and check **The handle model** above before choosing between an id, a view, and a borrowing handle.
3. **Run gates as `cargo +1.96.0`.** A `.stderr` mismatch on an unpinned toolchain is not a regression.
4. **Search before inventing.** If you need a utility (e.g. small-string optimization, bit reader), check whether `std` or a well-known crate already provides it before writing it.
5. **Prefer one well-modeled subsystem over many half-modeled ones.** A complete, idiomatic `Type` + `Context` pair is more valuable than stubs for `Type`, `Value`, `Module`, `Function`, and `IrBuilder` simultaneously.
6. **Surface uncertainty.** If a C++ behavior is ambiguous (e.g. silent overflow vs. assertion), state the choice and the rationale in a comment. Do not silently pick.
7. **Do not import LLVM via FFI** to "validate" Rust output. The Rust implementation must stand on its own; cross-checking against `llc` / `opt` is fine as an external manual step but must not be a build dependency.
8. **LSP-first for cross-file refactors.** Use `lsp rename` for symbol renames (cross-crate, cross-module), `lsp references` to find every consumer before changing a public signature, `lsp diagnostics file:"*"` after substantive edits to catch stragglers, and `lsp code_actions` for missing-trait-impl / missing-import suggestions. Regex / `sed` is the right tool only for doc-comment markdown links and similar non-symbol text - never for code-symbol changes.
