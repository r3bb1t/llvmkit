# Multiple active functions in one module

Research only, based on `8d8d7715`. The [previous placement decision](../growth/lineage/paths/README.md#decision-for-review)
is approved. [Production findings](../production-findings.md) remain open.
The [consolidated proposal](../architecture.md) governs this experiment.

Investigate three different requirements independently.

1. Can an application leave many bodies unfinished, call forward declarations
   and resume in any order allowed by each body?
2. Which *simultaneous* loans can change disjoint state while keeping immediate
   publication and one authoritative graph?
3. What would actual parallel emission have to isolate or coordinate?

The evidence needed is a production path trace, ordinary and scoped downstream
programs, compiler controls, differential execution and layout and work counts.
Keep the prototype outside production. M7 remains paused.

## Trace the actual boundary

Follow [LayoutToken](../../../../../crates/llvmkit-ir/src/layout_token.rs),
[SsaBuilder](../../../../../crates/llvmkit-ir/src/ssa_builder.rs),
[IrBuilder](../../../../../crates/llvmkit-ir/src/ir_builder.rs) and
[PublicationAuthority](../../../../../crates/llvmkit-ir/src/module/publication_authority.rs).
Run `python3 navigation.py` with the [existing environment](../erasure/rules.md#reproduce-this-series).
See [provenance](UPSTREAM.md).

rust-analyzer 1.96.0 found 1,901 references to layout_token, four to
with_folder_for_function, 39 to PublicationAuthority and ten to br_call.
Hover showed SsaState.function carries FunctionId<Dyn, B>. Following the
session ID allocator led to module.rs. Following the typed call's
publish_instruction led to ir_builder.rs.

```text
caller F                       module                          callee G
local name + position   ->     allocate slot
                               register each operand    ->     one more use
append to F's block     <-     commit under edit guard
```

The position and local name belong to F. The signature may be read from G
before G has a block. An ordinary call never needs G's body writer. However,
link_instruction pushes an instruction and registers uses before linking
the block. Named insertion also goes through the function's symbol table.
PublicationAuthority checks coherence and revision budget, including when
coalescing first-write charges. Even a resumed SSA writer allocates a
session ID. Two different states alone cannot split these effects.

LLVM's getOrInsertFunction illustrates the separation of declaration from
definition. Value::addUse illustrates why two different callers can touch
the same list. Its context isolation guidance is a comparison point, not
a claim that LLVMKit needs exactly that ownership model.
