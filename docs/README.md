# llvmkit documentation

Start with the [repository README](../README.md) for a quick tour. The
guides below describe current usage. The ledgers contain current status
alongside dated evidence, and the design records preserve earlier decisions.

For the intended implementation, start with the
[authoritative proposed D1–D18 specification](design/ownership-implementation/m6c/architecture.md).
It consolidates the earlier design records, open defects, acceptance gates
and approval boundary. D18 is mandatory. Production work awaits approval.

## User guides

| Document | What it is |
|---|---|
| [Pass and analysis guide](pass-authoring.md) | Typed handler inputs, edit phases, memory queries, and textual pipelines. |
| [Type Safety: llvmkit vs. LLVM C++](type-safety-vs-llvm.md) | The main technical reference. Maps LLVM C++ failure modes to the llvmkit type that forecloses each one, with worked "bad program" samples, the Doctrine IDs (D1–D11), and — importantly — where a guarantee is a *compile* error versus a `verify()` check. |
| [`IrStruct` derive macro](ir-struct-derive.md) | User guide for `#[derive(IrStruct)]`: generated wrappers, `StructFields<S>`, the helper attributes, and the struct shapes it rejects. |
| [Migrating from inkwell](inkwell-migration.md) | Per-API delta against the [`inkwell`](https://crates.io/crates/inkwell) crate: the three structural differences, then a row-by-row mapping of inkwell's spelling to llvmkit's. Read this before porting an existing codebase. |

## Contributor rules and ledgers

| Document | Answers |
|---|---|
| [`AGENTS.md`](../AGENTS.md) | Contributor rules, type-safety doctrines, and LLVM porting references. |
| [`CLAUDE.md`](../CLAUDE.md) | Entry point for working in the repository. |
| [`UPSTREAM.md`](../UPSTREAM.md) | Which upstream test, fixture or reference each llvmkit test came from. Coverage is a ratchet, not complete; the file says so and names the frozen debt list. |
| [`ROADMAP.md`](../ROADMAP.md) | What ships in which release, and the crates.io checklist. |
| [Future work](future-work.md) | Known gaps, deferred items, and their rationale. |
| [Known divergences from LLVM](divergences.md) | Behavioral differences with upstream evidence and severity. |
| [`llvm/test/Assembler` coverage](fixture-coverage.md) | Ported, blocked, and out-of-scope upstream fixtures. |

## Design records

[`design/`](design/) holds proposals under review and dated decisions behind shipped subsystems. These records can use filenames from before the workspace reorganization. See the [current workspace layout](../AGENTS.md#workspace-layout) to find the implementation.

| Record | Subsystem |
|---|---|
| [IR ownership feasibility slice](design/ownership-feasibility.md) | Revision 3.3, immediate construction, scoped availability, and acceptance criteria. |
| [Ownership implementation checklist](design/ownership-implementation.md) | Gates for M5, semantic instruction APIs and persistent SSA. |
| [Semantic instructions and persistent operands](design/semantic-instructions.md) | Original M6–M7 design record for classified roles, access schemas, ordinary emission and owned SSA. |
| [Classified instruction operands](design/classified-instruction-operands.md) | Decision to remove `User`, preserve semantic roles, and require classification at public operand boundaries. |
| [Memory and alias analysis architecture](design/memory-alias-architecture.md) | Approved architectural direction and staged API sketches. See the [pass guide](pass-authoring.md#analyze-memory-and-calls) for the APIs that have landed. |
| [Pass-facing type safety](design/pass-facing-type-safety.md) | The four capability rungs, the pattern-matcher DSL, pass ergonomics, and framework-witnessed analysis preservation. Also the index for the three below. |
| [Phi type-level guarantees](design/phi-type-guarantees-design.md) | Block arguments as the public phi-authoring surface, and the raw phi builders going internal. |
| [Unforgeable markers](design/unforgeable-markers-design.md) | The sanctioned-constructor family, and why the seal shipped *audited* rather than compiler-enforced. |
| [Worklist and erase-safe cursor](design/worklist-erase-safe-cursor-design.md) | The mutation-driven worklist that made `DcePass`/`InstSimplifyPass` amortized-linear without changing a byte of output. |
| [Algebraic `ParseError`](design/parse-error-algebraic-design.md) | The parser's error type as `{ kind, loc }`: no `Cow` text carrier, no I/O variants, and a drift test against the vendored `LLParser.cpp`. Design only — not yet executed. |
| [Handle-and-error rewrite notes](leftover-api-rewrite-work.md) | Historical findings from the API rewrite. Use the current type-safety guide and backlog for present-day behavior. |

## Not in this directory

`docs/superpowers/` is git-ignored working material and is **not** part of the
repository — if a document points you there, the content is unavailable, and
that is a bug worth reporting.

`docs/` also sits at the workspace root, outside every package directory, so it
is **not** included in the published `.crate` and does not appear on docs.rs.
It is a GitHub-facing tree; API documentation ships as rustdoc.
