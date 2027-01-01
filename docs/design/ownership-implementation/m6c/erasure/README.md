# Can LLVMKit remove public universal values?

Research against [d16a033b](https://github.com/r3bb1t/llvmkit/commit/d16a033b6a2f0891bc454e73ac1a397d1e29fa25).
No change to production, the [published rules](../../../../../README.md#type-safety-doctrine)
or [drafts](../doctrine-drafts.md). Keep the
[independent roots](../emission/refine/roots/recommendation.md),
[emitter](../emission/refine/recommendation.md) and D17 objective.

[Grouped signature inventory](surface.md) · [Layouts and optimized code](measurements.md)

## Investigation log

* [Production inventory and access probes](inventory.md) trace public paths and internal dependencies using symbol queries, rustdoc
  and ordinary downstream Rust. Includes hidden methods and associated types.
* [Graph caller and compiler evidence](graph.md) replace the [classified DCE example](../../../classified-instruction-operands.md)
  and the [block argument example](../../../../type-safety-vs-llvm.md).
  Checks cover order, multiplicity, direct global references, reverse users and PHI roles.
* [Runtime arguments and the internal counterexample](internal.md) try to break a narrow internal issuer at its own privacy level. The stronger trial stores checked endpoints together.
* [Compiled source frontend and editor findings](state.md) exercise owned heterogeneous state across visits, including exact dynamic
  evidence and a source-language consumer.
* [D7 reproducer and separate Type assessment](owner-and-type.md). Propose migration and amendments for discussion.

## Evidence policy

Use Rust 1.96.0 and LLVM 22.1.4. [Provenance](UPSTREAM.md) separates Rust
API experiments from LLVM semantics. Each directory-local command runs here
unless marked otherwise. The [previous compiler controls](../emission/refine/roots/README.md)
remain in force. No production signature, parser change, pass redesign, M7
work or waiver of verification follows from a successful experiment.
