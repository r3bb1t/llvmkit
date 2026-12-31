# Can this instruction use that value?

[Validity investigation](README.md) · [Earlier graph model](../experiments/availability-under-growth/README.md) · [State across a fork](../experiments/state-fork/README.md)

**D3–D5, D12, D13 and draft D17.** A saved integer keeps its exact
identity and type. To use it at another block, also establish that the
definition executes on the way there. A branch that has yet to be added
can change that answer.

```text
                         before (switch still open)
                          │                  ╲
                     call may throw           ╲ later case
                     │          │              ╲
                returns v     throws            ▼
                     │          └─► unwind    join
                     └─────────────────────────▲
                                               │
                            later (switch) ────┘ possible loop
```

On the first route `v` exists. On a new route directly from before it
doesn't. If the application wants `v` on one route and zero on another,
it can request a block parameter. Its PHI records which predecessor
supplied which value. LLVMKit must never choose zero for the application.
If it needs the specific `v`, prove that a bypass is impossible or wait.

## A switch that can still grow

From here run `python3 switch.py` and `python3 switch.py stable` with
LLVMKit source `fc1573be`. The [driver](switch.py) uses a pair of `i1`
switches, a normal return from invoke, an unwind path, and optional loops.
For each selector bit an absent case may remain absent or later point at
one of four permitted targets. Present cases stay fixed. Default edges
stay present even with both keys covered. The question is structural.

| Current direct use of the invoke result at join | Tables |
| --- | ---: |
| Invalid already | 288 |
| Valid now, at least one later table breaks it | 192 |
| Valid for every permitted later table | 145 |

The same runs at `fc1573be` submit 1,250 modules to parsing and verification, including
the explicit PHI alternative for each of the 625 tables. That alternative
always verifies. The program compares a search against the actual LLVMKit
verdicts for 6,561 prefix/completion pairs. It removes the defining normal
edge, includes possible outgoing edges for an unclaimed key, and looks for
a remaining path to the use. Results agree on Rust 1.96 and 1.101.

The search tests a property of a particular **use**. It does not finish
a switch. A forgotten switch can still block completion even when no
case key is free. Conversely a switch downstream of a mandatory definition
does not by itself make a use unsafe. This finite result assumes independent
case choices and fixed destinations. It is not a general dynamic dominator
algorithm. For an overestimate of future edges, failure to prove the path
can simply mean more information is needed.

## Which edge carries a result?

Run `python3 availability.py` and `python3 availability.py stable` against
`fc1573be`. The [24 fixtures](edges.py) produced 9 accepted round trips,
5 dominance failures and 10 parse refusals per compiler. The [driver](availability.py)
checks their diagnostics, then parses accepted output again.

* An `invoke` defines its result on the normal edge. A PHI can use it
  there. The unwind edge and a different predecessor cannot supply it.
* A `callbr` result is available on both fallthrough and indirect routes.
  A bypass still prevents direct use at the destination. An unreachable
  predecessor alone does not provide a reachable bypass.
* A switch loop with parallel edges needs one PHI entry per occurrence.
  Repeated edges from a source must supply the same definition. A missing
  entry, differing input, and duplicate case key fail separately.

Compare [LLVM main dominance](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Dominators.cpp#L242-L280),
[callbr](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/docs/LangRef.md#L11041-L11055) and
[PHI verification](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L3877-L3907).
Rust-analyzer traced [LLVMKit's use test](../../../../../crates/llvmkit-ir/src/dominators.rs#L366-L394)
to [the edge query](../../../../../crates/llvmkit-ir/src/dominators.rs#L425).
[Mergen's late switch additions](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/analysis/PathSolver.ipp#L478-L515)
motivate the experiment. [rustc's switch](https://github.com/rust-lang/rust/blob/6537fe452574a8fddf4c197a7611922aac96d8f3/compiler/rustc_codegen_llvm/src/builder.rs#L422-L474)
and [invoke](https://github.com/rust-lang/rust/blob/6537fe452574a8fddf4c197a7611922aac96d8f3/compiler/rustc_codegen_llvm/src/builder.rs#L474-L537)
show why those operations need separate rules even outside lifting.

## Import and nested types

[Real imported arguments](imported.rs) are checked with the same commands.
Compare the exact types from the owning module once, then retain typed
integer IDs together. The same ordinary generic helper works for `i37`
and `i39` when each pair is opened under its own invariant lifetime.
A mixed pair is rejected at admission. Rust rejects mixing two open pairs
and returning a member outside its opening. Another parsed module with
the same spelling rejects the saved ID.

The experiment deliberately lets the representation owner swap raw IDs
between the stored arrays. It compiles and invalidates the recorded width.
**Reject that storage layout as evidence for D13.** Keep the classified
operation or immutable record intact. Only expose projections preserving
the relationship. A read-only view over a verified module in this trial
does not establish validity through an edit. A fresh scoped opening also
cannot detect a corrupted pair created before it ran.

* Identified structs can have identical layouts and unequal identity.
  Follow the actual nested struct, array and pointer field to address
  space 3. An aggregate argument of another identified type or pointer
  in another address space cannot replace it.
* [Extracting a field](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/docs/LangRef.md#L12379-L12389)
  requires valid aggregate indices. [GEP](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/docs/LangRef.md#L13048-L13061)
  requires a legal constant structure index but can compute an address
  beyond the array. This does not authorize dereferencing that address.
  An opaque pointer alone promises no particular source structure. A
  plain load chooses its value type explicitly.
* Repeat `python3 ../experiments/schema-observation.py stable` from this
  directory at `fc1573be` for the [existing variance finding](../review.md#the-bug-to-address-first).
  A nominal change compiles with warnings denied. The archived panic
  requires the weaker conflicting-implementation control. Preserve the
  distinction when evaluating a replacement.

## Initial assignment of a site

Run `python3 roots.py` and `python3 roots.py stable` here at `fc1573be`.
This [follow-up](roots.py) reruns the earlier fork trial and modifies its
sources in memory. A deliberately weakened package supplies an arbitrary
site key. The earlier generic transfer can then move a left block and
value to the right site, move the block back, and use the left definition
on the right. Rust accepts the weakened version. The independent graph
audit reports a wrong path. This depends on exposing a key constructor
inside the model. It is not a downstream exploit of LLVMKit.

Restrict initial transfer to the entry block and its available seed. Even
with that extra constructor the repeated transfer now fails with E0308.
The original caller still runs. Moving the entry twice fails with E0382.
The storage lifetime can be shared only where it holds an opaque whole.
Give each transfer its own input kind, consume it, and keep sibling keys
distinct. Entry-only transfer in this test does not prove that the branch
key constructor or a generic raw value slot is sound. Internal key issuance
and projections still need review for each kind of transfer.

There is a real diagnostic cost. A moved state gets E0382. Sharing a
mutable slot containing path-specific operands fails with a generic
lifetime message. Keep the two outputs tied to named child arguments,
show the offending getter or shared slot in the example, and explain which
value cannot cross. Use trait diagnostics for trait failures. A custom
trait message cannot replace a lifetime error.

### Cost at the application boundary

The same commands at `fc1573be` on x86-64 Linux report 16 bytes for
a value and 32 bytes for the outer state. This excludes heap storage.
The experiment populates 256 keys and records 272 events in each run.
The application controls sharing. A fork alone copies no payload.

| Later writes in the [caller](../experiments/state-fork/caller.rs) | Root copies | Page copies |
| --- | ---: | ---: |
| Paged state, keys 7 and 8 | 2 | 2 |
| Paged state, keys 7 and 24 | 2 | 3 |
| Flat hash map, either pattern | 2 | 0 |

A flat root copy clones the map. A paged root copies the page references
and each copied page holds 16 values. This measures payload copies and
outer sizes only. It cannot predict compilation time, throughput, heap
traffic for the entire IR, or the cost of a new dominance algorithm.
Avoid mandating a map representation, a clone policy or a derive.
