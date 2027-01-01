# Forking the application while keeping one construction owner

Research after [f3dce339](../README.md). Only the research crate and
disposable experiments belong to this study. No production or M7 work.

**Approved.** Three identity roles, private provisional PHIs, explicit
typed SSA retention, construction-limited history and authoritative
sealing. The location of the mutable SSA bindings and the rules for
reusing a retained operand at another position are under review.

## Questions

* Can two independent jobs assign the same variable in different blocks,
  run in either order and merge without restoring writable SSA state?
  Compare the earlier [single-block fork](../examples/binding.rs).
* Which cross-block facts survive late edges and PHI replacement? Check
  a sibling, a loop and a value legal only on an incoming edge.
* What storage and checks does an ordinary caller pay with inline,
  lazy and structurally associated SSA state? Can an owning session move
  between workers while calls retain ordinary Rust borrowing?

## Source boundaries

[Mergen](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L698-L746)
copies registers, flags, buffered facts, assumptions, a counter and a
source block. It can replace an application snapshot from the same
source. That convention cannot determine LLVM edge multiplicity.
[bin_lift Session](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/session.rs)
owns the driver's policy. The [builder trait](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/ir.rs)
and its [backend](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-llvmkit/src/builder.rs)
motivate a consumer whose state outlives a writer. These are application
examples. They supply no library-level meaning for copying a binding.

In [ssa_builder.rs](../../../../../../../crates/llvmkit-ir/src/ssa_builder.rs),
`current_def` is already keyed by block and declaration. Different
destinations can retain distinct assignments. A restored copy for the
same block can lose an intervening assignment without any change to
the edge list. [Position checks](../../../../../../../crates/llvmkit-ir/src/ir_builder/position.rs)
can report unknown on open graphs. Unknown is insufficient for a new
direct use. The [LLVM 22.1.4 dominance rules](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Dominators.cpp)
place a PHI operand's use on the incoming edge. They also distinguish
special results such as invoke. The initial grammar is ordinary i32
computations and automatic SSA.

Run `python3 navigation.py` here for [LSP source navigation](navigation.py).
See [provenance](UPSTREAM.md).

## Placement

Use [Plain](attached.rs) until the caller wants automatic SSA. An
explicit transition consumes the bare owner and returns the earlier
exclusive [Graph](../src/lib.rs) with the same module and function.
The failure arm preserves the owner. The active component holds the
only writable bindings for that function. Its ordinary and scoped loans
use the same writer. Never expose a mutable module alongside it or allow
an application to reinstall the state. This is a containment guarantee
of the tested interface. The low-level production API remains unchanged.

[Layout caller](examples/layout.rs) · [copy preparation](prepare.py) ·
[driver](study.py). Run `python3 study.py` from here at the commit
adding layout.rs. Set up Rust and rust-analyzer 1.96.0, LLVM 22.1.4 and
an executable temporary directory as in [the previous study](../README.md).
The driver builds a disposable checkout, with changes only inside that
copy. The graph-owned closure study is reused. The production workspace
and its dependencies are untouched.

| Representation | Inline bytes | Direct box payload | SSA initializations |
|---|---:|---:|---:|
| Bare owner, or before opting in | 48 | 0 | 0 |
| State embedded eagerly | 352 | 0 | 1 |
| Lazy boxed state, unused | 56 | 0 | 0 |
| Lazy boxed state, active | 56 | 304 | 1 |
| Exclusively attached owner while building SSA | 352 | 0 | 1 |

These are x86_64 Rust sizes for a single module owner with a main
function ID. The first four rows run the same ordinary two-block caller.
The eager and boxed controls initialize otherwise unused state. The
last row uses the active Graph layout, with attachment exercised by the
path examples. The module handle alone is 32 bytes. The modified
`SsaState` is 304 bytes. No table backing stores, module arenas,
allocator metadata or stack frames are included. The 304-byte box is
the pointed-to Rust object. This is no ABI or whole-process memory claim.

The copied pre-experiment block payload and the guarded block payload
both measured 80 bytes in this build. The publication cell fit within
the layout here. All ordinary controls read the graph closure guard once
for the plain branch and performed zero SSA predecessor comparisons.
They emitted identical IR returning argc + 1 and gave 2 and 3 before
and after O2. This rules out claiming zero additional work on the
guarded edge. Do not elide the guard for an untrusted independent target.

A bare function inside a general module need not reserve space for
bindings. A private, owning construction component can keep the state
inline only while active. A lazy box is attractive for heterogeneous
collections of sessions. A single uniform owner type simplifies such
storage at the cost of the empty slot and one box per active state.
The experiments measure a single function. They do not prove a
multi-function registry or a zero-cost strategy for moving many sessions.
