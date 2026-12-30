# Integer availability and diagnostics

This isolated Rust experiment tests whether arguments, known constants and ordinary results appended to the fixed entry can keep their availability across writer loans. It uses a small trace instead of an LLVM backend. No llvmkit source is required.

## Reading the examples

Start with `src/main.rs`. Compare the variables `base`, `local`, `folded` and `unfolded` against the rust-analyzer hovers in `results/hover.txt`. A helper shared by the entry and regular writers is shown in `bump`. The additional compilation control in `chain.rs` checks that an arithmetic helper can reuse its intermediate results without adding bounds for each operation. The scope selection logic promises an output that is available at the same point.

| Expression | Scope inferred in this model |
| --- | --- |
| Function argument | AllBlocks |
| Typed literal | Constant |
| Ordinary add in the entry | AllBlocks |
| Ordinary add in a branch, even on two function-wide operands | ThisWriter |
| Two known constants with Fold | Constant |
| Two known constants with NoFolder | AllBlocks in entry, ThisWriter elsewhere |
| Explicit .id() | IntId retaining owner and exact width |

ThisWriter lasts for one exclusive loan, including successive appends. Keep an ID before releasing the writer to resume with a check. A scoped writer can return an AllBlocks value or a Constant intact. A result whose scope is the inner writer cannot escape it. A constant argument to a nonconstant operation need not make its result constant.

The model also simulates a conditional reuse of the left operand in x + 0. Because a constant's *value* is known only at runtime, the conservative result in a branch is ThisWriter. The explicit for_all_blocks query can recover the same definition with a wider guarantee. It also distinguishes a genuine branch-local add. This query is separate from the counter for available(id) calls. Reading nodes for folding is also separate from checking availability.

A uniform IntId register map retains identity and width. A map of AllBlocks integers retains that stronger property, at the cost of excluding arbitrary local values. No implicit cast or owner lookup makes a uniform ID usable directly.

## Diagnostic examples

See the accepted and rejected examples in `results/1.101.0/` and `results/1.96.0/`. The diagnostic for saved_id points to the use and the earlier projection to .id(). The wrong-width and non-integer cases have independent diagnostics. The model uses separate bounds for integer representation, exact width and availability, plus diagnostic attributes. Rust owns the lifetime errors. In particular a foreign function can still produce E0716 at the guard declaration.

## Reproduce

Run the following with rustup and Python 3 from this directory. The captured stable version was Rust 1.101.0. Cargo needs access to generativity 1.2.1 unless it is cached.

    python3 check.py 1.96.0
    python3 check.py 1.101.0

The script runs the trace driver, 25 accepted/rejected pairs, message checks, and a generic helper. Generated fixtures and diagnostics are in target/<toolchain>/fixtures/. The hovers are a separate LSP capture. The byte counts apply to these builds on x86_64 Linux.

## Assumptions and limits

- The function has one append-only draft, a fixed entry with no predecessors and a single exclusive writer at a time. There is one caller-created guard per function. All guarantees are bounded by that owner. The probe forbids unsafe code. The external generativity macro relies on unsafe operations internally.
- The guarantee concerns SSA availability for ordinary integer uses. It excludes insertion before an existing definition, mutable entry identity, edge-defined results such as invoke, arbitrary edits, special operand restrictions and full dominance analysis. Absence of proof is conservatively rejected.
- The draft implements only i32 and i64 traces with wrapping scalar addition. Fold and NoFolder are explicitly modeled policies. Neither is an implementation of the actual LLVM folder. No custom substitutions, interning, poison, flags, full CFG or verifier are modeled.
- The trace has fallible storage and checked node access. The shared error type is experimental. The add path does not run dynamic owner, width or position admission. No production speed, universal soundness or blanket infallibility is claimed.
- Sources checked against llvmkit 34be0f7a5faaa1a5d71c8257061cc349b2adb2e6 include ir_builder/position.rs (availability and int_add), ir_builder/constant_folder.rs and ir_builder/no_folder.rs (FOLD_SCALAR_INT_ADD), and function_signature.rs (diagnostic constraints). LLVM 22.1.4 LangRef and DominatorTree::dominates in lib/IR/Dominators.cpp provide the semantic reference.
