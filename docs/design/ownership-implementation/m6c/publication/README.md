# When can emission return directly?

**Start with the [recommendation](decision.md), [signature matrix](matrix.md)
or [current methods](methods.md).** The final planned foundational study
is complete for review. Production totality is still to be demonstrated.

[Architecture](../architecture.md) · [Approved starting point](../mixed/decision.md)
· [Earlier effects ledger](../emission/refine/effects.md)
· [Interruption evidence](../validity/construction/publication.md)

Research only, starting at bc72da1c on feature-71/m6-in-progress.
Keep D1–D11 and the approved directions in the D12–D17 drafts. No
production changes, independent verifier removal or M7 work.

## Reproduce the final study

Start in this directory with Rust and rust-analyzer 1.96.0, Python 3.12,
the LLVM 22.1.4 tools and a local checkout of the matching LLVM sources.
Set the tool paths described [below](#faults-inside-real-construction)
and `LLVM_SOURCE`. The disposable workspace uses Cargo's offline cache.
Run with assertions enabled and a temporary directory allowing execution.

```sh
python3 navigate.py
python3 laboratory.py
python3 inspect_kernel.py
python3 reenter.py
python3 coverage.py
(cd ../growth && python3 -c 'import replay; replay.billing()')
rustfmt +1.96.0 --edition 2024 --check *.rs
```

| Checkpoint | Contribution |
|---|---|
| db92bcf6, 677e4b46 | Approval record and production LSP trace |
| da1ce562, bebf5a3d | Interrupted writer, counter, constant and local PHI controls |
| 4c6a8028, 59cc4ab1 | Consumer callback, optimized storage and identity alternatives |
| 3fef41dc | Prospective transitive demand check |
| da08c74f | Release matrix, spelling index and consumer LSP |
| b4e4bdb9 | Direct writer isolation with compiler controls |

The fresh integrated replay after da08c74f reported 16 named phase
successes and 17 execution batches. Summing the lengths of both lists
on each `raw and O2` line gives 164 executions, including counterexamples
and repeated schedules. This counts only `laboratory.py`. The other
programs above have their own results and scope below.

## Investigation order

1. Trace allocation, owner and slot identity, revisions, names, interning,
   folding, callbacks and structural registration into the actual writer.
2. Exercise interrupted publication, partial success, forgotten authority
   and exhaustion in a disposable copy using the mixed SSA consumer.
3. Test stronger representations and capability boundaries. Inspect optimized
   output, rejected programs and execution separately.
4. Publish the signature matrix, decisions for review and remaining
   engineering gates. A direct signature requires evidence for every
   dependency, including effects hidden behind an ordinary Rust borrow.

The litmus case is a caller catching an unwind and immediately trying the
same writer again. A completed prefix must survive a refused next operation.
An interrupted dependent change must never escape as a coherent prefix.
Ordinary allocation policy cannot justify ignoring a recoverable error.

## Production trace

[Upstream and Rust provenance](UPSTREAM.md). Run `python3 navigate.py`
here with rust-analyzer +1.96.0 installed. Production definitions at
bc72da1c, using the existing stdio client. The server warned about
workspace watchers and dev-dependency cycles. All seven queries resolved.
Reference counts include tests and serve only as navigation aids.

| LSP probe | Evidence and consequence |
|---|---|
| `append_admitted_value` (4 references), `insert_local_name` (definition) | [ir_builder.rs](../../../../../crates/llvmkit-ir/src/ir_builder.rs) branches on spelling. [value_symbol_table.rs](../../../../../crates/llvmkit-ir/src/value_symbol_table.rs) plans the spelling before opening the edit, links, binds and completes. Its insertion closure still accepts a `Result`. Narrow that internal capability. |
| `require_publishable` (definition), `edit_revision` (hover, `Cell<u64>`) | [module.rs](../../../../../crates/llvmkit-ir/src/module.rs) checks interrupted graph **and** constant writer and blocks publication during assembly observation. [begin_publication](../../../../../crates/llvmkit-ir/src/module/publication_authority.rs) charges the first write, a changed writer or an observed revision. Even coalesced writes arm interruption. |
| `PendingSemanticEdit::complete` (114 references) | Completion marks verification required. It does not certify the graph. The [older inventory](../validity/construction/sites.md) and this reverse query delimit auditing work. Neither rules out bypasses. |
| `intern_constant_int` (2 references) | [llvm_context.rs](../../../../../crates/llvmkit-ir/src/llvm_context.rs) inserts a leaf via a private interner. Aggregates use a separate user publication with reverse edges and a sticky interruption bit, even without a body revision. |
| `ModuleCore::next_ssa_builder_id` (1 reference) | Follow the module wrapper into [ssa_builder.rs](../../../../../crates/llvmkit-ir/src/ssa_builder.rs). State creation and renewed declaration scope can exhaust independently of instruction publication. |

The actual insertion path also reaches [push_instruction](../../../../../crates/llvmkit-ir/src/instruction.rs)
and its exhaustive registration walk. Keep each occurrence, including both
inputs of `add x, x`. The current slot-kind recovery has an internal
`unreachable!`. D13 should issue the typed node and the registered result
from one operation, removing that recovery. No claim of production panic
freedom follows from the trace.

## Faults inside real construction

Run `python3 laboratory.py` from this directory. Use Python 3 with
assertions, Cargo and Rust 1.96.0 with the dependencies cached, a writable
temporary directory supporting executables, and LLVM 22.1.4
(`LLVM_AS`, `LLVM_OPT`, `LLVM_LLI`, `LLVM_USELISTORDER` set to the
corresponding binaries). [Instrumentation](laboratory.py) extends the
[disposable mixed workspace](../mixed/lab.py). [External caller](probe.rs).
Each fault runs in its own process. An atomic arming bit, environment lookup
and the ability to force counters exist **only in that copy**. All active
checks below passed against the baseline. Only the stated thresholds or
cut points change. The probe catches the expected payload explicitly.

| Probe | Observation |
|---|---|
| `normal` | Retain a definition, forget the public visit, open another loan, resolve, multiply and return. The first add survives. Forgetting the visit confers no authority. |
| `claim` | Force the last SSA ordinal. A new visit fails before its closure runs. The diagnostic is `SsaIdentityExhausted`, even though the function and retained value already exist. |
| `revision` | At u64::MAX the unnamed insertion fails with `EditRevisionExhausted`. A constant addition with an invalid unused spelling still succeeds. The semantic snapshots match. This does not claim leaf storage is unchanged. |
| `names` | With a one-bit suffix, `add`, `add1` and `add0` exhaust a cycle. The next collision gets `InstructionNameExhausted`. An explicit unnamed operation still works. No fallback. |
| `slot`, `use`, `uses`, `link`, `name` | Unwind after node installation, one of two equal uses, both uses, block linkage or name binding. Even **after** binding, the guard is still live. The same borrowed writer rejects observation, an insertion and a constant fold. Verification and a new visit also fail. |
| `completed` | Cut immediately after disarming. A result never reaches the caller but the add is present exactly once. Further emission works. Never silently retry a notification. |
| `constant-use`, `constant-key` | Interrupt a real aggregate after the first reverse edge or after interning the key. An unrelated leaf does not clear the barrier. Observation and reentry stay closed. |
| `leaf` | A synthetic break **inside** a private type interner after arena append but before indexing leaves an unreachable type slot. Retrying adds a second slot and a constant, despite an unchanged semantic snapshot. This synthetic cut does not establish a reachable user callback. Exclude such cuts by construction or protect the dependent write. |

A preflight refusal, an interrupted commit and an unacknowledged success
have three distinct contracts. A guard quarantines the second. It cannot
turn an arbitrary interruptible primitive into a direct-return method.
The test-only aggregate constructor uses the actual constant writer's
`admit_user` gate. Directly invoking it on a context failed to compile
(E0599). Preserve this separation.

### A deferred failure at sealing

`phi` lowers only the PHI bound to two. The declared switch rejects three
occurrences before any write. Retrying with two succeeds. In a separate
graph the automatic PHI already exists. Two edges from one source and one
from another all succeed. The values differ. **Both attempts to seal fail**
with `TooManyInstructionOperands`. The current SSA algorithm checks when
materializing distinct inputs. No append-only retry can remove the third
edge. This reduced-limit counterexample motivates admission when a PHI
obligation and its edges first coexist. It does not claim a production run
with 134 million inputs.

### Independent checks

LLVMKit verification precedes successful printing. LLVM assembly, use-list
order, LLVM verification and execution before and after O2 are independent.
At argc 1, 2, 9 and 17 the four add/multiply cases each returned
6, 9, 30 and 54. The reduced-bound declared retry returned 2, 4, 18 and 34.
The same build also reran [six complete mixed programs](../mixed/exercise.py),
comparing ordinary and scoped IR, predecessor and redirect counts and
worker migration. Early and late schedules both returned 11, 16, 22, 56,
92 and 172. The mismatched return and non-dominating controls were rejected.

Run `(cd ../growth && python3 -c 'import replay; replay.billing()')`
for the complementary **unmodified** dependency. The existing typed memory,
late PHI, i37/i137 and policy caller returned 89, 94, 97, 100 in recognized,
custom, caught interrupt and decline modes. A deliberately wrong,
structurally admissible substitution returned 47, 51 instead of 89, 94
on the first two inputs. Verification does not certify custom semantics.

## Move the PHI bound to the first real obligation

Same command, `early` and `forget` controls added after da1ce562. The
counterexample remains executable in the same binary. Use `enhance` in
[laboratory.py](laboratory.py) to locate the two isolated changes.

| Order | At the first event | At the second event |
|---|---|---|
| A pending PHI, then more edges | Check existing multiplicity on creation | Check total delta for that destination before changing either side |
| More edges, then a new PHI | Keep the legal PHI-free graph | Refuse an unrepresentable new PHI before allocating, naming or installing it |
| Existing definition suffices | No new PHI | No PHI capacity admission |

The pending case refuses a third edge without losing the source's earlier
arithmetic or assignment. The caller deliberately emits a different
terminator after reentry. Outputs were 1, 3, 10, 18. The other graph
accepts three edges, refuses a new PHI and explicitly returns its existing
argument. Outputs were 1, 2, 9, 17. Both passed raw and O2 checks.
A deliberately forgotten **armed internal edit** left the module closed to
observation, verification and reentry. Compare the harmless forgotten
public visit. Users must never receive the armed transition.

**Scope of conclusion.** An open PHI is a commitment to represent the
incoming edges even if its inputs might later simplify. A proof that
no PHI is needed can avoid that commitment. Audit transitive variable
reads too. Resolving a pending read may demand a different PHI in an
already wide predecessor. Propagate demand before committing a dependent
edge or read, or retain an honest fallible SSA operation when demand is
first discovered. The two local checks do not prove transitive closure,
all-cycle simplification or total sealing. No graph-wide edge quota follows.

The script reruns [downstream controls](../mixed/checks.py) on this same
copy. Wrong families and direct saved operands gave E0308, session cloning
E0599, reading private state E0616, a second active loan E0499 and reuse
after termination E0382. Unrelated brands could not be interchanged.
Retaining from a scope worked. The well-typed same-width swap still
returned 98 instead of 58 at argc 2. A consumer must bind an argument
before moving a consuming receiver, as in `let x = b.argument(); b.ret(x)`.

## Closed publication and callback boundaries

After bebf5a3d see [the recommendation and limits](commit.md).
Run `python3 reenter.py` on the unmodified dependency and
`python3 inspect_kernel.py` for direct construction, negative controls,
counter boundaries, actual capacity overflow, independent optimized-code
checks and execution. Both use the tool environment above.

## Identity, exhaustion and allocation

After 4c6a8028 see [limits and measured alternatives](limits.md).
`python3 inspect_kernel.py` also runs [roots.rs](roots.rs) near the
short-tag boundary. The owner experiment, carry tests and real issuer
extraction are separate from the integrated graph runs.

## Why local PHI checks are insufficient

After 59cc4ab1 run `python3 laboratory.py` again. The same binary retains
the original late refusal, the local checks, and the prospective
[dependency walk](demand.rs) in its disposable SSA builder.

```text
left  == two occurrences ==> wide ───► exit
right ── one occurrence ──►   |         reads fee
                             no local fee assignment
```

With a PHI limit of two, the locally legal edge from wide to exit commits.
A pending read in exit then needs the outgoing value of fee from wide.
The current algorithm first goes looking for that value when sealing
exit. Both seal attempts failed even with the two earlier local checks.
Manually requesting the source value before branching demonstrated that
the problem was already knowable. That manual request is a control only.

**Integrated alternative.** Seed a worklist with pending entry definitions
and the proposed read, if any. Include the proposed outgoing occurrences.
Follow demand upstream through sources with no fixed outgoing definition.
The block/variable pair is visited once, even in a cycle. Check incoming
multiplicity at each required PHI. An earlier pending read remains its
own obligation after a later assignment. The new walk reads existing
state, produces no IR and mutates no cache. No SSA protocol is exposed.

* Read first, then propose the final edge. The branch now refuses
  immediately and the source snapshot matches. The consumer explicitly
  supplies its own outgoing assignment and retries. Raw and O2 results
  at argc 1, 2, 9, 17 were 11, 12, 19, 27.
* Edge first, then propose the read. The read now refuses before installing
  its PHI. A different explicit computation returned 21, 22, 29, 37.
  Neither replacement is an implicit repair or a claim of equivalence.

The full walk is a **reference check**, deliberately too broad for normal
emission. In an attached component, record only the outstanding variable
demand and incremental propagation frontier. Resolve each new dependency
when an edge meets an existing demand or vice versa. Check the destination
delta once per affected group. Fixed local writes cut further propagation,
without cancelling earlier obligations. Proven simplification can avoid
a new PHI. An ordinary writer without SSA needs no demand storage.

This tests capacity. Definite assignment and abstract interpretation
require separate evidence.
The control conservatively follows demand for the current PHI-creating
grammar. It does not prove a minimal PHI set, suppression of every
redundant check, or the absence of all future seal errors. The earlier
mixed loops run as regression controls on the same binary without the
reduced threshold. Production must separately handle empty entry reads,
strict versus explicit poison declarations, unseeded cycles, name
effects and equalities established only at closure.

## Signature and coverage reference

After 3fef41dc see the [operation matrix](matrix.md) and
[current method index](methods.md). Set `LLVM_SOURCE` to the `llvm`
directory of llvmorg-22.1.4 and run `python3 coverage.py`. The program
checks each of the 68 entries in `include/llvm/IR/Instruction.def` exactly
once against the matrix, including internal placeholders. It also checks
the grouped spelling index against bc72da1c. In `ir_builder.rs` it found
317 distinct literal public function spellings plus 18 named arithmetic
outcomes from macros. The position, folder and SSA files contributed 13,
one and 39 file-local spellings respectively. Names can overlap across
receivers. This lexical check is bounded to those files, those macro
patterns and the release list. It does not enumerate every possible
trait expansion, validate prose or prove a total implementation.

The last step of `python3 laboratory.py` opens the external fault caller
through rust-analyzer 1.96.0. Hovers gave `Saved`, `Block<'_, '_, '_>`,
`Result<(), IrError>` on current unnamed publication and `Word<'_>` after
successful arithmetic. Completion offered the public operations including
`int_add`, `mul`, `ret` and `resolve` without `begin_publication`,
`check_demand` or `terminate_prepared`. Extra helper methods in that build
are fault instruments only. The production probes run separately.
