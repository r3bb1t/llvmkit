# Stability under incremental construction

Research baseline [31f5d754](../architecture.md). D7's identity
direction, D10's execution boundary and D12/D13's extension rule are
approved. No production authorization. Keep D8 verification, the
[open defects](../erasure/issuer.md#two-open-production-defects) and M7
status unchanged.

## Investigation order

1. Follow existing sealing, incoming values, availability and folding
   through production and upstream. Separate immutable facts, current
   observations and conclusions stable under permitted extensions.
2. Combine the proposed capabilities in one external Rust program on
   actual LLVMKit. Include late edges, persistent state and reentry,
   independent origins, arithmetic, typed memory, ordinary and scoped
   emission, folding and interruption.
3. Check rejected combinations, deliberately weakened alternatives and
   actual execution independently of verifier acceptance. Record which
   guarantees are still assumptions and how to reproduce the results.
