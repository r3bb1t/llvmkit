# What is the representation cost?

Reproduce at 6f207051 with `python3 check.py 1.96.0 --ir`.
The script builds the real dependency and isolated lab in their dev
profiles and uses rustc 1.96.0 (ac68faa20) with `-O` on the external
measurement programs for x86_64-unknown-linux-gnu. The emitted comparison
IR comes from rustc's LLVM 22.1.2. The independent verification of
consumer output uses external LLVM 22.1.4.

| Measured representation | Bytes | Alignment |
| --- | ---: | ---: |
| Production ValueId, IntValueId<i32>, experimental Identity and InstructionId | 16 each | 8 |
| Mixed enum of i32 ID or dynamic-space pointer ID | 24 | 8 |
| Production Value and IntValue<i32> | 24 each | 8 |
| Production Type | 16 | 8 |
| Production Use and adapter Occurrence | 88 each | 8 |
| Dynamic source Formal | 32 | 8 |
| Projected integer Binding including ordinal | 56 | 8 |
| Inferred private captured row including discriminant | 64 | 8 |
| Prior root lab WidthPair | 56 | 8 |

[layout.rs](layout.rs) and the internal size_of_val injection in
[measure.py](measure.py) measure the actual types. A heterogeneous sum
can have a cost even with a small domain. The argument prototype copies
two **views** and an ordinal into its captures. Its row would be a poor
universal representation for the arena. The graph adapter deliberately
preserves the current snapshot representation. Neither figure estimates
the cost of a proposed compact private cell.

[codegen.rs](codegen.rs) marks the comparison entry points inline(never)
so they are emitted for inspection. In this run `erased`, `integer`,
`key` and `projected` were LLVM aliases of `instruction`. That body
performed two i64 equality comparisons, one for each part of the tagged
identity. The optimizer eliminated the local pair closure in the
projection control. Inspect the printed aliases and definition with
the command above. This is evidence that comparing those typed keys
introduces no extra dynamic classification, indirect call or allocation
in this build. It says nothing about timing, graph mutation, full argument
admission or the cost of retaining a captured row in a collection.
Layout and function merging are compiler observations, never ABI promises.
