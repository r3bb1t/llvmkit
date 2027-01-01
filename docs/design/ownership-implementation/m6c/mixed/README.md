# Declared block arguments with automatic SSA

[Decision for review](decision.md) · [Caller](client.rs) ·
[Structural reassessment](decision.md#reassessment-before-the-publication-investigation)

After `9247ef3b`. Approved inputs are [retained evidence](../positions/decision.md),
one internal exclusive publisher with short reborrows, and [observation
purity](../doctrine-drafts.md#observation-purity). Research only. The
return-type and publication investigation stays separate.

## Reproduce

From `docs/design/ownership-implementation/m6c/mixed` use Rust and
rust-analyzer 1.96.0, available offline Cargo dependencies, an executable
TMPDIR with room for an isolated build and LLVM_AS, LLVM_OPT,
LLVM_USELISTORDER and LLVM_LLI pointing to LLVM 22.1.4's llvm-as,
opt, verify-uselistorder and lli. The scripts use the existing
[M6C research environment](../erasure/rules.md#reproduce-this-series).

```sh
python3 -B navigation.py     # production rust-analyzer
python3 -B original.py       # unmodified crate
python3 -B suite.py          # mixed workspace, external callers and LSP
```

Individual runs below record the evolving experiments. The suite
shares one temporary build across the current mixed checks.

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

The studies below combine the typed constructor with the real automatic
reader, use registration and verifier in a disposable copy. Compare
snapshots, registered occurrences, emitted IR and executable answers
separately. [Provenance](UPSTREAM.md).

## One mixed join

[External client](client.rs) · [Temporary adapter](mixed.rs) · [Integration](lab.py)
· [Differential driver](exercise.py)

Run `python3 -B exercise.py` at `ff4d3f8e` or later from this directory. Use the same pinned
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

Run `python3 -B exercise.py` at `53365280` or later.
[The worker](client.rs) moves the entire owner and retained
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

## Do we need a second identity?

Run [python3 -B alternatives.py](alternatives.py) at `c5001893` or later.
The diagnostic parameter key is an attachment,
typed target and ordinal. No new global allocator is required. The
ordinary client can keep the typed label and destructure its parameters.

| Policy | Physical join PHIs | Result of the old typed label | What changes |
|---|---:|---|---|
| Keep | 3 | resolves | Both uses still read the original declared first parameter. |
| Simplify one new use | 3 | resolves | Multiply the admitted equal argument directly. The old add still uses the parameter. |
| Physically retire after construction | 2 | retired | RAUW rewrites both uses. The old exact value is erased. The unparameterized block and second exact parameter live. |

The third policy is a deliberately destructive **comparison after the
consumer has finished**. It consumes the owner of the closed fixture,
requires the common value to be the original function argument and
reverifies. It cannot represent the approved open construction API.
A separate closed readout maps each original logical key to a live
value even though the typed label now fails. No LLVM operands were
copied into a second graph. It cannot reconstruct erased incoming
occurrences or provide an exact ID for a missing object.

Raw and O2 answers for the equal join were 30, 58, 44, 51, 72, 149 for
each policy. On this x86-64 build a typed block ID and integer ID are
each 16 bytes. The diagnostic key is 40 bytes. A deliberately explicit
pair of key-to-ID records is 112 bytes. These are size_of measurements
of the experiment. Shared ownership of the attachment and target would
allow a much smaller table. Neither a per-column alias table nor the
diagnostic size is inherent in retaining the original PHIs.

The shortcut query refuses before graph closure, even when the only
observed incoming is a single repeated value. It requires a unique
non-self candidate and still checks availability on resolution. For
the loop it distinguishes the varying index from bias with three self
references and a real entry seed. The later exit uses that seed.
It proves no general cyclic simplification law.

## Refused batches and actual source

At `c5001893` the same alternatives driver changes one last case on the same live
source. Conflicting arguments for a repeated target, a duplicate key,
a sealed destination and a foreign destination are each refused. Before
each attempt capture the hidden state **after** acquiring the source
writer. After refusal compare the owner's state with that snapshot.
Reopen the same source. The target still has no rows and one pending
automatic PHI. A final legal switch supplies three rows. The automatic
read simplifies at closure. argc 1, 2, 3, 4, 7 returned 13, 13, 15, 17,
23 both before and after O2.

A prior sibling definition and even the equal-input candidate from
that sibling's successor are unavailable at this source. Both checks
refuse. Foreign inspection and parameter lookup also leave snapshots
unchanged. This is a bounded refusal check, not a proof of atomicity
for every failure or alternative writer.

Comparing conservative and reused rows on the join reduces calls to
the adapter's row lowering from four to two. Both register eight public
occurrences. A copied default tuple can reuse its admission when the
destination and both original operands agree under the same invariant
source. This count excludes projections, capacity checks, instruction
lowering and registration. It is not a timing result.

## Downstream type controls

Run [python3 -B checks.py](checks.py) and [python3 -B consumer_lsp.py](consumer_lsp.py)
at `d67a9bc9`. The client and a scoped
capture compile. Thirteen changes fail with selected diagnostics.

* E0308 for missing or extra arguments, a wrong operand family,
  direct use of a saved read or ordinal, and a plain branch to a
  parameterized destination.
* E0599 for a call on an ordinary label or cloning the session,
  E0616 for private SSA state, E0382 for a second use of the consumed
  block, E0499 for overlapping publisher loans.
* Lifetime failures for two unrelated source domains or a row escaping
  scoped construction. These diagnostics could name the source mismatch
  more clearly.

Rust accepts the deliberate swap of two i32 operands on alt. Native and
LLVM verification also accept it. At argc 2 the answer changes from
58 to 98 in the original and optimized module. The other sampled routes
return 30, 49 and 77 at argc 1, 3 and 7. A tuple proves its types and
order of transport. It cannot infer the frontend's intended use of two
interchangeable values. Name roles in downstream types if desired.

rust-analyzer 1.96.0 inferred Target, Edge<'_> and Word<'_>. The
declared target offered call and keys, the active block offered
arithmetic, use_var, assignment, resolution and consuming branches,
and the owner offered selection and sealing. Private lowering and
publication were absent. This lab also exposes diagnostic methods.
Neither its method count nor its fixed signature represents a public
API inventory. Watcher warnings did not prevent the requests.

## Two first writers and heterogeneous arguments

Run [python3 -B original.py](original.py) at `58c5bef2` or later. It uses
the existing functions Cargo manifest to select an **unmodified**
llvmkit-ir artifact at `9247ef3b`. This is independent of the temporary
mixed adapter.

[claims.rs](claims.rs) requests two SSA states for the same declaration
before either creates a block. Both succeed with distinct IDs. The first
creates entry and the second creates unfinished. The first terminates
entry and completes its own finish. Native verification then reports
MissingTerminator in unfinished. Completing the second state yields
valid IR returning 42 at argc 1 and 3, raw and optimized. No invalid
module was executed. This is a new counterexample to treating local
success as a body-completion proof. The existing public function
validates the blocks known to that state. It does not grant verified
access. This is part of the [SSA authority finding](../production-findings.md).

[exclusive.rs](exclusive.rs) owns a single function and admits one
attachment before any block. Forget the first visit. A second claim
is refused with unchanged attachment and IR. Move the owner to another
worker, resume the original state and build successfully. The claim
remains occupied after termination. Both executions return 42.
The experiment deliberately uses optional boxed storage. Its proof
relies on the wrapper excluding alternate entry to the module and never
lending the state. A production owner needs the same rule across
**all** claiming and edge-writing doors. This example does not prove a
general multi-function claim table, atomic claim issuance or reclamation.

[heterogeneous.rs](heterogeneous.rs) separately uses the real generic
typed block constructor. Passing argc and 7i64 to an (i32, i64) target
returned 1, 3, 7 at argc 1, 3, 7 in both modes. Reversing the arguments
fails with E0277 on Rust 1.96.0. The specialized mixed adapter itself
tests the harder same-width ordering case. It does not demonstrate
mixed lowering for arbitrary signatures.

## Two destinations with opposite orders

Run `python3 -B exercise.py` at `7f656a75` or later.
One switch sends (x, y) to the first destination
and (y, x) to the second, alternating targets across the default and
three cases. A different predecessor contributes only to the first.
Emit it either before or after the switch. The first automatic read
happens **before any edge**. The second read is first demanded **after
sealing**, creating and immediately eliminating a private PHI. Neither
changes the declared columns.

The diagnostic scan finds three incoming occurrences for each first
column and its automatic result, and two for each second column.
The switched source contributes twice per destination. The IR check
also requires the source order to change with the schedule. Three
target projections and ten public registrations produce the same
answers for both visit orders and entry styles. For n = argc, the
weighted cost is 4n + 11 on the first route, 4n + 12 on the second
and 4n + 30 on the late route. For n from 1 through 7 the results were
16, 19, 24, 46, 31, 35, 39 raw and optimized.

## One preparation per destination

The first adapter at `7f656a75` prechecked ambiguous inputs in a
pairwise scan and checked again when grouping. It reused only the
default row. The revised [private issuer](mixed.rs) instead owns the
actual instruction kind and its admitted column groups together. It
derives the ordinary one-row case directly. The switch uses a temporary
label index and records each case in order. A repeated target with the
same input identities reuses the group even if it is not the default.
Differently named incoming definitions are compared after resolving
their actual current representatives. Column and capacity admission
happen before materializing case constants. The mixed batch has no
public constructor. The existing SSA linker still derives predecessors
from the actual terminator and registers the explicit inputs inside
the same publication guard.

Use `python3 -B suite.py` at `62f7086e` for the revised adapter.
The scatter driver checks three lowerings and three projections for
five edges across two source terminators, with ten registrations.
The common single-destination branch needs no grouping collection
in the adapter. The switch prototype allocates temporary collections,
including both a label index and a case ordering vector. No allocation
or latency guarantee follows. On the plain path the test adapter
additionally checks the existing no-parameters rule.

For the upstream negative check use the 22.1.4 source tree and matching tool.

```sh
"$LLVM_AS" "$LLVM_SOURCE/test/Verifier/AmbiguousPhi.ll" -o /dev/null
```

Expect rejection for different incoming values from the same block.
The mixed adapter additionally refuses that batch before recording any
of its edges. The assembly check alone cannot establish that property.
