# M6C decision log

These are working design decisions on `feature-71/m6-in-progress`.
They are open to revision with evidence. The [published doctrines](../../../../README.md#type-safety-doctrine)
remain authoritative. The [design journal](README.md) and
[doctrine drafts](doctrine-drafts.md) give the earlier context. Examples
describe possible interfaces. The production library has not adopted them.

| Topic | Working decision |
| --- | --- |
| [Operand availability](#operand-availability) | Keep a block and its proven operands together across visits. Keep application state downstream. Reject the initial representation as a complete D13 solution. |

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
