# M6C decision log

These are working design decisions on `feature-71/m6-in-progress`.
They are open to revision with evidence. The [published doctrines](../../../../README.md#type-safety-doctrine)
remain authoritative. The [design journal](README.md) and
[doctrine drafts](doctrine-drafts.md) give the earlier context. Examples
describe possible interfaces. The production library has not adopted them.

| Topic | Working decision |
| --- | --- |
| [Operand availability](#operand-availability) | Keep a block and its proven operands together across visits. Keep application state downstream. Reject the initial representation as a complete D13 solution. |
| [Repeated destinations](#repeated-destinations) | Supply one exact value per source, destination and PHI. Keep every edge and every corresponding use. Admit a branch as a whole. |

## Operand availability

A caller that knows the concrete control flow can keep an ordinary typed
block builder and typed values directly. A worklist of runtime-discovered
blocks needs a common representation. Let the caller explicitly retain
selected typed operands with an open block when it needs this. An ordinary
reborrow and a scoped loan must expose the same valid operands. Storing
the item emits no instruction, changes no block signature and adds no
edge. A separately stored ID remains useful for observation. It cannot
certify its own availability at a new use.

Keep the application responsible for queues, metadata and named fields.
[Mergen saves assumptions independently on the two arms](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/analysis/PathSolver.ipp#L426-L450).
It [distinguishes ordinary restoration from loop handling](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LiftDriver.hpp#L7-L24).
[Cranelift](https://docs.rs/cranelift-frontend/latest/cranelift_frontend/)
likewise leaves the source variable mapping to its client.
[LLVM's verifier](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp#L5164-L5186)
checks availability at the actual use. A [GVN failure](https://github.com/llvm/llvm-project/issues/58418)
illustrates why equal expressions do not imply interchangeable definitions.

### Internal acceptance test

```text
allowed      move [left, x] as a unit
forbidden    lend [right, x] when only left defines x
also test    exchange just the saved fields inside the library
```

The [internal experiment](experiments/d13-probe/README.md) found that
Rust rejects the swap in a normal helper after isolating storage, but
accepts it in code that can name the underlying fields. An opaque closure
rejects that exact swap even in the declaring module. A deliberate raw
index substitution during a visit still compiles there. The closure
also requires consuming and packaging the work item again.

**Decision.** Preserve D13 as a requirement. Test internal callers as well
as downstream ones. Keep raw construction authority out of scheduling,
branch selection, ordinary builders and scoped adapters. Require a separate
account of how the smallest storage operations preserve the relationship.
Do not declare either experiment sufficient for production or expose a
mandatory suspension protocol. The choice of storage representation and
the names of public conveniences remain open.

## Repeated destinations

A switch may send several cases, including its default, to the same
destination. A conditional branch may do this too. For a single PHI the
rule looks like this.

```text
source ── true  ──► join      supply x once for source → join
       └─ false ──► join      record [x, source], [x, source]
other  ───────────► join             [y, other]
```

[Mergen stores a generalized loop snapshot per source](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L705-L731).
That policy is useful for client state. [LLVM counts predecessor edges](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp#L3372-L3417)
and compares the actual definitions for repeated sources.
[MLIR encountered this during translation](https://github.com/llvm/llvm-project/issues/53165).
Even two instructions computing the same bits have distinct identities.

* When the caller deliberately repeats a destination, accept one typed
  argument tuple for the group. Reusing the prepared destination must
  preserve its borrow of the open target. There is no second tuple to
  mismatch. Keep both successor occurrences in the terminator, CFG and
  PHI accounting. Register both operand uses under D5.
* If independently prepared arms can alias, compare the admitted identities
  on attachment. Check the entire branch, including projected operand counts,
  before recording either arm. A refusal preserves the source builder and
  leaves the graph, uses and analysis revision unchanged. For an incremental
  switch the unit of success is one explicit addition. Earlier successful
  cases survive a refused addition.
* A late PHI gets one obligation per distinct source with all corresponding
  occurrences. Adding another occurrence after supplying the value must
  agree. Inputs may differ across distinct source blocks. Availability must
  hold at each use. Never silently split edges, invent a value, insert a
  `select` or collapse the branch. A caller needing two different values
  can build two intermediate blocks explicitly.

### Evidence for repeated destinations

At [70dcfb73](https://github.com/r3bb1t/llvmkit/commit/70dcfb73),
rust-analyzer traced `cond_br_call` through
[`cond_br_seeded`](../../../../crates/llvmkit-ir/src/ir_builder.rs#L10186)
to [pair admission](../../../../crates/llvmkit-ir/src/ir_builder.rs#L10302).
It accounts for capacity but the subsequent writes can still reject a
conflict after recording an earlier input. The [PHI predicate](../../../../crates/llvmkit-ir/src/phi_check.rs#L70)
and [resumed predecessor test](../../../../crates/llvmkit-ir/tests/ssa_publication.rs#L335)
already distinguish identity and multiplicity. Whole-branch refusal is a
stronger contract for construction, including internal callers.

Reproduce with [AmbiguousPhi.ll](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/test/Verifier/AmbiguousPhi.ll).
Run `llvm-as < case.ll -o /dev/null` on the original, then replace the
second `%j` operand with `%i`, then remove the second pair. With
`LLVMParseIRInContext` and `LLVMVerifyModule` from LLVM 22.1.2 on the
equivalent named-block cases, parsing succeeded for each variant. Verification
rejected the conflicting pair, accepted the repeated value and rejected
the single occurrence. The source reference is LLVM 22.1.4. This tests LLVM
semantics only. It does not demonstrate atomic publication in llvmkit.
