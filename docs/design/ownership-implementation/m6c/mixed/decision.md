# A stable signature over one changing PHI list

[Experiments and reproduction](README.md) · [Compiling caller](client.rs)
· [Temporary implementation](mixed.rs) · [Prior review](../positions/review.md)

**Recommendation for discussion.** During construction give each declared
parameter a permanent PHI in declaration order. Put automatic PHIs after
them and before the first ordinary instruction. Only the automatic
simplifier owns those private PHIs. Never ask a branch caller to
supply an automatic argument.

```text
join(price, tax)                 After a late edge and sealing

  price = phi ...   declared       price = phi ...   same object
  tax   = phi ...   declared       tax   = phi ...   same object
  rate  = phi ...   automatic      rate resolves to the input
  count = phi ...   automatic      count = phi ...   still needed

  amount = price + rate            amount = price + input
```

The two arguments stay in the same order. Their incoming operands
can change through registered replacement. The number of PHIs in the
physical block can change. One graph is sufficient.

## What the user writes

An excerpt from the [checked consumer](client.rs) shows the backedge.
The saved reads have already been admitted at this particular source.

```rust
let next = b.int_add(acc, i)?;
let dec = b.int_add(i, -1)?;
b.assign(total, next)?;
b.assign(tag, b.argument())?;
let back = head.call((dec, bias));
b.switch(i, back, &[(1, back), (2, back)])
```

The ordinary one-edge form is `b.br_call(head.call((dec, bias)))`.
Each terminator consumes this emitter. The header's ordinary body can
already be terminated. Sealing that header's incoming edges is separate.
The application schedules visits and owns the state it wants to keep.
A saved definition is resolved at a new source before being used as
a local operand. Neither a publisher argument nor a parameter map
belongs at the call site.

For a future typed target, prefer `let (i, bias) = b.params();` when
the owning block already carries its declaration. The experiment instead
checks `b.params(head)?` because its common point can name either a
plain or a declared block. Preserve the target's parameter types through
selection to remove that check. The same issue does not justify a
second instruction API. Functions with discovered signatures still need
operation-specific admission at their boundary. No blanket promise to
remove `?` follows. Exact spellings and the lexical convenience are open.

## Why keep the declared PHIs?

A parameter has an ordinal and an exact type in the particular block's
immutable signature. Equality of two current incoming values cannot make
two ordinals interchangeable. The [same-type swap](README.md#downstream-type-controls)
compiles, verifies and computes a different answer. A generic LLVM
wrapper can preserve precisely what the caller supplied. It cannot
guess the intended domain meaning of two i32s.

| Design | Consequence |
|---|---|
| Infer the signature from every leading PHI | The next private read silently changes public arity. Reject. |
| Let a separate table own incoming operands | A replacement has two authoritative sets of operands to keep synchronized. Reject. |
| Store explicit role keys for an arbitrary physical order | Useful if authorized rearrangement is necessary. It requires a stable key-to-object mapping and maintenance. Our construction vocabulary does not require that freedom. |
| Keep the declared prefix and simplify eligible uses | Exact parameter IDs, ordinal mapping, occurrence traversal and the call interface all survive. Recommended. |
| Delete a declared object during construction | To keep its logical identity requires a separate binding, including any chaining and expiry policy. The old exact LLVM ID must fail. A binding cannot restore erased incoming uses. |

**Does logical identity need separate storage?** No for the recommended
contract. The owner, live block incarnation, signature and ordinal
already distinguish the parameter. Its original PHI supplies its exact
value identity. If the library promises logical lookup *after physical
deletion*, a surviving correspondence becomes necessary. Our
[retirement comparison](README.md#do-we-need-a-second-identity)
could check separate keys only by retaining such a correspondence.
It deliberately ends the construction domain first. Do not silently
redirect an LLVM ID or make ordinary users manage another handle family.

If a parameter is trivial, a recognized rule can supply an equivalent
operand to a particular computation. Require definitive incoming
closure, complete rows, a justified non-self seed and an admissible
replacement at the actual use. A self-only cycle proves nothing.
Honor conditional behavior, poison, flags and any semantic premises
of the rule. Preserve a provisional replacement's own dependencies.
A header with only its entry edge so far is the simplest counterexample
to using the first value early. In the [loop](README.md#loop-with-a-late-switch-backedge)
both index and bias initially have one seed. Only bias is unchanged
once the backedges arrive. The experiment exercises an explicit choice
of a simpler operand. It does not establish a general PHI optimizer.

## Internal boundary

1. Claim the definition before its first block. One graph-owned slot
   controls permission to build it. An optional private attachment owns
   automatic bindings and history. It cannot be replaced by an old copy.
2. Materialize the declared tuple together. Keep the existing immutable
   schema and enforce a contiguous ordered prefix. Insert private PHIs
   only through a role-specific path following that prefix. Authorize
   automatic erasure only with membership in that attachment's private
   set. A general editor or unclassified imported PHI has no such right.
3. For each terminator admit the actual source and every distinct target
   and its open incoming set. For independent operands establish owner,
   incarnation, exact type and availability on that edge. A proof for
   one predecessor or the availability of the result in the destination
   cannot justify a sibling's input.
4. Bind the actual successor occurrences and declared columns to a
   single private prepared operation. A repeated target from the same
   source contributes the same definitions in the same order for each
   occurrence. Check case keys and projected capacity before mutation.
   Keep the switch's original order. Share preparation of identical
   rows only. Never collapse registered occurrences.
5. The existing registrar owns explicit inputs and reverse links.
   The same terminator supplies the graph edges and corresponding
   predecessor records. Automatic completion consults those records.
   An absent automatic read needs no placeholder or eager allocation.
   A late demand can create a private PHI even after incoming closure.
   Incomplete automatic inputs remain private obligations.
6. On simplification update *all* uses, including occurrences in
   declared PHIs. Revisit only eligible private PHI users. Keep the
   original read's history separate from later variable assignments.
   Enforce coherence before observation and cached use. No passive
   observation creates, completes or simplifies a definition.

Under that vocabulary the prefix argument is inductive. Its constructor
establishes the exact objects and order. Ordinary append changes only
the tail. Private insertion and erasure change only the suffix. Adding
or replacing incoming values changes operands. No permitted step removes
a prefix object. This depends on excluding every writer that could
violate those premises. A raw insertion or unrestricted erase voids
the argument.

## Reassessment before the publication investigation

**No outstanding structural design choice blocks that investigation
for this grammar.** The current evidence supports one representation,
typed calls and automatic construction together. The old premise that
every leading PHI is a public parameter is the part to remove. The
new evidence does not justify making any additional method infallible
or treating a completed local visit as verification.

| Boundary | Result | Still required in production |
|---|---|---|
| Parameter identity | Declared PHIs can remain live independently of private creation and cascading retirement. | Preserve explicit ordinals through generic schema admission. Keep exact ID retirement independent of any future editing contract. |
| Source eligibility and registration | A single-source loan, checked cross-visit resolution, independent reverse-use counts and mixed backedges work together. | Give every edge writer the same gate, including alternate switch, typed branch and exceptional writers, or exclude incompatible access. Fix the existing sibling br_call error. |
| Claims and scheduling | The one-owner example survives a forgotten visit, owner movement and retry. The [production example](README.md#two-first-writers-and-heterogeneous-arguments) admits two competing authors. | Make the claim unique at graph level before the first block. No replacement through cloned, restored or independently initialized state. Preserve obligation and history lifetimes. |
| Internal enforcement | A private role-specific issuer and an ordinary consumer work on a modified copy. | Replace the lab's boolean insertion helper, restricted removal assumption and handwritten trusted slots with narrow internal capabilities. Prove coverage of all mutations. |
| Breadth | Same-type i32 columns are exercised end-to-end. The existing generic constructor separately rejects a heterogeneous swap. | Demonstrate dynamic exact and heterogeneous mixed signatures, call-specific constraints, exceptional results and broader folder provenance before generalizing. |
| Observation and completion | Selected accepted and refused snapshots, LLVM verification and execution were checked separately. | Enforce purity and interruption for the entire owner. Keep verification and the [production findings](../production-findings.md) open. |

The laboratory assumes well-defined construction roles from creation.
It does not infer a public parameter schema from arbitrary imported IR.
The temporary SSA block registration follows typed creation in the
adapter. Strict integration must couple claim, registered block membership
and initial columns so interruption cannot expose only part of them.
The measured guard around a terminator covers that operation's explicit
inputs and predecessor records. It does not settle how to issue an
infallible writer.

**Next, if approved.** Take this fixed grammar and ask separately which
emissions can honestly return directly when the owner might have been
interrupted. Include genuine effects of admission, constant materialization,
naming, callbacks, registration and publication. Keep the distinction
between a refused batch and a caught interruption. No additional cache,
identity layer, general CFG redesign or parallel work is indicated here.
This study authorizes no production implementation or M7 work.
