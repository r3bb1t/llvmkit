# When the program discovers its own blocks

[Index](README.md) · [Rust experiment](discover.rs) · [Earlier block states](../../experiments/block-probe/README.md) · [Late switch tests](../availability.md)

**D1–D5, D8 and draft D17.** Choose a precise meaning for the end of
input. In a graph discovered by following edges, the owner already
has to decide what to visit next. An empty worklist can yield a completed
module if it includes every source of future work. The same test would
be insufficient for an arbitrary external stream of commands.

```text
declare the signatures of Even and Odd, require both bodies
   │
   ├─ Even.entry → b1 ── default ───► b2 ──┐
   │                ▲ ├─ case 1 ────► b2   │
   │                │ ├─ case 0 ─────┐     │
   │                └─┴──────────────┴─────┘
   │                  └─ more cases → new blocks
   │                                    one calls Odd
   └─ Odd.entry → calls Even
```

A declaration may be called before the body is known. Here both
functions are internal, so each entry is explicitly requested before
any call. An external declaration stays bodyless. A first attached
block immediately requires its own terminator. See [22.1.4 declarations · `GlobalValue::isDeclaration`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Globals.cpp)
and the [earlier linkage results](../functions.md). This trial fixes
the signatures and the set of functions to isolate discovery of blocks.

## What changed in the representation

The builder owns the prefix, including an unfinished switch. A short writer
has an occupied entry. Forget it and the next visit finds the same
operations. A terminator consumes the writer. A switch takes over the
position and can acquire cases on later visits. Each case is visible
immediately. Closing that switch means the caller has supplied the last
case. A dynamic duplicate fails before adding a use or queuing a block.
The end of a list can be supplied by a normal iterator if the entire
case set is available.

Each non-entry block in this tiny language has one explicit i64 input.
Its identity is fixed on arrival. The executable edges supply the source's
current definition. The destination keeps the incoming occurrences.
Its PHI reads the entry value, the loop result or its own previous result,
according to the edge taken. Multiple edges to the same destination carry
the same source definition by construction. No final scan invents inputs
or discovers PHIs. The source records successors, the incoming index records
the corresponding use sites. Maintaining those together needs the
publication assumptions discussed separately.

The current definition is the argument or block parameter followed by
a sequence of operations. Even after a writer ends, a map entry retains
its original instruction index. An add of zero keeps that same ID. No
backedge rewrites an existing expression. This tests persistent append-only
definitions, with one variable and already known input types. It does
not design M7, infer variable liveness or replace LLVMKit's SSA algorithm.

[LLVM 22.1.4 PHIs · `Verifier::visitBasicBlock`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp)
and [main · `Verifier::visitBasicBlock`](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/lib/IR/Verifier.cpp)
count occurrences. In [Mergen’s `solvePath`](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/analysis/PathSolver.ipp)
switch cases arrive over time. Its [snapshots in `branch_backup_impl`](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp)
are held per source. [bin_lift's session · `Session::step`](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/session.rs)
borrows a backend for individual steps. A frontend can choose its own
application state and lookup policy. Neither a CPU abstraction nor a
mandatory event protocol belongs in LLVMKit.

## Where completion happens

The [driver](discover.rs) selects the first or last outstanding block
and then visits pending switches. A completed view is available only
when no requested destination, open block or unfinished switch remains.
It reads the existing graph in place. There is no fallible finish call.
There is a real distinction between more work and completion, represented
by the iteration result. This is a fit for a client already driving such
a loop. Requiring this of a simple expression builder would add ceremony.
A client that repeatedly abandons work can fail to make progress. There is
no automatic retry of consumer code. The bounded test driver stops on
non-progress. A library must never insert a fallback return.

Minimal counterexample for an unrestricted builder: one execution creates
a sibling, another does not. Both execute the identical final `ret` on
the current block. The sibling may have been forgotten. A return type
seeing only this block cannot distinguish them. Transferring the remaining
work in the type works for a fixed graph. For an unknown graph, ask the
owner which state actually holds. If arbitrary handles can be resumed in
any order the caller can still observe unfinished work. Calling that
observation `export` does not eliminate a check.

## Reproduce

At LLVMKit source `e9b0f0af`, from here run `python3 trial.py discover`
and `python3 trial.py discover stable`. Both Rust 1.96 and 1.101 reject
3 invalid programs. The 8 outputs per compiler cover 2 visit orders at
widths 2, 4, 16 and 128. LLVMKit parsed and verified them. The driver
checks actual labels, mutual calls, duplicate rejection and PHI
multiplicity. The caller stores a result, forgets a writer, revisits
that block, forgets a partial switch and continues it after other blocks.
Fixtures use assertions, a hard progress bound and known nonzero labels.
The trial omits arbitrary operands, cross-owner ID admission, layout
details, exception edges, edits and interruption protection. An appending
write interrupted between removing the prefix and inserting the body
would be unsafe for subsequent publication. Do not copy this storage
transition to production.

Rust-analyzer at `e9b0f0af` resolves `seal_block`'s call to
`complete_block` via [the lookup script](lookups.py). Compare [sealing · `seal_block`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs)
with [the current final scan · `finish`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs)
and [an operandless PHI on first read · `read_variable_in`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs).
[Cranelift's finalize](https://github.com/bytecodealliance/wasmtime/blob/85de7f208d80ddbce37ae7457bd836ed88af250c/cranelift/frontend/src/frontend.rs) checks filled and
sealed status in debug builds. Its [SSA fallback](https://github.com/bytecodealliance/wasmtime/blob/85de7f208d80ddbce37ae7457bd836ed88af250c/cranelift/frontend/src/ssa.rs)
can supply zero. Preserve the caller's choice of incoming values.
A late case may invalidate an inferred constant. Keep the parameter ID
and scope that inference to its observed predecessors.
