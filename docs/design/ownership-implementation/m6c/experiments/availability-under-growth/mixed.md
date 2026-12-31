# Sending a value to an existing block and continuing elsewhere

[Decision log](../../decisions.md#mixed-destinations) ·
[Linked LLVMKit caller](mixed.rs) ·
[Earlier fork model](../state-fork/README.md)

A conditional branch can have two destinations and leave just one
new body for the caller to write. If the application wants to continue
with its whole map there, it can move it. The existing destination
receives the arguments its body expects.

```text
entry(a)
  ├─ side ──────────────────────────── send a ──┐
  └─ producer computes x = a + 1                │
       ├─ stop ─────────────────────── send x ──┤
       └─ next uses x to make y ────── send y ──┤
                                                 ▼
                                      join(result)
                                      return result
```

For input 0 the caller takes side, so the result is 0. For input 1
the producer stops and sends 2. For input 2 the continuation sends 5.
The join's parameter means “use the value sent by the path that ran.”
LLVM represents that choice using a PHI. The producer's `x` never
exists on the side path.

## What other frontends do

* **Mergen** [recognizes a previously lifted loop target](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/analysis/PathSolver.ipp#L110-L115),
  [records inputs from the current source](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L1570-L1600)
  and [decides per arm what to queue](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/analysis/PathSolver.ipp#L403-L450).
  Its [late source test](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/test/Tester.hpp#L3843-L3893)
  separates discovering another source from seeing that source again.
  Keep the choice of fields and assumptions downstream. Its source
  deduplication alone would miss [repeated LLVM edges](../../decisions.md#repeated-destinations).
* **Wasmer's LLVM backend** handles [WebAssembly `br_if`](https://github.com/wasmerio/wasmer/blob/5684dea91d0d2d70d13ba667b77dcb2ff5ea123c/lib/compiler-llvm/src/translator/code.rs#L2839-L2874)
  by reading arguments from the stack without popping them, adding
  inputs at the existing target, then continuing in a new block.
  This motivates the single move. It does not imply a Rust ownership
  guarantee in Wasmer.
* **Clang** [reacquires the block after emitting the right side of `&&`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/clang/lib/CodeGen/CGExprScalar.cpp#L5440-L5482).
  An expression can introduce subblocks. A helper that changes control
  flow should return the builder from which execution now continues.
  Take the incoming edge's source from the builder consumed at the
  terminator. A saved starting label can be wrong.
* **Cranelift** [follows a single predecessor once sealed](https://github.com/bytecodealliance/wasmtime/blob/85de7f208d80ddbce37ae7457bd836ed88af250c/cranelift/frontend/src/ssa.rs#L445-L450)
  and [defers unresolved variable inputs](https://github.com/bytecodealliance/wasmtime/blob/85de7f208d80ddbce37ae7457bd836ed88af250c/cranelift/frontend/src/ssa.rs#L488-L502).
  A variable lookup may eventually select another definition. An exact
  saved IR value must retain its identity.

LLVM [checks a PHI operand on its own incoming edge](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Dominators.cpp#L281-L318).
[SSAUpdater](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/Transforms/Utils/SSAUpdater.cpp#L187-L197)
also distinguishes a value at the end of the source from a value used
inside the destination. Sending `x` along one edge gives the join a
valid input. It cannot authorize every use of `x` in the join.

## What the real implementation allows

Rust-analyzer resolves [the mixed call](../../../../../../crates/llvmkit-ir/tests/block_call_typed.rs#L173)
to [`cond_br_call`](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L10460)
with different parameter lists on the arms. The existing
[admission path](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L10302)
checks both edges before publishing. The ordinary API can still emit a
use that a later path invalidates.

Run in this directory against [809f892f](https://github.com/r3bb1t/llvmkit/commit/809f892f0c2a6e6e2e90bb90ed28c4526a8f3431)
with these files.

```sh
out=$(mktemp -d)
for v in stable 1.96.0
do
    rustfmt +"$v" --check --edition 2024 mixed.rs
    python3 check.py "$v" --mixed --clippy > /dev/null
    python3 check.py "$v" --mixed > "$out/$v.ll"
    python3 check.py "$v" > /dev/null
done
diff -u "$out/1.96.0.ll" "$out/stable.ll"
```

The [caller](mixed.rs) writes the join's return before supplying any
inputs. It moves a non-`Clone` application record into the continuation.
The driver also tries to read the moved record. Rust 1.96.0 and 1.101.0
reject the second read with E0382. They emit identical IR for the
unmodified caller. Split the output into modules at the case comments
and run `llvm-as case.ll -o /dev/null` to check each module separately.
The comparison below used `LLVMParseIRInContext` and `LLVMVerifyModule`
from the respective Rust toolchains. LLVMKit, LLVM 22.1.2 and LLVM 23.1.8
agreed.

| Case | What side does | What join returns | Verification |
| --- | --- | --- | --- |
| Parameter | Sends a to join | Parameter | Accept |
| Direct | Sends a to join | x | Reject at join |
| NoBypass | Returns immediately | x | Accept |
| BypassContinuation | Goes straight to next | Parameter | Reject at next where y uses x |

In NoBypass, returning `x` is legal even when next sent `y`. This can
change the answer. Only the application knows which answer it intends.
In BypassContinuation, a correct join cannot repair an earlier invalid
use. Merely allocating next in the current call proves too little.
Its incoming edge must remain fixed to justify inheritance by that rule.

## Consequence for the design

The earlier [trial](../state-fork/work.rs#L25) put a state split bound
on both consuming entry points and [access to the fields](../state-fork/work.rs#L53).
That was sufficient for a fork into two fresh blocks. It would be too
broad for the general API. Under draft D14 put the split requirement
only on the operation that actually requests two independent states.
A single move may still need a typed conversion to the child's scope.
A consumer that only sends arguments needs neither operation.

The real caller uses typed IDs. It establishes the IR behavior and
ordinary move semantics. It does not implement a mixed worklist with
the fork trial's lifetime guarantees. That combined test must cover
both builder styles and reject a late bypass through a saved label or
pending switch before publication.
