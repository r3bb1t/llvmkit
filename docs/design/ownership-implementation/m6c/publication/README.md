# When can emission return directly?

[Architecture](../architecture.md) · [Approved starting point](../mixed/decision.md)
· [Earlier effects ledger](../emission/refine/effects.md)
· [Interruption evidence](../validity/construction/publication.md)

Research only, starting at bc72da1c on feature-71/m6-in-progress.
Keep D1–D11 and the approved directions in the D12–D17 drafts. No
production changes, independent verifier removal or M7 work.

## Investigation order

1. Trace allocation, owner and slot identity, revisions, names, interning,
   folding, callbacks and structural registration into the actual writer.
2. Exercise interrupted publication, partial success, forgotten authority
   and exhaustion in a disposable copy using the mixed SSA consumer.
3. Test stronger representations and capability boundaries. Inspect optimized
   output, rejected programs and execution separately.
4. Publish the signature matrix, decisions for review and remaining
   engineering gates. A direct signature requires evidence for every
   dependency, including effects hidden behind an ordinary Rust borrow.

The litmus case is a caller catching an unwind and immediately trying the
same writer again. A completed prefix must survive a refused next operation.
An interrupted dependent change must never escape as a coherent prefix.
Ordinary allocation policy cannot justify ignoring a recoverable error.
