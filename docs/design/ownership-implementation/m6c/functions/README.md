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

## A frontend that keeps two functions unfinished

Run here with Rust 1.96.0, offline dependencies as in the other M6C labs,
and LLVM_AS, LLVM_OPT, LLVM_USELISTORDER, LLVM_LLI pointing at llvm-as,
opt, verify-uselistorder and lli 22.1.4 respectively.

```sh
cargo +1.96.0 run --locked --example frontend -- ABABABABAB
python3 replay_frontend.py
```

[Frontend](examples/frontend.rs) · [adapter](src/lib.rs) · [oracle](replay_frontend.py)

A source tariff alternates two rates. The frontend declares even, odd and
an external hook. A loop generates three ordinary wrappers including main,
already calling even before either recursive definition exists. The
application then opts into SSA. Each function has its own identically named
result and partial variables, independent entry, stop, step and join blocks.

```text
             main → invoice → charge → even ⇄ odd
                                         ↘    ↙
                                          @rate

Within either definition, the five visits are

1   entry → stop or step
2   step  → call peer(n - 1), remember the result, leave step open
3   stop  → load rate, assign result, branch to join
4   join  → read result, return it with one predecessor still unknown
5   step  → resume, add fee, assign result, branch to join, seal join
```

The scheduler can run either next visit. The two joins can both be
waiting for their last incoming edge. The owner moves through a worker
after four visits. That worker adds another external declaration. All
durable application fields are lifetime-free. No graph snapshot is
copied back. The scoped batch instead admits two callees and one shared
address for all ten visits and omits the late external. The ordinary
lexical form and the scoped form share the same visit function.

```rust
bind_unit!(g = &mut self.ir);
let f = self.funcs[i];
let target = g.target(f.callee)?;
let rate = g.data(self.rate)?;
visit(&mut g, f, target, rate, self.progress[i])?;
```

The harness checks the same function type, different function identities,
two loads of the same address, two occurrences of the same -1 constant and
the real callee reverse counts. Duplicate attachment before block creation
and grafting onto an already defined wrapper both fail. The application's
obligation to define an attached function is stronger than LLVM's legal
empty external declaration. An empty attachment fails the lab audit.

| Experiment | Results for argc 1, 2, 3, 4, 9, 18, 40 |
|---|---|
| All 252 legal shuffles of these five visits per body | One byte-identical program. 16, 20, 23, 27, 44, 76, 153 |
| Scoped batch | 16, 20, 23, 27, 44, 76, 153 |
| Same ABI, substitute even for odd in even | 15, 17, 19, 21, 31, 49, 93 |

Each scheduled module passed native verification. The driver deduplicated
exact bytes before external assembly, use-list checks, verification and lli
execution, repeated after O2. The independent oracle charges 13 plus 7 per
pair plus 3 for the odd remainder. Both verifiers accept the wrong callee.
Choosing the intended declaration is a source-language responsibility.
No general guarantee of deterministic names or textual order follows.

**Limits.** This is an external i32(i32) grammar. It keeps existing checked
IR calls. The backend still converts a global reference through an erased
view privately. Reverse-count probes also use existing erased observations.
Neither is a proposed public escape. The adapter hides raw construction,
uses a linear attachment search and reuses a coarse error for conflicts.
It does not move production sealing into the graph. The test-only audit
invokes the existing finish after explicit sealing and checks unchanged
printed IR. That assertion cannot detect a change to hidden state. It is
not the proposed completion contract. No production panic guarantee follows.
