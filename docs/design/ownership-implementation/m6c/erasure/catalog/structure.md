# A structural definition must retain roles

[Catalog overview](README.md) · [Rust layout](structural.rs) · [Reference IR](occurrences.ll)
· [Driver](structural.py) · [Independent direct requests](routes.py)

From catalog/ with LLVM_AS, LLVM_OPT and LLVM_USELISTORDER pointing to
llvm-as, opt and verify-uselistorder from 22.1.4, and LLVM_SOURCE pointing
to the release llvm directory, run

```sh
python3 structural.py "$LLVM_SOURCE"
python3 routes.py "$LLVM_SOURCE"
```

## Five layouts

The Rust experiment visits a borrowed typed payload once. It assigns each
use its physical ordinal and a role. Each sink can count occurrences,
index a definition, expose classified operands or track block successors.
No visitor allocation, sorting, deduplication or second list of operands is
required. Events are local to the demonstration. Real code can use typed
visitor methods without materializing an enum across all families.

| Payload | Physical order | Semantic facts preserved |
|---|---|---|
| Conditional branch | condition, false, true | The false destination is successor **1** at physical slot **1**. True is successor **0** at slot **2**. |
| Empty switch | selector, default | Default is successor 0 even with no cases. |
| Two-case switch | selector, default, key, destination, key, destination | Slots 1, 3, 5 can name one block. Keep all three uses. |
| PHI with four incoming pairs | four values | Keep each predecessor with its incoming index. The label itself contributes **no** block use. |
| Call with two arguments and two bundles | args, three bundle inputs, callee | Distinguish argument index, bundle and input index even when the same definition recurs. |

```text
entry ────── false ────────────────────┐
  └─ true → dispatch ── default ───────┤
                     ├─ case 1 ────────┤
                     └─ case 2 ────────┴─→ join
join chooses x from entry, y from each dispatch edge.
```

Changing the conditional successor number, dropping a repeated switch
target, registering PHI predecessors as uses or resetting bundle input
indices all compile and fail the independent layout assertions.

The LLVM tools separately accepted the original upstream empty switch and
the reference IR above, including use-list round trips. LLVM rejected the
missing PHI entry, conflicting contributions from one predecessor and a
duplicate case value. These tests compare **different** things. The LLVM
tools do not execute the Rust visitor, and a correct visitor alone cannot
establish predecessor coverage. The previous [real LLVMKit graph
consumer](../examples/graph.rs) checks reverse multiplicity and PHI roles.

## Mapping the current implementation

At d812669b, instruction.rs visits value cells in visit_operand_cells
and block targets in block_operand_ids. A Call presents its callee first
in visit_call_operand_cells. Upstream CallInst places it last. An LLVMKit
switch has one value traversal and a separate destination traversal.
These useful logical projections do not by themselves give LLVM physical
ordinals. Concatenating the streams would be incorrect. A different logical
order alone is no evidence of a production defect.

For D5, put a typed structural walk next to the corresponding payload.
Derive use registration and projections from that walk. Pass the role and
physical index explicitly to the sink if the chosen walk is in a different
order. Keep predecessor context on the PHI value, preserve duplicate edges
and separate the called operand from argument and bundle inputs. The
publishing primitive is the only writer of reverse entries. An independent
audit can read the stored fields or compare independent expected sequences.
It must have no registration authority.

## All twenty direct routes

The second driver reads explicit Folder calls in IRBuilder.h and checks
the comparison hooks in IRBuilder.h and IRBuilder.cpp. It creates a separate
consumer from these pinned routes and an independent spelling contract,
without reading the tested catalog to infer expected answers. All four
layouts passed 20/20 default scalar requests, checking Rust result, observed
opcode, family, projected type, selected hook and both use counts. Both
validators then passed. These are dispatch tests. They exercise neither
the actual LLVM folder algorithms nor arbitrary flags or builder modes.
