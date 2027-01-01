# Which object does a key still identify?

[Reproduction](README.md#reproduce) plus `python3 precision_lsp.py` here.
Production at f7c163d7. The strengthened D7 is a requirement, with
a current counterexample. Only the research crate changed.

## Identity law

Compare the owning instance and the exact logical object in its namespace.
Keep the brand invariant. A function-local premise is checked separately.
Moving an instruction between functions cannot silently transfer a
function-local fact. Never key by wrapper address, name, position, raw
arena index, opcode, printed contents or a hash digest.

| Event | What stays equal | What changes |
| --- | --- | --- |
| Copy a handle, move the module, drop a writer | Typed ID and comparison key | Availability at a new use still needs its own premise |
| Forget a static width within a family | Original object and exact runtime type | Static operations available through this projection |
| Detach then reattach | Instruction identity | Placement and use permissions |
| Clone one computation | Unchanged operand IDs when no remapping occurred | The two instruction IDs, even with identical operands |
| Fold to an existing value | Identity of the returned value | No fabricated new identity |
| Erase then insert the same expression under the same name | The historical key still compares equal to its own copies | Old resolution fails. New object has a different key |
| New owner with same brand or copied contents | Nothing owner-relative transfers automatically | Fresh owner and explicit typed correspondence for copied objects |
| Resolve a global-reference wrapper | Same key only when projecting the same endpoint | Direct occurrence and resolved definition are distinct questions |

[identity.rs](examples/identity.rs) exercises actual production dynamic
owners, named brand reissue, erased-width IDs, movement, detachment, erasure,
reinsertion and checked computation cloning. The clone test enters the
existing editor solely to invoke clone_computation_before. LLVM 22.1.4
accepted the output. It compares original and cloned operand identities
and distinguishes their definitions. The existing [graph case](graph.md)
covers the global distinction. Whole-module deep copying is a contract
proposal. The Clone implementation on ModuleRef copies a reference.
A deep copier needs an explicit old-to-new correspondence, especially
for nominal types and remapped operands. Reused constants may have been
interned already. Always use the actual returned identity.

In production, module.rs ModuleId::fresh refuses wrap. value_id.rs
compares and hashes tag and slot together. llvm_context.rs push_value
appends, and instruction deletion leaves a tombstone. Keep this model
of logical identity. [reuse.rs](examples/reuse.rs) instead forces a
single simulated physical slot through all 256 generations. Foreign and
previous keys fail. A wrapping next generation reproduces the first key.
Retire the slot on exhaustion, or assign fresh non-recycled logical IDs
and keep physical relocation private. Neither a mandatory new generation
field today nor a finite wrapping counter follows from this test. Any
future slot reuse must cover stored edges, auxiliary maps, folds, typed
IDs and projections together. A generation only on public IDs is insufficient.
Tags are process-local. Persisting raw bits across processes is out of scope.

## Two actual wrong answers

The [original finding](owner-and-type.md) now has a stronger
[external reproducer](examples/owner.rs). In the right module return the
parameter, leaving its i64 add unused. The left module returns its i32 add.
Each is slot 5 on this run. Compare each answer with the instruction's
own analysis in the same process.

| Right i64 add queried through | Mask width | is_instruction_dead |
| --- | ---: | --- |
| Own result | 64 | true |
| Left result | 32 | false |

The foreign occurrence path rejects the input. Both scalar paths accept
it. The production caller remains legal and the result is wrong. In
analysis/demanded_bits.rs the two methods project a local slot before
admission. Even a full key in a sparse map alone would turn a foreign
query into a miss and possibly a plausible fallback. Check the domain
before interpreting absence. Results here characterize a bug. Invert
the two foreign expectations when implementing the fix.

## Prefer a row to a new lifetime parameter

[domain.rs](examples/domain.rs) tests the boundary on a real immutable
production module with occurrence counts. This is an isolated lookup
prototype, not a rewrite of DemandedBits.

```text
external instruction ID
    ↓ owner + live observation
    ↓ complete function membership
borrowed row → count() → count()
```

Build from one admitted function. A complete membership table keyed by
full instruction identity includes even a zero count. Only a bound row
provides the read. A caller cannot accidentally pair it with a second
table. The table and row borrow the frozen graph. There is no additional
check on repeated reads. Wrong owner, wrong function and retired ID
produce separate errors in the working example. This trial spends one
record per instruction. Do not extrapolate its cost to a sparse analysis.

For the production sparse case use the graph's existing placement and
parentage at admission. A resolved label alone does not expose
parent_function in the external API. The example therefore uses complete
membership, without adding another graph. Keep a distinguished
admitted-but-untracked result. Define the role per input. A module
constant has no instruction parent, an argument belongs to a function,
an occurrence includes its user and ordinal, and deadness requires an
instruction. A full key solves collisions, it does not prove membership
or freshness. One admitted immutable owner/function read can supply
these roles to both ordinary and scoped consumers. No TLS.

Only for operations relating independently supplied rows, the example
also binds an invariant fresh lifetime to one query. [Compiler controls](controls/domain.json)
reject raw indices and comparison keys *inside* the querying module,
functions in place of instructions, passing a second identity to a row,
mixing fresh domains and leaking the binder. Use an internal storage
module whose ordinary clients have neither unrestricted slot extraction
nor a map indexed by a plain slot. Keep checked admission and construction
of typed IDs together. Restrict value_id.rs from_raw and the broad
slot_trusting_same_module escape at that boundary. Prefer a bound row
when the caller only needs to read one result.

**Remaining trusted code.** The issuer can still populate a row with a
different answer of the same type, omit a member, or deliberately write
a new unchecked path. Rust privacy cannot prove its algorithm. A complete
membership map is valid only while its source is frozen. Test issuer
substitution and missing membership independently, as in the
[earlier internal trials](internal.md). The experiment establishes no
new analysis invalidation policy.

## LSP record

[precision_lsp.py](precision_lsp.py) uses stdio with rust-analyzer 1.96.
References included 23 locations for demanded_bits and 3 for
is_instruction_dead. The offending projection resolved to value.rs.
Implementation queries returned 45 locations for ViewIn, 5 for WiderThan
and 3 for VecLen. These are LSP locations, including macro sites.
The workspace reported cyclic development dependencies, so counts are
navigation evidence only. Actual compiler checks and source inspection
establish the contracts.

### Brand invariance control

[identity.rs](examples/identity.rs) includes a covariant generic brand
with a more general function pointer and its static-only counterpart.
The plain brand coercion compiles. The corresponding [two substitutions](controls/identity.json)
on a typed integer ID and the lab's comparison key both fail with E0308.
Distinct owner tags remain necessary when the Rust brand itself is the same.
