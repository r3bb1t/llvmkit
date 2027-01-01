# Keep the graph generic, keep the operands specific

[Compiling caller](examples/graph.rs) · [Compatibility bridge](src/bridge.rs) ·
[Negative controls](controls/graph.json)

## What changed in the example

The [historical API](../../../classified-instruction-operands.md) required
classification and permitted explicit erasure afterwards. Published D3
withdraws that permission. Keep the classification boundary and use
projections for the question being asked. The compatibility bridge below
is evidence for the migration only.

```rust
fn candidates<B: ModuleBrand, C: Capability>(
    user: InstructionView<'_, B, C>,
) -> IrResult<Vec<InstructionId<B>>> {
    Ok(last_occurrences(
        edges(user.classify())?.filter_map(|edge| edge.definition()),
    ))
}
```

`edges` is a free adapter here. In production keep
`user.classify().operand_occurrences()?`. Keep `Occurrence::role()` and
return the actual stored InstructionView from `user()`. Use
`definition()` for an instruction producer, `resolved_key()` for the
documented helper that also keeps non-instructions, and `operand_key()`
for the identity before direct global-reference resolution. Both keys
share an equality domain. A key has no resolver or conversion. An
instruction ID can reobserve only an instruction, and cannot recover
lifecycle authority. Use the existing typed opcode ID when already known.

```text
%test = select i1 %left, i1 %right, i1 %left
                     │           │          │
                Condition    TrueValue  FalseValue
                     └───────────┼──────────┘
                          walk backwards
                       keep left then right
                 reverse → [right, left]
                    LIFO → left is next
```

The graph example tests this nontrivial order as well as repeated
`add p, p` in the forward and newest-first reverse user snapshots.
Only the algorithm deduplicates. A reverse user list retains multiplicity,
but it cannot reconstruct original role order by searching for the first
matching operand. For edge-specific reverse queries retain the actual
occurrence link in the use index. Keep successor and non-instruction uses
separate. An empty instruction-user projection says nothing conclusive
about total uses.

The narrow queue is equivalent for **candidate selection** because the
existing DCE attached lookup rejects non-instructions. Direct global
references can name globals, never instruction definitions. Filtering
commutes with keeping last occurrences for a stable definition identity.
On pop, re-admit the ID, skip legitimately retired work, check placement,
non-terminator and current deadness after salvage, and propagate actual
owner/interruption faults. Keep self-use exclusion and re-check after
erasure. The experiment reobserves after verification and rejects a foreign
same-brand owner. It does not erase or implement a new pass. Compare
`llvm/lib/Transforms/Scalar/DCE.cpp` DCEInstruction, where dropping the
last use controls the WorkList insertion. The Rust consumer captures before
erasure, so occurrence order matters.

**A failed assumption.** GlobalVariable::as_constant names the global
directly. My first “wrapped identity differs” assertion failed. The actual
wrapper is produced by as_global_constant_ptr. The caller now exercises
both in distinct typed PHIs. Raw keys differ and resolved keys agree.
The resolved global variable can be observed as a global. For the other
kinds use the existing closed GlobalValue family. This is the single
GlobalValueRef step in global_value_or_self. Chasing aliases, following
replacement or stripping expressions would change semantics.

## Replace the documented branch

The following spelling already compiles on the production dependency
(in the example, `b` is positioned at entry, `x` is an IntValueId<i32, B>).

```rust
let (head, (p,)) = IrBuilder::new_for::<i32>(&mut key)
    .append_block_typed::<(i32,), _, _>(function.as_function(), "head")?;
let b = IrBuilder::at_end(&mut key, entry)?;
let x = b.int_add(a, 1_i32, "x")?;
b.br_call(head.call((x,)))?;
```

Keep the tuple contract in the approved emitter. A block destination
can carry its schema to `br` or `cond_br`. In this production example
`call` prepares lowering and `br_call` can still fail. Do not use this
signature as evidence for a total publisher. The mixed exit
`(i32, Ptr, Ptr)` gets the same arguments on both parallel edges.
Each PHI retains the predecessor and distinct incoming ordinals. Equal
type alone would not permit different incoming identities for the same
predecessor. An incoming ordinal is historical and local to that PHI,
never a permanent switch-case key. Whole-CFG completeness still needs
its own evidence.

## Limits of the adapter

The bridge is a **migration experiment**. It uses today's ValueId,
Value, TryFrom, global wrappers and use snapshot privately. The ordinary
caller uses no erasure. Other methods on today's dependency still expose
it. In production derive the observation directly from the one D5 walk.
The bridge re-narrows the user and instruction on lookup because of the
old signatures. Do not carry those redundant conversions forward. The
snapshot retains the production allocation policy, including Vec storage
in Value::users. The candidate projection is lazy, and the only collections
it adds are the algorithm's existing vector and membership set. It never
scans the graph to resolve an ID.

## Reproduce

Set LLVM_AS and LLVM_OPT to the LLVM 22.1.4 executables if they are not
the default llvm-as and opt. Run `python3 check.py` for the compiled
callers, expected rejections and independent structural checks. Use
`cargo +1.96.0 run --locked --example graph` to see the exact IR. The
production crate at d16a033b verified the graph and the external assembler
and opt accepted it. The controls change one expression in that working
caller and require the diagnostic family and relevant bound or name.

### Generic algorithm beyond DCE

The same caller also computes a backward data-dependency slice from
the select after releasing the original writer. A HashSet of instruction
IDs bounds revisits, including on cycles. A HashMap from resolved
identity to frequency counts every operand occurrence. The test checks
the reached set against the actual add, PHI, comparisons and select,
and the repeated left comparison contributes twice. The traversal never
switches on an opcode. It visits one reached definition per distinct
instruction and one data occurrence per outgoing dependency, assuming
ordinary hash-table costs. This is a data slice only, with no claim about
control dependence, memory dependence or full program liveness.
