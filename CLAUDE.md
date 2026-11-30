# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

`AGENTS.md` is the exhaustive reference — API laws, translation idioms, per-workstream history. This file is the operating manual: what to run, how the pieces fit, and which rules fail CI or a review. When the two disagree, check the tree and fix whichever is stale.

## What this is

A from-scratch Rust reimplementation of LLVM IR — **not** a binding. Nothing links `libLLVM` or `llvm-sys`; every crate is `#![forbid(unsafe_code)]`. Behavior is ported from the read-only C++ tree at `orig_cpp/llvm-project-llvmorg-22.1.4/llvm/`, which is documentation, never built. Tracking LLVM 22.1.4, workspace version 0.0.4 (unreleased).

Out of scope: code generation, target backends, linking. In scope and merely unfinished: optimization transforms, a runnable pass pipeline, bitcode. Python/Java bindings are **planned**, not out of scope — never write otherwise in user-facing docs.

## Commands

Every gate runs on the pinned toolchain. CI installs rustc 1.96.0; an unpinned run rewords trybuild `.stderr` diagnostics and produces mismatches that look like regressions and are not. If you see a `.stderr` diff, re-run on `+1.96.0` before touching a fixture.

```bash
cargo +1.96.0 test --workspace --all-targets --all-features    # full suite
cargo +1.96.0 test -p llvmkit-ir --test ap_float               # one integration file
cargo +1.96.0 test <substring>                                 # one test by name
cargo +1.96.0 clippy --workspace --all-targets --all-features -- -D warnings
cargo +1.96.0 fmt --all
cargo +1.96.0 doc --workspace --no-deps --all-features         # CI adds RUSTDOCFLAGS=-D warnings
cargo +1.96.0 test --workspace --doc --all-features            # doctests
cargo audit
```

The CI gate (`.github/workflows/ci.yml`) is `fmt -- --check`, a per-package license check, `check --workspace --examples`, then the clippy, doc, test, doctest and audit lines above; the `test -p …` and `test <substring>` lines are local conveniences, not gates. The two test steps are skipped on a push to `dev` (they are most of a run's minutes) and run on a push to `master`, on pull requests, the merge queue and the weekly schedule — a green `dev` run means the fast checks passed, not the suite. Baseline on the pin: **zero failures, zero warnings**. Trybuild fixtures live in `crates/llvmkit-ir/tests/compile_fail/` and are registered in `tests/typestate_compile_fail.rs`; a fixture that is not registered there does not run — so the registration list, not the directory listing, is what to read. (`llvmkit-asmparser` has its own driver, `crates/llvmkit-asmparser/tests/parse_error_compile_fail.rs`.) No suite, fixture or registry totals are written in this file: they moved on almost every commit and were wrong more often than not. Run the gate.

- **Do not set `CARGO_INCREMENTAL=0`.** Leave the cache alone; other work may be running on this machine. Release builds — every gate's profile — are already non-incremental here: the repo's `.cargo/config.toml` sets `[profile.release] incremental = false`, overriding a machine-wide setting that kept an incremental cache per target for each of `test`, `check` and `clippy` and filled the disk.
- `llvmkit-ir` has a `build.rs` — it expands the vendored `crates/llvmkit-tablegen/tablegen/` `.td` files into intrinsic tables (~2 s). Keep it; the `.td` input is 6× smaller than its output.

## Architecture

### The handle model — read this before writing any API

Three currencies, and mixing them within one subsystem is the smell to watch for:

| Layer | Shape | Lifetime |
|---|---|---|
| **Slot** | bare arena index (`ValueSlot`, `TypeSlot`, `MetadataSlot`) | crate-internal, `Copy`, no lifetime |
| **Id** | `(ModuleId, slot)` + brand — `IntValueId<W, B>`, `BlockId<R, B, Params>`, … | **storable**: `Copy + Send + 'static` |
| **View** | `(slot, ModuleRef<'ctx, B, C>)` — `IntValue<'ctx, W, B, C>`, … | **ephemeral**: borrows the module, never stored |

A view's trailing `C: Capability = Mutable` (`capability.rs`) says what it may do: `Mutable` when it was minted from `&Module<B, Unverified>`, `ReadOnly` when it came from a `Module<B, Verified>`, a `ModuleView` or a read-only pass context. A mutator is bounded `C: CanMutate`, so mutating through a verified module's handle is a type error; spellings that omit `C` mean `Mutable`, and ids carry no capability — the module an id is viewed through decides it.

`handle.id()` mints the public tagged id; `m.view(id)` / `m.try_view(id)` goes the other way. No slot leaves the crate. Inside it, a handle's or id's slot comes out only through two crate-private doors: `slot_in(owner)`, which compares modules and refuses another module's with its `Foreign*` error (an id's checked route is `ViewIn::resolve_in` / `into_stored`, and its `slot_in` shares their one comparison), and `slot_trusting_same_module()`, for reads that provably stay in one module (on `ValueId` and the metadata ids it exists only for the crate-private `StoredBrand`). `BlockId` has no unchecked door: the crate reads its own CFG's block slots through slot-level queries (`InstructionView::parent_slot`, `FunctionCfg::predecessor_slots`), and its one exception is the named door `slot_unchecked_at_marked_boundary()`. The infallible entries and read-only analyses that cannot refuse yet read a caller's slot unchecked under a counted `// boundary (F1)` / `// boundary (F2)` marker — a `BlockId` through that named door, which `tests/boundary_door_drift.rs` fails on when a call sits under no marker. Declarations and value-producing builders return **ids**. Block appenders, terminator builders and the constructors that create in no block (`CallInst::create_detached`, `CallBase::with_operand_bundles`, `BasicBlock::create_orphan`) are the deliberate exceptions — they return linear `!Copy` handles, because their job is to be consumed exactly once.

A fourth shape sits beside the three: a **witness**, a value whose existence is the proof of a precondition. `PlacedInstruction<'ctx, B>` is the one that ships — an `InstructionView` paired with the block it was in — and the five entries that insert or move relative to an instruction take it, so "this instruction was never in a block" is a compile error rather than a run-time refusal (`InstructionView::parent` is `Option`, porting the null `Instruction::getParent`). A witness has no public constructor; it is minted checked (`InstructionView::placed`), totally (`Instruction<Attached>::placed`), or checklessly by the walk that already knows the block (`BasicBlock::placed_instructions` / `BasicBlockView::placed_instructions`). Know its ceiling before reaching for the pattern again: llvmkit mutates through `&Module` with interior mutability, so a witness proves *was placed*, never *is placed* — the entries re-read the current block and still refuse a stale witness. Only exclusive access freezes mutable state, which is why the stronger form is a layout session and is recorded, unbuilt, in `docs/future-work.md`.

`Module<B: ModuleBrand, S = Unverified>` has **no lifetime parameter**: it owns `Box<ModuleCore>`, is `Send`, and moves into structs, `Vec`s, and threads. `S` is the verification typestate. None of the ways to make one is closure-scoped — `module_new!`, `Module::branded::<B, _>`, `Module::dynamic` all return an owned value (`parse_dynamic` / `parse_into` are the owned parser entries; only the parser's `parse_assembly*` closure forms remain closure-shaped, because `ParsedModule` borrows the module).

A brand is a bare unit struct (`pub trait ModuleBrand: 'static {}`). Two modules with **distinct** brands cannot exchange operands — a type error. Where they deliberately **share** one (every `Module::dynamic` is `DynBrand`), the `ModuleId` tag is the backstop: `IrError::ForeignValueId`, `None` from `try_view`, or a deterministic `view` panic. New brand-generic types derive **`Branded`** (from `llvmkit-macros`), never the std traits — a std `derive` bounds every type parameter, silently reintroducing bounds a bare brand no longer satisfies, and the compiler blames the *use* site.

### Crate graph

`llvmkit-ir` is the bulk (data model, builder, verifier, AsmWriter, analyses, passes) and `llvmkit-asmparser` (lexer + `.ll` parser) sits on top of it; `llvmkit` re-exports both plus `llvmkit-support` as the umbrella.

Note the edge that is **not** there: `llvmkit-ir` does **not** depend on `llvmkit-support` — it names no `llvmkit_support` path anywhere. Support (spans, `SourceMap`) enters at `llvmkit-asmparser`, which needs it for token spans and diagnostics, and at the umbrella. Do not draw the graph as a single support→ir→asmparser chain.

`llvmkit-macros` is a **required** dependency of `llvmkit-ir` and `llvmkit-asmparser` (proc-macro crates run in `rustc` and contribute nothing to the artifact). The `macros` feature is `llvmkit-ir`'s, forwarded by `llvmkit`'s own `macros` feature; both default on, and both gate only the user-facing re-exports, never whether the proc-macro crate is built. `llvmkit-tablegen` is a **build**-dependency of `llvmkit-ir` (via `build.rs`) and is absent from the runtime graph.

### Parser ↔ printer contract

`format!("{module}")` must match `AsmWriter.cpp` byte-for-byte, and printed output must re-parse. Both halves are locked: byte-lock tests pin `examples/*.rs` output, and `parser_corpus.rs` drives a manifest of fixtures that must parse, verify, and match checked-in expected text. Ordinary `clang -O0`/`-O2` output parses today; `attribute_td_drift.rs` fails CI if the attribute keyword table drifts from the vendored `Attributes.td`.

When adding an opcode formatter, read the matching `printInstruction` arm first. A parser/printer disagreement is a bug in ours unless it is a documented deliberate improvement.

The `^N` **module summary index** follows the same split, and its model lives in `llvmkit-ir` (`module_summary_index.rs`), not in the parser crate — upstream's own layering, since `AsmWriter.cpp` prints it. `^N` numbers are *not* stored: `SlotTracker::processIndex` re-derives them on output from sorted module paths, then ascending GUIDs, so input order is not preserved. `Module`'s `Display` does not append an index; a caller reproducing `llvm-dis` prints the module and then `ParsedModule::summary_index`.

A caution the summary work paid for twice: **an upstream `.ll` `CHECK` block is a pipeline's output, not `AsmWriter`'s.** Several `test/Assembler` fixtures run through `llvm-as | llvm-dis`, and the bitcode writer drops fields the printer would emit (`relbf` on a combined summary, memprof stack ids under `-combined-index-memprof-context=false`). Check what the fixture's `RUN` line does to a field before treating a mismatch as a bug.

### Pass model — capabilities, not declarations

Use typed handler parameters for new passes. The inspect, two-phase, and
iterative function and module adapters use the same analysis managers and
capability rungs. A handler can request `VerifiedRead` for instruction memory
queries. A live read cannot cross into an editor phase.

A pass declares a **rung** (`Inspect` / `PatchBody` / `ReshapeCfg` / `RewriteModule`) plus its `Requires` analyses, and writes one `run(cx)`. Preservation is **derived from the rung, never declared** — the report constructor is `pub(crate)`, so over-claiming is unspellable. An `Inspect` context has no `cx.mutate()` at all. A pipeline's output typestate is likewise derived: any mutating member downgrades the module to `Unverified` until `verify()` runs again.

`pass_pipeline.rs` parses pipeline strings into an erased AST (`PassPipeline`, a port of `parsePipelineText`). `pass_builder.rs` resolves the AST into a runnable `DynModulePipeline` / `DynFunctionPipeline` (`parse_module_pass_pipeline` is `opt -passes=`). The registry is the closed enums `RegisteredModulePass` / `RegisteredFunctionPass`. A new transform is runnable from text once it has a variant there. A name upstream registers and llvmkit does not is refused as unknown (`docs/divergences.md`). So the transform work is gated on porting passes, not on plumbing. The named recipes (`cleanup-min`, …) are still data only, because most of their passes are not ported.

## Rules that fail CI or review

These are not style preferences. Each has a lint, a test, or a reviewer behind it.

- **No `#[allow(...)]` in any form** — not `dead_code`, not `clippy::*`, not `cfg_attr`-wrapped. Fix the code; silencing the compiler is silencing the codebase.
- **No `unsafe`, no FFI, no `as` casts, no pointer identity, no runtime panics in production paths.** `unreachable!("…invariant…")` only where the branch is provably dead by construction. `Module::view` is the one sanctioned panic, paired with `try_view`.
- **Fallibility honesty.** A return type is a claim. No `IrResult` on an infallible operation, and never a silent no-op or swallowed error. The first half is enforced: `clippy::unnecessary_wraps` is denied workspace-wide (root `Cargo.toml`, `[workspace.lints.clippy]`) and checks public functions too (`clippy.toml`'s `avoid-breaking-exported-api = false`), so a `Result` or `Option` that is always `Ok` / `Some` fails clippy. A wrapper kept for a sibling's signature cannot be silenced (no `#[allow]`): restructure the call site instead — a `match` arm that wraps `Ok(…)`.
- **Public enums are exhaustive. No `#[non_exhaustive]`, anywhere.** It buys non-breaking additions by handing every downstream `match` a `_ =>` arm, and on an error type that arm is where a caller is forced to describe an outcome it has no vocabulary for — a 56-variant return once obliged the parser's brand mapper to write an arm for 54 unreachable variants, and it filled that arm by stuffing a stringified `IrError` into an I/O error with `ErrorKind::Other`. Adding a variant is a breaking change, flagged in its commit (`!` after the scope) under the pre-1.0 policy; that is the intended signal, not a cost to engineer around. Model a genuinely unbounded namespace with an open **variant** (`MetadataAttachmentKind::Custom`), never an open enum.
- **No loose types.** A closed set of values is an enum; values that travel together are a struct. A string, a bare integer, a `bool` or a tuple never stands in for either. Concretely:
  - A new error condition gets its own `IrError` / `ParseError` variant with typed fields. `IrError::InvalidOperation { message }` and the parser's string diagnostics (`ParseError::Message` / `Expected`) are legacy: add no new site. Upstream's diagnostic text is still matched byte-for-byte, as the variant's `Display`, not as its payload.
  - A field naming one of a closed set (`target: "linkage"`) is an enum. A type carried by an error is `RenderedType` or `TypeKindLabel`, never a `String`.
  - No sentinel values (`u128::MAX` for "too wide", `0` for "none"): use `Option` or an enum.
  - A public function returns a named struct, never a tuple of two or more values.
  - A public function's behaviour flag is a two-variant enum (`ctlz(x, ZeroIsPoison::Yes)`, not `ctlz(x, true)`). The one exception is a setter for a flag (`set_dso_local(bool)`).
  - **Enforced**: `crates/llvmkit-ir/tests/loose_type_ratchet.rs` counts the existing sites of the string-error, tuple-return and `bool`-parameter patterns. It fails when a count rises, and when one falls, so the ceiling is lowered in the same commit. Sentinels and closed-set strings are outside its patterns and held by review.
- **No silent erasure.** A typed handle or id never widens to an erased one implicitly. Erasure is spelled `as_dyn()` / `as_erased()`, or a `_dyn` or `_erased` method. The suffix vocabulary is three-tier: typed forms carry no suffix (`int_add`); `_dyn` is the `Dyn`-marker member of a typed/erased pair (`IntDyn` / `FloatDyn` / `LenDyn` / `Dyn` — `int_load_dyn`); `_erased` is the fully-erased third tier — `Value` operands plus a runtime opcode, the vector-capable forms (`int_binop_erased`).
- **Full words, no abbreviations**: `instruction` not `inst`, `predecessor` not `pred`. Internal indices are `*Slot`; public tagged ids are `*Id`. Do not blur them. Lookups are bare nouns (`global(name)`, `function::<R>(name)` — C-GETTER); `get_` appears only in the std-consistent `get_or_insert_*` entry points, and accessors never take a `get_` prefix.
- **Cite by symbol, never line number — upstream *and* our own tree** — in comments, rustdoc, tests, `UPSTREAM.md`, and `docs/`. `// Mirrors LLParser::parseTopLevelEntities (LLParser.cpp)`. Upstream coordinates rot the moment the vendored tree moves; coordinates into our own files rot faster, by the next refactor. Both spellings count: a `line N` phrase after a path or symbol, and a path with a colon and a number. **This one is enforced** — three cases in `crates/llvmkit-ir/tests/upstream_registry_drift.rs` cover `UPSTREAM.md`, every Rust comment, and the live `.md` pages, so a coordinate fails a test rather than rotting quietly. One exemption is deliberate and the tests already know it: dated evidence blocks (`<details>` / `Correction from verification` in `docs/divergences.md`, and all of `docs/design/`) — those numbers are the record of one verification pass, not a claim, so do not "clean them up". Prose whose *subject* is line numbering keeps its numbers.
- **Counts and completeness claims carry their derivation.** Any number, or any "all / every / none / now say so" claim, written into `docs/`, `UPSTREAM.md`, a commit message or a test doc comment names the command that produced it and the commit it was measured at. Nothing in CI checks these — re-derive rather than copy, this file included. Procedure, and the tool-hazard table that makes a count wrong before you write it: the `claims-and-counts` skill. Full rule in `AGENTS.md` under **Testing & QA**.
- **Resolve, don't patch — and this binds hardest on the small findings.** A fix lands with whatever should have caught the bug. Ask it out loud: *what would have failed if this were wrong?* If the answer is "nothing", or "something that exists but is too weak", that gap is part of the finding and lands in the same commit — not as a follow-up, not as a backlog row. **A recorded weakness is not a resolved one**; being written down in `docs/future-work.md` is precisely what lets one keep hiding defects. Two shipped this way: a diagnostic carrying upstream's exact message anchored at an unrelated line, because the oracle asserting it matched text and ignored position; and a regression test pinning a bug with a *named* value when only an unnamed value reproduced it. Both fixes were correct and both detections stayed blind. The severity of a finding sets how loudly it is reported, never how deeply it is fixed.
- **Assertions of absence are claims, and need a command.** "This is unrecorded", "nothing pins this", "no caller does X", "there is no entry to delete" — run the search and paste it, or do not write the sentence. This has shipped twice, once in a task brief that declared a defect unrecorded while `docs/divergences.md` had named it for a day. And when a search *does* find something, read what it actually covers: an entry that names your defect may cover a fraction of it. Recorded ≠ covered.
- **A premise in a brief is a check that will not happen.** Where code lives, where a value came from, what a routine is reached from, how many edits a fix needs, what an existing entry covers — in a plan, task spec, handoff or review finding these are claims someone else will act on without re-deriving them. Verify and paste the evidence beside the claim, or convert the premise into the executor's first step. **Do not hedge it instead** — a hedge moves your uncertainty to someone with less context. Every observed failure came from an agent who had *already read* the refuting code; three shipped in one session, two contradicted by a block already on screen. Run every command a brief contains before the brief ships: that is how a `sed` anchor off by one line, and a type claimed in the wrong crate, were both caught. Procedure: the `briefs-and-premises` skill.
- **Doctrine D1–D11** governs every public API (full prose in `README.md`, short list in `AGENTS.md`). Cite ids in commits and reviews.

## Testing

**Tests are ported, not invented** (D11). Source them from `orig_cpp/.../llvm/test/{Assembler,Verifier}/*.ll` or `unittests/{IR,ADT}/*Test.cpp`.

**Port faithfully — no deviation in logic.** Same inputs, built the way upstream builds them; same expected results, spelled the way upstream spells them; same comparison. Do not substitute your own oracle — precomputing expectations by another route tests your derivation instead of LLVM's answer, and produces an invention that looks like a port. If the port is blocked because llvmkit cannot express what the fixture is written in, *that gap is the finding*: close it or record it, do not route around it.

The same standard binds the **routine** you are porting, not only its tests — same control flow, same branch order, same guards, each diagnostic at the same point and token. See the `porting-from-orig-cpp` skill.

Genuinely llvmkit-specific tests (an internal representation choice, a parse/print idempotence law) are legitimate — but must say they have no upstream counterpart rather than implying one.

Every `#[test]` needs a doc comment citing its source and an `UPSTREAM.md` row **in the same commit**.

Test shapes in use: unit tests per module, manifest-driven round-trip corpus, trybuild compile-fail fixtures (a new type-level law lands with a fixture proving the wrong program does not compile — bless `.stderr` only on `+1.96.0`), byte-lock tests on examples, and `proptest` generative coverage.

## Commits

Conventional Commits — `type(scope): summary`, `!` after the scope for a breaking change. Cite the doctrine id when a change turns on one. The project is pre-1.0, so breaking changes are expected: the commit flags each one (`!`) and its body spells out what broke and what replaces it. `CHANGELOG.md` is a placeholder until the next version is released — write no entries in it. Version labels must not overclaim — pre-1.0 means the next patch version, never a marketing number.

## Skills

Project skills live in `.claude/skills/`. Reach for them by the moment you are in, not by topic:

- about to read `orig_cpp/` to decide what llvmkit should do — a port, a diagnostic change, a parity review, or explaining why the two answer differently → `porting-from-orig-cpp`
- about to write a number, or an "all / every / none" sentence, into a tracked file, a commit message or a report → `claims-and-counts`
- about to write a plan, task spec, handoff or review finding another agent will execute — anything stating where code lives, what a value came from, what a routine is reached from, or what an existing entry covers → `briefs-and-premises`

## Where the detail lives

Each entry names the question it answers — read the section, not the file.

- `AGENTS.md` § *Rust Idioms & Translation Patterns* — how a C++ sentinel, out-parameter, union or `assert` is spelled here. Also: full API laws, workstream history, the porting anchor tables for each LLVM subsystem.
- `README.md` — user-facing docs, authoritative Doctrine D1–D11 prose.
- `ROADMAP.md` — milestones, release sequence, the crates.io checklist.
- `docs/future-work.md` — the live backlog: what is known-missing, what was deferred, and **why** in each case. Read before proposing work that looks unfinished; it is often deliberate.
- `docs/divergences.md` — the behavioural-difference ledger: every place llvmkit's observable behaviour differs from the vendored tree, graded by severity (`rejects-valid` is the worst). Distinct from `future-work.md`, which is unimplemented features. Every entry **and its evidence block** is a hypothesis with a citation, not a fact.
- `docs/fixture-coverage.md` — every `llvm/test/Assembler` fixture classified `ported` / `blocked-model` / `N/A`, each blocked row naming its gap. The completeness proof behind the corpus manifest, and the one place the per-class and per-gap tallies are derived rather than restated.
- `UPSTREAM.md` — per-test provenance registry. Coverage is **not** total and the header says so, without a figure: the residue is inherited from the type-safety and pass-API programs, and the header names the commands to derive any count you need. A missing row means missing *provenance*, never "no upstream counterpart". `crates/llvmkit-ir/tests/upstream_registry_drift.rs` keeps the rows' own targets resolvable.
- `docs/inkwell-migration.md` — per-API delta against inkwell.

## Before you start

1. **Read the reference before editing.** Porting `Foo` means opening the C++ header *and* the `.cpp` — the invariants live in the `.cpp`.
2. **Read the current signature, not a doc's memory of it.** The API settled at 0.0.4 after a broad reshape; any prose can lag the tree. `grep` the `pub fn` before calling it.
3. **Prefer one well-modeled subsystem over many half-modeled ones.** Do not add empty stub files.
4. **Surface uncertainty.** If a C++ behavior is ambiguous, state the choice and the rationale in a comment rather than silently picking.
