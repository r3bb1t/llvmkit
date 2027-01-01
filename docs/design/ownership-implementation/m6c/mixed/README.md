# Declared block arguments with automatic SSA

After `9247ef3b`. Approved inputs are [retained evidence](../positions/decision.md),
one internal exclusive publisher with short reborrows, and [observation
purity](../doctrine-drafts.md#observation-purity). Research only. The
return-type and publication investigation stays separate.

**Question.** Which identities must a caller keep when an automatic
read creates, changes or removes a PHI in a parameterized block? Compare
keeping the declared objects, privately simplifying their uses, and
maintaining a separate logical identity across physical retirement.
Require one LLVM graph and one structural registration path. Test mixed
loops, interleaved demand, late inputs, repeated destinations, argument
order, retained reads, sibling-source rejection and completion.

## Baseline

[Earlier execution](../positions/README.md#an-open-end-and-a-declared-parameter-schema-can-diverge)
already distinguishes append authority from schema validity. Run
`python3 -B navigation.py` against production at `9247ef3b` with
[the existing environment](../erasure/rules.md#reproduce-this-series).
The rust-analyzer 1.96.0 index reported 10 references to retire_parameters,
5 to block_parameter_phis, 10 to br_call, 5 to admit_target and 2 to
try_remove_trivial_phi. Hover shows a map of destination slots to
vectors of sources. Definitions locate make_phi in ir_builder.rs and
replace_and_erase_in in instruction.rs. Watcher and workspace cycle
warnings mean these counts are navigation aids, not a coverage claim.

* [basic_block.rs](../../../../../crates/llvmkit-ir/src/basic_block.rs)
  walks leading PHIs to discover parameters. Both insertion and removal
  near the boundary can retire the schema. Counting the whole run would
  ask the caller to supply a value for an internal PHI.
* [ir_builder.rs](../../../../../crates/llvmkit-ir/src/ir_builder.rs)
  admits a typed call against its target. Its parameter scan also has
  readers outside construction. Avoid changing its meaning globally.
* [ssa_builder.rs](../../../../../crates/llvmkit-ir/src/ssa_builder.rs)
  records successor occurrences when linking a terminator. Later reads
  and sealing use that history. Retirement recurses only through tracked
  automatic users. Declared parameters must never enter that set.

Plan to combine the typed constructor with the real automatic reader,
existing use registration and verifier in a disposable copy. Compare
snapshots, registered occurrences, emitted IR and executable answers
separately. [Provenance](UPSTREAM.md).

## One mixed join

[External client](client.rs) · [Temporary adapter](mixed.rs) · [Integration](lab.py)
· [Differential driver](exercise.py)

Run `python3 -B exercise.py` from this directory. Use the same pinned
environment as the [previous study](../positions/README.md#reproduce-the-results).
The copy uses production Rust at `9247ef3b`. This is a fixed two-i32
signature. It uses actual typed block construction, SSA demand, sealing,
replacement, the existing PHI and terminator registrars, native verification
and printing. The temporary changes are enumerated in lab.py.

```text
entry → early or late → middle (pending M)
                             ↓
                  via                 alt
             switch, 3 edges        branch
                    ↘                ↙
                    join(a, fee)
                 + automatic X and Z
```

Append ordinary arithmetic, request X, append another add, then request Z.
The automatic insertions follow the declared prefix. The call site
supplies only its two arguments. The first call uses M in the first
column and its own fee in the second. Build alt later. Seal join before
the late edge into middle. After that edge, closing middle can retire M
and X, including a rewrite of all three via occurrences in **declared**
a. The declared PHI itself survives even when it becomes trivial.
Rebind x and resume with the original retained reads after moving the owner.

| Step | Explicit rows per column | Automatic input counts at join | Forwarding links |
|---|---:|---|---:|
| Declared | 0 | none | 0 |
| Via switch | 3 | none | 0 |
| Requests after ordinary emission | 3 | 0, 0 | 0 |
| Alt branch | 4 | 0, 0 | 0 |
| Join closed | 4 | 4, 4 | 0 |
| Middle closed with equal inputs | 4 | 4 | 2 |
| Middle closed with unequal inputs | 4 | 4, 4 | 0 |

An independent diagnostic scan checks typed label resolution, column
identities in order, recorded sources, pending and live private roles,
input multiplicity, identical repeated rows and reverse multiplicity.
Check the hidden snapshots around inspection. These include the SSA
record, block seals, declared counts, selected clocks, instruction and
block use lists and IR. The snapshot is diagnostic and intentionally
allocates. Only construction owns mutation.

The switch and branch together project the destination twice and
register eight public inputs. Counts are adapter events, excluding
automatic completion and other checks. Each style produces identical
IR within each case. With n = argc, the selected x is n except on the
unequal late route through via where it is n + 1. Fee is n + 10 on via
or n + 20 on alt. Cost is fee + 2 or fee + 3 respectively. The expected
answer is 5x + fee + cost + 1. For argc 1, 2, 3, 4, 7, 18 the equal
case returned 30, 58, 44, 51, 72, 149. Unequal returned 30, 58, 49,
56, 77, 154. LLVM 22.1.4 assembly, use-list checks, verification,
raw and O2 execution passed.

**Borrowing control.** The first attempt to return an SSA writer
borrowing a stack-local layout token failed with E0515. FunctionBuilder
owns that short loan and the ordinary block borrows it. The scoped
entry point calls the same private constructor. A lexical macro hides
the experimental origin guard in ordinary calls. No publisher parameter
or new signature is required at arithmetic or branch sites. This is a
loan experiment, not approval of a per-block macro.

## Loop with a late switch backedge

Run `python3 -B exercise.py` with the loop additions following
`ff4d3f8e`. [The worker](client.rs) moves the entire owner and retained
application state after ending the header. No parallel mutation or
implicit current context is involved.

```text
entry   → header(index, bias)   → exit
             ↓            ↑
             body ────────┘ default and two cases
```

With n = argc, start index at n, bias at n + 5, automatic running at
n + 1 and automatic tag at n. The body adds index to running, decrements
index and passes bias through unchanged. Seal the loop after all three
backedges. Emit the exit either before the backedges exist or after
simplification. Use retained reads for both schedules.

| Header PHI | Incoming count after backedge and seal | Role |
|---|---:|---|
| index | 4 | Declared, decreasing |
| bias | 4 | Declared, three self references and one initial input |
| running | 4 | Automatic, loop carried |
| tag | retired | Automatic, n on every edge |

Before sealing, there are four actual edges, four entries per declared
column and two pending automatic PHIs with empty inputs. The typed
label and both parameter identities, earlier index + 1 and running
remain usable. Only tag redirects. In the early exit the registered
use changes. In the later exit the retained read reaches n. The body
used proofs for the closed path back to header without requiring header
itself to have a closed predecessor set.

For 1, 2, 3, 7, 10 and 15 the expected sum is the final running value
plus bias, 1 and tag. Each schedule produced 11, 16, 22, 56, 92, 172
before and after O2. Ordinary and scoped entry gave identical bytes
within each schedule. Order-dependent local names may vary across
schedules.
