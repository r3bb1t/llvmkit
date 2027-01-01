# Can LLVMKit remove public universal values?

[Current D13 follow-up — exact relations, folding and operation definitions](rules.md)

[D13 typed result recommendation](issuer-recommendation.md) · [Experiments and open defects](issuer.md)

**[Recommendation and discussion](recommendation.md)** ·
[Approved direction](doctrine.md) · [Migration matrix](migration.md)

Research against [d16a033b](https://github.com/r3bb1t/llvmkit/commit/d16a033b6a2f0891bc454e73ac1a397d1e29fa25).
[Follow-up evidence and open questions](precision.md). The approved direction
has been incorporated in the published rules and separate draft text.
No production changes. Keep the
[independent roots](../emission/refine/roots/recommendation.md),
[emitter](../emission/refine/recommendation.md) and D17 objective.

[Grouped signature inventory](surface.md) · [Layouts and optimized code](measurements.md)

## Investigation log

* [Approved direction and precision follow-up](precision.md) links the owner and conversion counterexamples, per-opcode results, compiler trials and implementation order.

* [Mergen and typed register state](mergen.md) follows two decoded widths across two builder loans. Includes mixed-width set membership and a buffer that retains source integers for later byte extraction. Run `LLVM_LLI=lli-22 python3 register_cases.py` for all 21 interpreter calls.
* [Production inventory and access probes](inventory.md) trace public paths and internal dependencies using symbol queries, rustdoc
  and ordinary downstream Rust. Includes hidden methods and associated types.
* [Graph caller and compiler evidence](graph.md) replace the [classified DCE example](../../../classified-instruction-operands.md)
  and the [block argument example](../../../../type-safety-vs-llvm.md).
  Checks cover order, multiplicity, direct global references, reverse users and PHI roles.
* [Runtime arguments and the internal counterexample](internal.md) try to break a narrow internal issuer at its own privacy level. The stronger trial stores checked endpoints together.
* [Compiled source frontend and editor findings](state.md) exercise owned heterogeneous state across visits, including exact dynamic
  evidence and a source-language consumer.
* [D7 reproducer and separate Type assessment](owner-and-type.md). The foreign query is a reproducible production issue.

## Reproduce

In this directory on a checkout containing affd2524, use Rust 1.96.0
with rust-analyzer, and LLVM 22.1.4 tools on PATH or configured through
LLVM_AS and LLVM_OPT. Run rustdoc generation and compiler probes
sequentially if they share a Cargo target. The two builds can replace
each other's proc-macro artifacts.

```sh
python3 check.py 1.96.0
python3 editor_probe.py
cargo +1.96.0 fmt -- --check
cargo +1.96.0 clippy --locked --all-targets -- -D warnings
```

[check.py](check.py) compiles and runs the working examples, verifies
the emitted IR independently, measures representations, compiles the
same-privacy controls and changes expressions in temporary copies of
the external callers. It separately compiles unchanged copies with the
same rustc flags. The [owner example](examples/owner.rs) deliberately
characterizes a wrong answer on the original dependency. Change that
expectation when the production bug is addressed. The baseline caller
also intentionally uses methods proposed for removal.

At 92b3020c the examples and controls passed on the pinned compiler,
including the expected failures. The external assembler and verifier
accepted the graph and frontend outputs. Format and Clippy passed in
this isolated workspace. The [symbol and inventory commands](inventory.md)
are separate, as are [LSP findings](state.md). This is not a new run
of production CI or a proof of production panic freedom.

## Evidence policy

Use Rust 1.96.0 and LLVM 22.1.4. [Provenance](UPSTREAM.md) separates Rust
API experiments from LLVM semantics. Each directory-local command runs here
unless marked otherwise. The [previous compiler controls](../emission/refine/roots/README.md)
remain in force. No production signature, parser change, pass redesign, M7
work or waiver of verification follows from a successful experiment.
