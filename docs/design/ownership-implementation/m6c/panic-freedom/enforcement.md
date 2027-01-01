# Enforcement experiments and limits

## Production inventory vs actual panic reachability

Run `python3 lint.py --workspace` (or add `VERBOSE=1` for locations).
The pinned Cargo Clippy library build used `--locked -p llvmkit-ir
--lib --no-deps`, default features, assertions and no test configuration.
On the unchanged crate it reported the following **diagnostics**.
Repeated macro expansions can point to the same source line. These are
neither unique defects nor a bound on reachable panics.

| Warning | Count | Example disposition |
|---|---:|---|
| arithmetic_side_effects | 558 | Check widths and signed extrema. Review APInt and count math separately from LLVM modulo operations. |
| indexing_slicing | 259 | E.g. use_list.rs:116,138. Derive a live slot from the owning structure or check actual absence. |
| expect_used | 33 | E.g. llvm_context.rs:518 arena lookup, struct_schema.rs:1770 admitted field and asm_writer.rs:4016 named struct. Carry typed references from issuance, not an expectation string. |
| unreachable | 235 | A migration inventory. A valid proof in today's code is useful evidence when replacing a representation. |
| panic | 1 | intrinsics.rs:310 checks a generated nonzero constant. The current call sites are constant initializers. A zero there fails compilation. Prefer a generated NonZeroU32 or a const-only gate. A const fn by itself can still run at runtime. |
| unwrap_used, unimplemented, todo, panic_in_result_fn | 0 | Does not cover indexing, dependency code, assertions or container growth. |

This reconciles why a nominal ban and a large inventory can coexist.
Clippy is valuable but the workspace's unnecessary_wraps policy doesn't
enforce totality. The model scored zero under these selected flags.
The deliberately bad control scored eight warnings including a guarded
increment which is provably in range. The Clippy controls leave capacity,
RefCell borrowing, destructor reborrowing, indirect calls and debug
assertions unreported by this set.

`lint.py` also runs separate processes with known failing inputs.
Capacity, add overflow, signed MIN / −1, empty indexing, conflicting
borrow, conflicting borrow in Drop, external callback and narrowing
each exited 101 in both profiles. The assertion exited 101 in debug
and 0 in release. The positive controls exited 0 in both. They include
`try_reserve(usize::MAX)`, checked indexing, checked arithmetic and a
guarded increment. No intentionally failed call runs in the real writer.

## Call graph

`VERBOSE=1 python3 gate.py` emits LLVM IR using the pinned host rustc,
then uses LLVM 22.1.4 opt's verifier and call graph. Reachability is
computed from mangled symbols, including invoke/unwind paths. Rust
comments label symbols for review. Definitions, declarations, selected
intrinsics, allocation, indirect calls and hazards have separate
treatment. Unknown external targets and indirect calls fail the candidate
gate. Missing named roots and changes to the expected hazard sets fail
it too. The opt-1 run mirrors workspace optimization with checks enabled.
Here are the numbers of distinct reachable hazard **targets**.
Multiple call sites may share a target.

| Root | Debug opt 0 | Checked opt 1 | Checked opt 3 |
|---|---:|---:|---:|
| publish | 4 | 0 | 0 |
| Block::int_add | 4 | 0 | 0 |
| Block::ret | 4 | 0 | 0 |
| release (explicit teardown root) | 4 | 1 | 1 |

The optimized publish root is a leaf. The other optimized emission
roots still reach the allocation shim, allocation and allocation-error
handler. The experiment keeps these visible and forbids a deallocation
during optimized emission. Each negative variant retains a hazard,
including the old tree, owned links and the eager allocation mutation.

**Debug residuals.** The null and misalignment guards come from
dereferencing compiler-managed references and boxes, including the row
and the directory. All inputs to these private operations come from
valid references or initialized standard Boxes. No numeric label is
converted back into a reference. The nounwind formatting path is a
precondition check in `Alignment::new_unchecked` inside Box deallocation.
The compiler supplies the layout of a sized type, whose alignment is
a nonzero power of two. LLVM ctpop counts its set bits. The deallocation
edge in debug publish arises through generated cleanup. No row or
directory entry stores arbitrary user code. The fourth target,
`panic_in_cleanup`, requires a second unwind. These are source-level
arguments under Rust and allocator contracts. They do not depend on
optimized removal.

**Teardown residual.** The optimized release root still has
`panic_in_cleanup` in recursive drop glue. Traversing the type-level
cycle cannot by itself establish reachability. At runtime Slot first
takes its boxed row, then removes the next row before the current one
is dropped. Nested Slot drop therefore sees an empty field. The only
other owning tree has a fixed 32-bit depth. The elements have private
plain data, no user Drop, no callback and no potentially failing
operation before conforming deallocation. Neither the necessary first
nor second unwind is established. Treat extra fields, trait calls or
allocator changes as a fresh review.

**Calibration.** A transitive index reaches a bounds panic through a
non-inlined function. An opaque callback is indirect. Vec push ends at
an external RawVec growth function. Only inspecting local panic symbols
would miss both. The debug graph retains a panic for the mathematically
safe guarded increment, while optimized code removes even the failing
debug-only assertion. Compare the [expanded old trace](origins.md).

This script is pinned research tooling. It does not instantiate every
generic, see all trait object or function pointer targets, link std,
reason about path conditions or prove termination. Optimizers can
fold, merge, rename or outline functions. LLVM verification checks IR
form. It cannot certify totality. The recognized symbol patterns are
version-dependent. New compiler versions require explicit recalibration.
Do not bless arbitrary new occurrences based on the same target name.
