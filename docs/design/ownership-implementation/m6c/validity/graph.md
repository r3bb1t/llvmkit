# Who owns an unfinished block?

[Validity investigation](README.md) · [Earlier factory trials](../experiments/brand-probe/factory.md) · [Forked state](../experiments/state-fork/README.md)

**D7, D8, D13 and draft D17.** Keep the pending block in its function.
Give the caller a temporary exclusive writer. A terminator consumes that writer.
An incomplete graph stays with its owner even if the caller forgets the writer.

```text
function                             caller
  open[0]   ─── lend ──────────────► add 1
  open[0]   ◄── writer ends
  open[0]   ─── lend again ────────► add 2, branch to 1
  done[0] + waiting[1]               discover block 1 later
  done[0,1] ◄─────────────────────── return from 1
                ▲
                └─ a later edge can still supply an input to 1
                   without reopening its instruction list
```

[The model](graph.rs) holds an occupied entry for the block. The application
selects a work item, chooses when to borrow again, and supplies destinations.
Each outgoing edge carries the source's value. A second edge from the same
source to the same destination contributes that same value again. This is
what a PHI needs to choose the right value on entry. The printer emits a PHI
even for one predecessor to avoid a dependence on discovery order. This is
an experiment with one changing register-sized value, independent of any policy for
placing PHIs. A matching musttail call and its return form one ending.

## Why an ordinary Rust type can still be too weak

The broken control makes two drafts with the same application role. It moves
an entire body to the wrong map. Both the role and local label type match.
A completion check can then succeed with block 0 missing. This is a failure
of the toy representation. Evidence about shipping code would require a separate reproduction.

* Distinct named owners work with direct borrowing and ordinary helpers.
  A scoped entry works with those same helpers. There is no need to change
  an integer's type or weaken its origin when a writer ends.
* For many jobs of the same type, the caller can own a closure containing
  the graph **and** state. Each visit opens that pair under one fresh
  invariant lifetime. Nest two visits and Rust rejects exchanging their graphs,
  bodies, incoming maps, completed maps or even the source stored inside an
  incoming edge. The closure can have an opaque concrete type or be boxed.
  The visitor uses dynamic dispatch once per application visit in this model.
* This works after the pair has been bound. The ordinary path still needs
  distinct origins or checked entry for foreign IDs. A role, a shared storage
  lifetime and a repeated call site supply no such guarantee. Do not require
  this visitor on a direct exclusive owner.

For the last negative test the source is one immutable `Rc<Origin<M>>`
allocation per completed source shared by its edges. A separate raw source
index could still be exchanged. This representation costs reference counts,
allocations and a name lookup during printing. It is a control for D13.
The storage choice remains open. Raw target labels remain local application
inputs. The model cannot prevent choosing a different legal target.

## Evidence and bounds

Run `python3 graph.py` and `python3 graph.py stable` here with the repository
toolchains. The LLVMKit source measured is `fc1573be` (unchanged at
`e1f116e2`). [Programs](cases.py) cover all tables of one through three labels
in this grammar and larger fixtures. [Driver](graph.py) checks 14 compiler
rejections, the broken control and 2,849 input tables. For each of two queue
orders, five ways of driving the builder agree byte for byte. There are 1,169
distinct reachable labelled programs. The driver also computes reachability,
edge order, predecessor multiplicities and expected operations independently.
[LLVMKit](read.rs) parsed and verified all 5,698 outputs on each toolchain.
Both Rust 1.96 and 1.101 reproduced the results.

The grammar fixes `i32 (i32, i1)`, two adds and an xor, with return, matching
direct tail return, branch or conditional branch. These are structural checks.
The probe includes abandonment and unwinding during a loan. It does not show
atomicity of a panic halfway through committing edges. Its internal draft
constructor is unrestricted, and its captured owner prints under a final
loan and drops the work. Initial stamping, transferring a finished function
to a module and arbitrary edits need separate evidence.

## Reference points

* [Mergen's worklist](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass.hpp#L1045-L1068)
  and [incoming snapshots](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L696-L730)
  explain why discovery belongs to the application. LLVMKit needs neither
  a CPU model nor a policy for a missing register.
* [Cranelift's builder](https://github.com/bytecodealliance/wasmtime/blob/85de7f208d80ddbce37ae7457bd836ed88af250c/cranelift/frontend/src/frontend.rs#L367-L408)
  distinguishes finishing instructions from knowing the incoming edges.
  Its [undefined-variable fallback](https://github.com/bytecodealliance/wasmtime/blob/85de7f208d80ddbce37ae7457bd836ed88af250c/cranelift/frontend/src/ssa.rs#L656-L701)
  helps explain why an application should explicitly choose such a value.
* [LLVM main verifier](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp)
  remains the structural reference. The [GhostCell paper](https://pure.mpg.de/rest/items/item_3331795_7/component/file_3331796/content#page=7)
  explains why an invariant brand works. [Rust's forget contract](https://doc.rust-lang.org/std/mem/fn.forget.html)
  explains why completion cannot depend on a destructor.
