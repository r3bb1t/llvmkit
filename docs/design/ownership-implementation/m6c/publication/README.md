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

## Production trace

[Upstream and Rust provenance](UPSTREAM.md). Run `python3 navigate.py`
here with rust-analyzer +1.96.0 installed. Production definitions at
bc72da1c, using the existing stdio client. The server warned about
workspace watchers and dev-dependency cycles. All seven queries resolved.
Reference counts include tests and are navigation aids, not coverage.

| LSP probe | Evidence and consequence |
|---|---|
| `append_admitted_value` (4 references), `insert_local_name` (definition) | [ir_builder.rs](../../../../../crates/llvmkit-ir/src/ir_builder.rs) branches on spelling. [value_symbol_table.rs](../../../../../crates/llvmkit-ir/src/value_symbol_table.rs) plans the spelling before opening the edit, links, binds and completes. Its insertion closure still accepts a `Result`. Narrow that internal capability. |
| `require_publishable` (definition), `edit_revision` (hover, `Cell<u64>`) | [module.rs](../../../../../crates/llvmkit-ir/src/module.rs) checks interrupted graph **and** constant writer and blocks publication during assembly observation. [begin_publication](../../../../../crates/llvmkit-ir/src/module/publication_authority.rs) charges the first write, a changed writer or an observed revision. Even coalesced writes arm interruption. |
| `PendingSemanticEdit::complete` (114 references) | Completion marks verification required. It does not certify the graph. The [older inventory](../validity/construction/sites.md) and this reverse query delimit auditing work. Neither rules out bypasses. |
| `intern_constant_int` (2 references) | [llvm_context.rs](../../../../../crates/llvmkit-ir/src/llvm_context.rs) inserts a leaf via a private interner. Aggregates use a separate user publication with reverse edges and a sticky interruption bit, even without a body revision. |
| `ModuleCore::next_ssa_builder_id` (1 reference) | Follow the module wrapper into [ssa_builder.rs](../../../../../crates/llvmkit-ir/src/ssa_builder.rs). State creation and renewed declaration scope can exhaust independently of instruction publication. |

The actual insertion path also reaches [push_instruction](../../../../../crates/llvmkit-ir/src/instruction.rs)
and its exhaustive registration walk. Keep each occurrence, including both
inputs of `add x, x`. The current slot-kind recovery has an internal
`unreachable!`. D13 should issue the typed node and the registered result
from one operation, removing that recovery. No claim of production panic
freedom follows from the trace.
