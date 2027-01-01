# M6C decision log

[Short review and choices](review.md) · [Interactive example](experiments/late-branch.html)

These are historical working decisions on `feature-71/m6-in-progress`.
Use the [consolidated specification](architecture.md) and its
[decision audit](architecture.md#decision-audit) to resolve conflicts. The [design journal](README.md) and
[doctrine drafts](doctrine-drafts.md) give the earlier context. Examples
describe possible interfaces. The production library has not adopted them.

| Topic | Working decision |
| --- | --- |
| [LLVM compatibility](#llvm-compatibility) | Follow LLVM `main` in pure Rust. Pin the upstream commit for each comparison. Keep LLVM IR interoperable and design the API for Rust callers. |
| [Operand availability](#operand-availability) | Keep a block and its proven operands together across visits. Keep application state downstream. Reject the initial representation as a complete D13 solution. |
| [Repeated destinations](#repeated-destinations) | Supply one exact value per source, destination and PHI. Keep every edge and every corresponding use. Admit a branch as a whole. |
| [Function configuration](#function-configuration) | Destructure the signature's typed parameter views through ordinary mutable access or a scoped closure. Keep function body construction separate. |
| [Direct typed calls](#direct-typed-calls) | Use the known callee's calling convention and ABI attributes for arguments and returns. Other call options cannot reset them. |
| [Starting a function body](#starting-a-function-body) | The first attached block starts a definition. Before that, a callable declaration is enough where LLVM permits one. |
| [Function completion](#function-completion) | Return the actual parent at the final transition when the writer owns all remaining construction. Preserve genuinely unfinished graphs in the owner. |
| [Availability while adding paths](#availability-while-adding-paths) | Prove a value reaches its actual use through future appends. A current dominator tree alone is insufficient. |
| [Module admission](#module-admission) | Successful construction guarantees structural validity. Preserve unverified import and explicit verification. Public naming remains open. |
| [Same-brand writers](#same-brand-writers) | Keep owned state independent of loans. Use distinct proof identities for simultaneous owners, including when both use the same Rust brand. |
| [Identity after a writer ends](#identity-after-a-writer-ends) | Preserve static distinctions on saved IDs. A reusable type label alone cannot justify skipping an owner check. |
| [Unique and reusable brands](#unique-and-reusable-brands) | Allow one caller macro at ordinary module creation. Keep scoped entry macro-free. Preserve the role on saved IDs. |
| [Returning unfinished work](#returning-unfinished-work) | The lifter owns its construction state. LLVMKit must support this through a generic API. The storage design remains under review. |
| [One source instruction](#one-source-instruction) | The lifter records the semantics of each executed instruction in IR. Branch events are the first concrete reporting need. |
| [Folder contract](#folder-contract) | A folder supplies a typed result or declines. The builder emits on decline. Custom folders add no error type. |
| [Duplicate names](#duplicate-names) | Follow LLVM when creating a named value. An occupied spelling triggers suffix selection. Both builder styles return the typed result. |
| [Folding and defined behavior](#folding-and-defined-behavior) | Keep ordinary LLVM semantics. Validate operand rules and keep execution guarantees distinct from folding results. |
| [Publication and failure](#publication-and-failure) | Prepare one complete operation under exclusive access. Keep consumer code and destructors outside the irreversible writes. |
| [Exact schema identity](#exact-schema-identity) | Require invariant proof carriers, sealed construction and typed field selection. Keep the LLVM type, name and memory access distinct. |
| [Plain pointer access](#plain-pointer-access) | Choose the type at the load. The stored value supplies the store type. Preserve the stronger contract on typed fields. |
| [Alignment for ordinary memory](#alignment-for-ordinary-memory) | Use the alignment established for the address. Emit explicit `align 1` when no stronger guarantee exists. |
| [Exact operand relationships](#exact-operand-relationships) | Use the same generic type when it really denotes one LLVM type. Keep a checked relationship for independently discovered inputs. |
| [Observation during construction](#observation-during-construction) | Distinguish a literal constant from an inferred value. Preserve durable facts across loans and scope conclusions to their premises. |

## LLVM compatibility

**Pure Rust rewrites.** The compatibility target is the observable
behavior of LLVM for supported inputs and operations. LLVMKit has no
C++ implementation or requirement to accept existing LLVM C++ source
or binaries. Use upstream code and fixtures as behavioral references.
Keep the [build and runtime independent of LLVM](../../../../README.md#design-principles).

Use familiar LLVM names where they help Rust callers. Let Rust ownership,
typed operands and consuming builders express the requirements of each
operation. Ordinary exclusive and scoped calls share the same semantics.

Distinguish the meaning of existing IR from the defaults for constructing
new IR. Preserve LLVM semantics when parsing. Document any deliberate
builder difference and how to request the upstream behavior. The
[calling convention example](../../../type-safety-vs-llvm.md#deliberate-divergences-from-upstream-defaults)
illustrates that distinction.

**Tracking upstream.** Follow [LLVM `main`](https://github.com/llvm/llvm-project/tree/main/llvm)
as the compatibility target. For each comparison, resolve `main` to a
specific commit and record its SHA. Read the language reference, source,
TableGen definitions and fixtures at that same revision. Record the
version of any LLVM binary used to check behavior separately.

The [current source baseline](../../../../README.md#status) remains LLVM
22.1.4 until the implementation advances. Preserve the revisions attached
to earlier results. When adopting upstream changes, retest the stronger
Rust builder guarantees against the new rules. The
[direct call comparison](experiments/function-config/README.md#following-upstream)
shows why the revision matters.

## Operand availability

A caller that knows the concrete control flow can keep an ordinary typed
block builder and typed values directly. A worklist of runtime-discovered
blocks needs a common representation. Let the caller explicitly retain
selected typed operands with an open block when it needs this. An ordinary
reborrow and a scoped loan must expose the same valid operands. Storing
the item emits no instruction, changes no block signature and adds no
edge. A separately stored ID remains useful for observation. It cannot
certify its own availability at a new use.

Keep the application responsible for queues, metadata and named fields.
[Mergen saves assumptions independently on the two arms](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/analysis/PathSolver.ipp#L426-L450).
It [distinguishes ordinary restoration from loop handling](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LiftDriver.hpp#L7-L24).
[Cranelift](https://docs.rs/cranelift-frontend/latest/cranelift_frontend/)
likewise leaves the source variable mapping to its client.
[LLVM's verifier](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp#L5164-L5186)
checks availability at the actual use. A [GVN failure](https://github.com/llvm/llvm-project/issues/58418)
illustrates why equal expressions do not imply interchangeable definitions.

### Internal acceptance test

```text
allowed      move [left, x] as a unit
forbidden    lend [right, x] when only left defines x
also test    exchange just the saved fields inside the library
```

The [internal experiment](experiments/d13-probe/README.md) found that
Rust rejects the swap in a normal helper after isolating storage, but
accepts it in code that can name the underlying fields. An opaque closure
rejects that exact swap even in the declaring module. A deliberate raw
index substitution during a visit still compiles there. The closure
also requires consuming and packaging the work item again.

**Decision.** Preserve D13 as a requirement. Test internal callers as well
as downstream ones. Keep raw construction authority out of scheduling,
branch selection, ordinary builders and scoped adapters. Require a separate
account of how the smallest storage operations preserve the relationship.
Do not declare either experiment sufficient for production or expose a
mandatory suspension protocol. The choice of storage representation and
the names of public conveniences remain open.

The [queued pair trial](experiments/queued-pair/README.md) keeps the
site in the types of the stored block and its value. Rust rejects
exchanging those fields even inside the queue. An ordinary writer and
a scoped call can share one helper. Exposing the common storage lifetime
makes the swap compile. Keep the distinction between stored sites and
live writer visits. The graph adapter still has access to a writable
raw ID. A deliberate substitution there compiles and fails the trace
audit. Keep this as a negative control for the next representation.

### Application state access

**Working direction.** Make ordinary Rust state accessible to both
builder styles. Application-defined getters, setters, maps and direct
fields may coexist. LLVMKit need not prescribe the application's field
layout or require a special setter. A pure lookup can return a typed
operand. Give a helper that needs to emit IR an explicit writer borrow.
Keep the choice of what to compute and store with the application.

The [state access trial](experiments/state-access/README.md) lends the
writer and a real mutable state reference together. The same map helper
uses concrete arithmetic and the typed graph. This removes the writable
ID projection from the earlier visit. The ordinary form needs both an
exclusive owner loan and a type that captures its duration. Dropping
either protection in the trial admitted a wrong-path use. Preserve these
negative controls when evaluating a simpler API.

This is evidence for D3, D4 and drafts D12 through D16. The experiment's
layout trait, guard representation and single seed are provisional.
Reusing a queued item preserves its state in place.

**Fresh successors.** When every path to a new child must pass through
the parent, carry forward operands already available at the branch.
Consume the parent and keep separate types for the two children from
the moment they can emit new definitions. Preserve the exact function,
type and definition. Only the permission to use a value needs to narrow.
Keep the branch condition and block together when moving into storage.

The [fork experiment](experiments/state-fork/README.md) applies that
rule to an application map without walking its entries. Both builder
styles use the same terminator. Let the caller choose the snapshot
strategy. A `Clone` bound alone permits a shared mutable slot that can
carry a sibling's result to the wrong block. Require the split to
produce state typed for each child. Keep the concrete lifetime encoding
provisional. A destination that can later acquire a bypassing predecessor
does not qualify for this rule.

### Mixed destinations

Keep the [single consuming branch](README.md#conditional-branch-destinations)
for ordinary and scoped builders. Determine how many copies of application
state are needed from the work the caller wants to continue. Each existing
destination gets its declared arguments from the actual source builder.
Adding an incoming edge gives no new authority to write that destination's
body.

| What the caller wants to continue | Requirement on application state |
| --- | --- |
| Neither arm | Supply the arguments. No state transfer is required. |
| One fresh child with a fixed incoming edge | Allow moving the record once, retaining the operands available at the branch. |
| Both such children | Let the application produce separately typed states. |

Under draft D14, keep the split bound off builder acquisition, field access
and single moves. A helper that emits control flow must hand back the
actual continuing builder if the caller needs to keep writing. This
preserves the source used when supplying an argument, even after nested
expressions introduce blocks. The [consumer comparison and linked trial](experiments/availability-under-growth/mixed.md)
explain the distinction between an existing body accepting more edges
and a fresh child closed to new edges.

### Combined trial

The [disposable workspace](experiments/composition/README.md) connects
an ordinary frontend, an owned incremental translator and a rewrite pass.
It exercises a typed move into a single continuation without requiring
the application to split or clone its record. The queue also supports
separately typed states for a fork. Keep the local bounds and one
consuming terminator. Improve the diagnostic for a missing split before
committing to the dispatch mechanism.

**Keep branch roles through publication.** The source site determines
which values the source may send. It cannot establish which branch a
label belongs to. Bind a fresh place and its directed edge together.
Keep the constructor away from code holding both arms. A deliberately
reversed conditional can verify while computing the wrong answer.
Include a comparison against source semantics in the D13 checks.

**Recheck the facts a planned edit depends on.** An exact result may
still exist after one of its operands changes. Distinguish a retired
definition from a changed match. When a plan is stale, preserve the
module and let the caller inspect the current operands. The trial's
copy and verification of a candidate are experimental recovery measures.
They do not supersede M5.

## Repeated destinations

A switch may send several cases, including its default, to the same
destination. A conditional branch may do this too. For a single PHI the
rule looks like this.

```text
source ── true  ──► join      supply x once for source → join
       └─ false ──► join      record [x, source], [x, source]
other  ───────────► join             [y, other]
```

[Mergen stores a generalized loop snapshot per source](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L705-L731).
That policy is useful for client state. [LLVM counts predecessor edges](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp#L3372-L3417)
and compares the actual definitions for repeated sources.
[MLIR encountered this during translation](https://github.com/llvm/llvm-project/issues/53165).
Even two instructions computing the same bits have distinct identities.

* When the caller deliberately repeats a destination, accept one typed
  argument tuple for the group. Reusing the prepared destination must
  preserve its borrow of the open target. There is no second tuple to
  mismatch. Keep both successor occurrences in the terminator, CFG and
  PHI accounting. Register both operand uses under D5.
* If independently prepared arms can alias, compare the admitted identities
  on attachment. Check the entire branch, including projected operand counts,
  before recording either arm. A refusal preserves the source builder and
  leaves the graph, uses and analysis revision unchanged. For an incremental
  switch the unit of success is one explicit addition. Earlier successful
  cases survive a refused addition.
* A late PHI gets one obligation per distinct source with all corresponding
  occurrences. Adding another occurrence after supplying the value must
  agree. Inputs may differ across distinct source blocks. Availability must
  hold at each use. Never silently split edges, invent a value, insert a
  `select` or collapse the branch. A caller needing two different values
  can build two intermediate blocks explicitly.

### Evidence for repeated destinations

At [70dcfb73](https://github.com/r3bb1t/llvmkit/commit/70dcfb73),
rust-analyzer traced `cond_br_call` through
[`cond_br_seeded`](../../../../crates/llvmkit-ir/src/ir_builder.rs#L10186)
to [pair admission](../../../../crates/llvmkit-ir/src/ir_builder.rs#L10302).
It accounts for capacity but the subsequent writes can still reject a
conflict after recording an earlier input. The [PHI predicate](../../../../crates/llvmkit-ir/src/phi_check.rs#L70)
and [resumed predecessor test](../../../../crates/llvmkit-ir/tests/ssa_publication.rs#L335)
already distinguish identity and multiplicity. Whole-branch refusal is a
stronger contract for construction, including internal callers.

Reproduce with [AmbiguousPhi.ll](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/test/Verifier/AmbiguousPhi.ll).
Run `llvm-as < case.ll -o /dev/null` on the original, then replace the
second `%j` operand with `%i`, then remove the second pair. With
`LLVMParseIRInContext` and `LLVMVerifyModule` from LLVM 22.1.2 on the
equivalent named-block cases, parsing succeeded for each variant. Verification
rejected the conflicting pair, accepted the repeated value and rejected
the single occurrence. The source reference is LLVM 22.1.4. This tests LLVM
semantics only. It does not demonstrate atomic publication in llvmkit.

## Function configuration

**Working decision.** Accept a standalone configuration for simple
and customized functions. Its signature determines the return type and
parameter list. Keep the module loan short. Reserve `FunctionBuilder`
for constructing the body. The exact creation method and return shape
remain under review.

Use the signature's tuple of typed parameter views in both APIs. For
example, given `fn(Ptr, i32) -> i32`, these two setups have the same
effect when the caller can promise `noalias` for the pointer.

```rust
// Ordinary helper
let (data, index) = cfg.params_mut();
data.name("data").no_alias();
index.name("index");

// Scoped alternative
let cfg = cfg.with_params(|(data, index)| {
    data.name("data").no_alias();
    index.name("index");
});
```

In either form, `index.no_alias()` fails to compile. Let Rust infer
parameter positions. Keep the position with the attribute inside the
library as well. A runtime position still needs checked access. The
views borrow only the configuration. They grant no graph authority.

The [configuration experiment](experiments/function-config/README.md)
compares direct mutable access with a scoped closure. Both can preserve
the signature and the positions of individual parameters. Keep the
requirements local to the relevant parameter, linkage or convention.
General helpers should not have to repeat those bounds. A static fact
removes its own error. Check runtime facts such as a supplied external
name or imported type at the boundary that admits them.

The experiment also reproduces five inputs the current builder and
verifier accept but LLVM rejects. A typed facade that converts back to
independent numeric positions and attributes still permits a wrong
attachment inside the library. Review the [internal contract](#internal-acceptance-test)
and [publication steps](#consequence-for-rust-results) before adopting
a representation. The experiment leaves production behavior unchanged.

## Direct typed calls

**Working decision.** When constructing a direct call to a known typed
function, use its agreed signature, calling convention and ABI attributes
on the return and fixed parameters. Apply this to ordinary and scoped
builders, including calls made before the body is started. Naming a
result or supplying other options cannot change the call contract.
Keep conflicting overrides out of the typed interface. Preserve the
contract across loans and use the exact callee when resolving a saved ID.
If an edit invalidates that evidence, establish the new contract before
relying on it again.

For example, both call styles in the [current reproducer](experiments/function-config/README.md#direct-calls)
should produce this agreement in the proposed design.

```llvm
declare fastcc i32 @lookup(i8 zeroext)

; Inside a caller with an i8 argument %x
%result = call fastcc i32 @lookup(i8 zeroext %x)
```

Keep independent optimization promises such as `noalias` separate.
Duplicating every attribute would conflate two different roles. Exact
ABI agreement is a deliberate construction guarantee even on targets
where different spellings might lower compatibly. Preserve the original
call on import and apply the relevant LLVM rules when validating it.
The [upstream comparison](experiments/function-config/README.md#following-upstream)
records the distinction. An unknown indirect target still needs its own
contract.

## Starting a function body

**Working decision.** Use one function creation operation. Attaching
the first basic block starts the definition. Ordinary and scoped builders
follow the same rule. Neither creating a typed function nor calling it
requires the caller to promise a body in advance.

```text
add function ──► declaration ──► first block attached ──► function.finish()
                 callable       body in progress         completed body
                      └──────── same typed function ID ─────────┘
```

For a new function with zero blocks, apply LLVM's
[declaration linkage rule](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst#L310-L311)
at [module completion](#module-admission). Only `external` and
`extern_weak` permit a declaration. An `internal` function may wait in
the draft while other functions call it, but it needs a body before the
module can finish. Other LLVM rules still apply. In particular, legal
linkage alone cannot establish that the module is valid.

After the first block attaches, [function completion](#function-completion)
applies even if the caller drops or forgets the builder. An empty first
block is already part of a body. Never treat an abandoned body as a
declaration or invent a terminator. Keep the callable signature stable
through this transition. A copy of the ID grants no second writer.

[LLVM distinguishes a declaration from a materializable body](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Globals.cpp#L328-L336).
The zero-block rule here describes fresh construction. It makes no
assumption about a lazy reader. [Mergen calls a declared symbol](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/Semantics_Helpers.ipp#L154-L170)
and [LLVM's tutorial reuses a declaration when defining the function](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/examples/Kaleidoscope/Chapter3/toy.cpp#L484-L495).
The [current typed call test](../../../../crates/llvmkit-ir/tests/typed_call_projection.rs#L52-L74)
also creates the callee before its body. The whole-module completion
contract still needs a demonstration.

## Function completion

**Revised direction.** See [D17](validity/construction/recommendation.md).
The ordinary route has no separate completion step. A consuming terminator
can return the surrounding graph when its authority proves completion.
For independently discovered blocks, the next visit can report completion.
The following earlier proposal is limited to an explicit request for
publication at an arbitrary point in a free-order build.

Automatic closure can be an ownership transition. The final traversal
need not seal blocks one by one.

```text
FunctionBuilder ── finish ──► completed function     no writer remains
                        └──► reason + same builder   fix and retry
```

Check unfinished bodies and switches in creation order, then outstanding
incoming values in source and successor order. Include the affected IDs
in diagnostics. Keep explicit early sealing for a caller who wants to
exclude later predecessors before `finish`. Auto-closing at success
requires no change to earlier definitions. There is no public path from
a completed function to this construction writer. A later editor must
also reject old construction authority, even when the owner ID survives.

The builder owns the record of outstanding work.
[Safe Rust permits forgetting a handle](https://doc.rust-lang.org/std/mem/fn.forget.html).
An abandoned body or switch remains incomplete. Returning the builder
lets the caller retry if they still hold the required authority. It does
not resurrect a lost one. Discarding an incomplete draft remains possible.
A completed body with an open but satisfied incoming list needs no
further action. Function completion alone cannot certify a whole module.

### What the experiment established

[The driver](experiments/switch-probe/examples/completion.rs) runs one
helper with ordinary ownership and scoped creation. It ends the exit
body before requesting a PHI, supplies a repeated incoming pair, fails
completion on a missing input, then still adds a PHI to an earlier
block. It supplies both outstanding inputs and completes without explicit
seals. Failures compare all debug-visible graph fields before and after.
Forgetting a body, a switch or a destination with a missing input still
blocks completion. The [model](experiments/switch-probe/src/completion.rs)
checks by shared reference and wraps the owned graph on success. A stale
destination cannot obtain the mutable graph back through its shared view.
See [commands](experiments/switch-probe/README.md#follow-up-on-completion)
for the runs on Rust 1.96.0 and 1.101.0.

This isolates one function under a fresh guard, integer arguments,
constants and one late PHI per destination. It omits arbitrary edits,
use lists, general SSA availability and module publication. A shared
borrow by itself would be insufficient with mutable graph cells.
[Current SSA completion](../../../../crates/llvmkit-ir/src/ssa_builder.rs#L1140)
may complete individual blocks before the final filled-block check.
The proposed construction boundary requires any such writes to be
staged separately. [Cranelift exposes bulk sealing](https://docs.rs/cranelift-frontend/latest/cranelift_frontend/struct.FunctionBuilder.html#method.seal_all_blocks).
[LLVM's tutorial](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/examples/Kaleidoscope/Chapter5/toy.cpp#L810-L830)
verifies finished functions and discards failed construction.
[Mergen extends a switch as targets are discovered](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/analysis/PathSolver.ipp#L478-L515).
The application decides when it has finished discovering targets.

### Zero predecessors

Require exactly the inputs justified by the edges. A PHI with no
predecessors has no missing input. The explicit empty form below parsed
and passed LLVM 22.1.2 verification. Replacing the first return with
`br label %dead` makes verification fail. An empty PHI in the entry
block also passed verification. This observation concerns structural
acceptance only. It grants no defined run-time result and supplies no
default for a missing input.

```llvm
define i32 @z() {
entry:
  ret i32 1
dead:
  %z = phi i32
  ret i32 %z
}
```

Use the same parser and verifier commands as for repeated destinations.
See [LLVM's actual first-pair test](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/AsmParser/LLParser.cpp#L8312-L8355).
For a caller requiring at least one path, expose that as a stronger
precondition. Do not silently add an incoming value.

## Availability while adding paths

[Open the interactive branch example](experiments/late-branch.html)
in a local browser. Compare the original route, the bypass and the
explicit repair. All three are alternative completed graphs. Both
llvmkit and LLVM 22.1.2 verified the repair, where a PHI in `middle`
takes `%x` from `left` and zero from `other` before passing its result
through `source`.

For a late PHI input, ask whether the value is available on the
**original incoming edge**. The position where a helper happens to be
running is irrelevant. An ordinary instruction in the predecessor is
available before its terminator. An `invoke` result is available on its
normal edge, including as a PHI input, even if other paths into the
normal block prevent its general use there.

```text
left defines x ──► middle ──► source ──► join receives x
                     ▲
other ─ ─ ─ ─ ─ ─ ─ ┘     a later branch can skip x
```

Keep a statically established relationship for a known source and its
operands. A saved ID alone carries no such relationship. Where discovery
requires a check, accept a durable use only if all allowed future paths
preserve it. The [growth experiment](experiments/availability-under-growth/README.md)
connects all still-extendible sources through one analysis node to all
open targets. It catches the bypass above, yet allows an open intermediate
block if all possible new paths still execute the definition. This is
a sufficient test for ordinary definitions under the stated assumptions.
It is a candidate algorithm, with no commitment to scanning on each use.

If a proof is missing, let the caller supply an explicit block parameter
or wait until the relevant edges are closed. Missing inputs to a declared
parameter remain obligations of the draft. Never register a speculative
operand as established. A check
valid only in the current graph can support observation under a shared
loan. Even a currently unreachable block can acquire predecessors. Do
not generalize the [current dominance query](../../../../crates/llvmkit-ir/src/dominators.rs#L446)
into a persistent proof. [LLVM treats PHI inputs specially](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Dominators.cpp#L130-L179).
[Sealed SSA construction](https://c9x.me/compile/bib/braun13cc.pdf)
explains why incomplete predecessor sets matter.
[Mergen gathers sources before creating loop PHIs](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L610-L656).
Its choices about which state to merge or widen stay with the client.

The open issue is the Rust representation of durable source evidence in
a heterogeneous worklist. Do not assign a generic proof to edge-defined
results without checking their LLVM-specific rules.

### Preparing a branch with arguments

**Working decision.** Preserve where each incoming value is available
when preparing `join.incoming((x,))`. The destination determines the
expected type. The source of the branch determines whether it can send
`x`. Keep that evidence through attachment, including in internal helpers.
When both facts are established, neither calls for a runtime check.
The [linked comparison and type experiment](experiments/availability-under-growth/README.md#sending-a-value-to-an-already-built-block)
show why the source matters even for a typed destination.

```rust
// Proposed syntax. Only left computed x. Entry computed base.
left.br(join.incoming((x,)));
right.br(join.incoming((base,)));
// Replacing base with x must fail on this known fork.
```

### Using a value while a block is open

**Decision A.** Require evidence at the use.
Keep an open block usable as a destination. An ordinary instruction
must never restrict which branches can be built later. Omit a general
promise API. It would have to police new paths through earlier blocks,
including cases added to existing switches. Use static evidence whenever
the construction history establishes the relationship. An unknown
future predecessor alone does not disqualify an established operand.

* A value that must be computed on the way in stays usable. An open loop
  header alone is no reason to introduce a PHI or make an add fallible.
* When the application wants the value supplied by whichever path runs,
  use an explicit typed block parameter. Its result can be used immediately.
  Incoming values can arrive later. Check each at its own source.
* When the application wants a particular definition, preserve its exact
  identity. If a bypass is still possible, wait for the missing fact or
  structure the graph to exclude that path. Never silently replace the
  requested definition with the current value of a variable.

Apply this to ordinary and scoped writers. D1 and D2 keep finishing a body
separate from closing its inputs. D3 and D4 preserve classified operands
and typed results. D5 accounts for the uses on the edges. D7 alone proves
no path relationship. D8 still requires verification at admission. Under
either reading of D10, a missing definition on a reachable path is malformed
IR, regardless of the program's intended behavior.

[Drafts D12 through D16](doctrine-drafts.md) require keeping facts across
valid reborrows and inside publication. A saved ID permits lookup. The
operation that uses it must also have evidence of availability. Ask for
that evidence once at admission when the relationship is dynamic. Keep
the add infallible when its prerequisites are established. Diagnostics
should identify the missing path or suggest an explicit input.

[Mergen and the loop example](experiments/availability-under-growth/loop.md)
explain why this matters. Even a verifier cannot choose between the start
of a computation and its updated value for the application.

## Module admission

**Updated scope.** [D17](doctrine-drafts.md#d17-validity-by-construction)
governs builder output. The naming proposal below is provisional. Keep
unverified parsing available independently. See the
[completion experiments](validity/construction/recommendation.md).

Reserve the convenient public type `Module<B>` for a verified graph.
Keep the proof inside the implementation and make each transition
visible in the method's contract. This is a working proposal for D8,
pending doctrine review.

```text
parse(text) ──► unverified ──► verify ──┐
                                        │
completed construction ── D8 today ─────┼──► verified access
                                        │        │
edited graph ──► verify ────────────────┘        └── edit consumes access
```

* Parsing can return a structurally unverified graph. An explicit
  verified convenience call can compose both steps. Keep the distinction
  between malformed input, a violated IR rule, a recognized unsupported
  feature and an explicit input limit. Report the stage and source location
  where possible. Early detection of a malformed PHI should keep its
  precise diagnostic. Do not promise that syntax alone distinguishes all
  unsupported IR. An optional diagnostic reader may return errors, spans
  and a partial syntax view. It must not mint a module or proof-bearing
  operand. Inference of missing declarations and semantic upgrades
  require an explicit import policy. No implicit graph repair.
* Construction offers scoped and ordinary observations of facts already
  established. A caller can inspect a folded constant or a finished block
  while other functions remain incomplete. Only the module boundary can
  discharge remaining cross-function, symbol, metadata and global rules.
  A completed function in a draft cannot be used to enter an arbitrary
  verified-module pass pipeline.
* Inspection preserves verification. Arbitrary editing consumes it
  **before** mutation. The editor must establish verification for its
  exact output before returning a module, including when a callback
  unwinds or exits early. No stale verified alias can survive. An
  abandoned editor need not recover the old graph automatically.
  Validation can reuse evidence only for the precise graph and rules
  covered. Keep the independent verifier until constructive coverage
  is demonstrated.

```rust
// Proposed spellings. Both readers consume a shared source view.
let source = Module::parse_verified(text)?;
let facts = analyze(&source)?;
let output = ModuleBuilder::new(name)?;
let completed = rebuild(&source, &facts, output)?;
let result = completed.verify()?; // Current D8 boundary
```

[bin_lift checks its completed output](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-llvmkit/tests/end_to_end.rs#L92-L136).
[Mergen runs successive optimization pipelines](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/MergenPB.hpp#L36-L105).
Neither workload needs to publish an unfinished graph as verified.
[llvm-as](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/tools/llvm-as/llvm-as.cpp#L121-L153)
performs verification as a distinct step after parsing.
[llvmlite exposes both steps](https://llvmlite.readthedocs.io/en/v0.26.0/user-guide/binding/modules.html).

### Why the distinction matters

At [7f91c539](https://github.com/r3bb1t/llvmkit/commit/7f91c539),
rust-analyzer resolved [the parser](../../../../crates/llvmkit-asmparser/src/parser.rs#L251)
to `Module<DynBrand, Unverified>` and
[verification](../../../../crates/llvmkit-ir/src/module.rs#L7705) to
`Module<B, Verified>`. Calling those two operations on the
[late-path examples](experiments/availability-under-growth/README.md#cross-checks-against-actual-ir)
gave a concrete reason to keep both phases internally.

| Input | Current llvmkit parse | Separate verification |
| --- | --- | --- |
| Same predecessor twice with different PHI inputs | Reject | No module |
| New path bypasses the definition | Accept | Reject |
| Invoke result used on the matching normal edge | Accept | Accept |
| Invoke result used on the unwind edge | Accept | Reject |
| `define i32 @z() { ret i32 poison }` | Accept | Accept |

The same poison return also passed LLVM 22.1.2. The
[LLVM UB manual](https://llvm.org/docs/UndefinedBehavior.html)
explains why structural admission cannot prove defined behavior for
all executions. The [D10 proposal](doctrine-drafts.md#proposed-scope-of-d10)
separates this from what the generated program can do. A verifier result
cannot justify assuming a nonzero denominator or substituting a default.

## Same-brand writers

A plain lifetime on a writer, even an invariant one, can be identical
for two independent mutable borrows. [The weak program](experiments/owner-loan-probe/weak.rs)
swaps those writers and carries a local operand across owners in safe
Rust. A helper taking `&mut Writer` needs protection against replacement.

```text
owned Job A ── bind A ── writer at block 1 ── writer at block 2
owned Job B ── bind B ── writer at block 1
                          ↑ same Rust owner type, different proofs
```

Use a fresh identity for a group of loans **when uniqueness is otherwise
unknown**. Pair it with a short invariant position loan and exclusive
access to the graph. Use direct evidence when an existing identity
already proves uniqueness. Keep runtime ownership and origin checks
where application storage legitimately mixes independently created
instances. A successful admission lets the same helper operate directly
until its proof expires.

**Working decision.** Once ownership and availability are established,
exclude foreign operands from the error type of the operation in
both APIs. Whether emission can fail for independent reasons follows
the [publication rule](#consequence-for-rust-results).

The [macro-free experiment](experiments/context-probe/README.md) borrows
a distinct named context alongside each active graph. Jobs in a
collection can reuse the context in sequence. A fresh scoped entry uses
a higher-ranked callback instead. A separately stored, protected map
retains a common origin across visits. This can move the ownership
check to the whole map when its entries share the required facts.
The model restricts the graph to one append-only entry.

The [counterexample](experiments/context-probe/weak.rs) drops a writer
that holds its own claim, then reclaims that name for a different
graph while an old value is still usable. Borrowing the context
externally prevents this specific mistake. The ordinary context's
process-wide claim can conflict across workers.

**New trial for dynamic owners.** The [worker experiment](experiments/context-probe/README.md#independent-workers)
avoids a caller macro and a process-wide claim. A worker checks out
a context once on its thread, then can borrow it for successive jobs.
It can split that borrow into distinct left and right contexts. A job
with its saved IDs can move to another worker. A live operand backed by
the thread-local claim must stay on the original thread. A control
that drops this restriction accepts a foreign operand in safe Rust.

The same function can also run under `WorkerContext::scope(start)`
with no check at entry. This composes with the ordinary path even
while the ordinary context is in use. The outstanding choice concerns
independent callers on the same thread. A second ordinary claim can
fail. If both callers must start infallibly, without sharing the
parent or running inside a callback, keep evaluating the local guard.
These experiments establish no general necessity for a macro.

The [earlier Rust experiment](experiments/owner-loan-probe/README.md) returned
owned jobs from a factory and kept them in one collection. Both Rust
versions rejected replacing active writers and mixing their operands.
Ordinary code provided one guard per graph binding, reusable across
successive block loans. The closure form supplied the guard internally.
Neither form checked ownership during arithmetic. The mechanism and
spelling remain open. In particular, guard diagnostics are poor and
this does not solve raw representation integrity inside the library.

rust-analyzer resolved [two simultaneous owners](../../../../crates/llvmkit-ir/tests/builder_typed_memory.rs#L248-L281)
to [`Module::dynamic`](../../../../crates/llvmkit-ir/src/module.rs#L6641).
[bin_lift lends a backend to each step](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/session.rs#L69-L80).
[Mergen restores work in separate visits](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LiftDriver.hpp#L7-L24).
[LLVM's insertion-point API](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h)
permits repositioning. Keep that power away from a helper entrusted
with one append point.

## Identity after a writer ends

**Investigation.** Moving the entire module identity into a temporary
writer loses a compile-time guarantee. The [linked experiment](experiments/brand-probe/README.md)
saves actual `i64` results. A map of output IDs refuses a source ID
at insertion when their brand types differ. With a shared type, the
map accepts it and llvmkit detects the mismatch on resolution.

**Recommendation for review.** Preserve D7's static distinction across
writer visits. Keep these questions separate.

* Can the caller distinguish the source from the output in a saved
  map? A persistent type parameter suffices.
* Does a live operand belong to this exact module? Use an established
  unique owner or a fresh identity. A label reused by several live
  jobs cannot justify the current unchecked transfer of a value slot.
* Does a stored ID still resolve? Check the instance and any remaining
  liveness conditions. At a new use, establish availability separately.

The current registered path supplies a unique live owner through a
runtime claim. Keep that guarantee wherever existing code relies on
it. A fresh identity tied to a whole module can span ordinary and
scoped writer visits, but it restricts how long callers can store that
module's IDs. A reusable label for a collection of same-type jobs is
an additional option under review. The experiment leaves registry
removal and public spellings open.

## Unique and reusable brands

**Option C, earlier proposal.** Keep the registered default for a
named module. Let the caller explicitly create `Module<Reusable<R>>`
when several jobs share a role. A generic helper taking `&mut Job<B>`
can operate on either. Keep `R` and `Reusable<R>` distinct through
block IDs, value IDs and internal helpers. Require a unique brand for
registered creation, including permanent retirement. A failed
registration must never switch modes.

The [linked experiment and controls](experiments/brand-probe/README.md#unique-by-default-and-reusable-by-choice)
show where the distinction matters. A plain application map accepts
another job's ID when the types coincide. Check the owner when
admitting such an ID. Keep proofs of ownership, liveness and
availability separate. A protected use can rely on the admitted
facts for as long as they remain valid.

The current `branded_once::<DynBrand, _>` retires a registry entry
while `dynamic` can still issue that type. The instance check refused
the stale result. The trial disallows this overlap, but wrapping
`DynBrand` loses role separation inside the adapter. The compile-only
alternative preserves it at the real typed API boundary. D13 still
requires evidence at the storage boundary before adoption.

**Updated recommendation for review.** The
[whole-build trial](experiments/brand-probe/README.md#one-identity-for-the-whole-build)
lets the scope cover an entire input, including many separate block
writer visits. Within that scope keep a distinct construction identity
in the values, application map and active storage. Local results survive
the writer. At completion keep the role on the owned module and on IDs
the application explicitly saves. Check those IDs against the actual
instance when the role can repeat. The evidence applies to owner
identity. Future paths, edits and erasure have separate proof obligations.

**Agreed constraint.** Ordinary construction may use one macro at module
creation to give the build a fresh identity. Keep block visits, helpers
and arithmetic free of identity macros. Scoped construction accepts a
named function or closure without a caller macro. Both forms must let
the application own its state and use ordinary mutable references.

The [caller trial](experiments/brand-probe/README.md#returning-unfinished-work)
passes a new builder into a helper and gets unfinished work back. The
caller keeps the identity alive across successive visits. The same
helper can run inside scoped construction. The macro spelling, guard
implementation, storage layout and registry policy remain open. No
production dependency or change to D7 follows from this permission.

## Returning unfinished work

**Downstream requirement.** The lifter is self-contained. Its caller
supplies the input and can keep, move and resume an unfinished job.
The lifter owns its IR construction state, worklist and saved values.
Its caller needs no LLVMKit builder, guard, context or construction
lifetime. The lifter can still lend a backend to its own helpers.
Keep CPU state and lifting policy in the application.

**Proposed mechanism.** Keep the direct and scoped LLVMKit entry
points. Allow an application to construct a generic owner internally
and return it as part of an unfinished job. The
[factory experiment](experiments/brand-probe/factory.md) uses safe
Rust with a private owner and an application-defined work type.
An ordinary method such as `step(&mut self)` lends the contents to
a named helper. Temporary block writers can come and go within that
helper. The application keeps its typed state across calls.

The private storage lifetime is shared across instances. Keep it
hidden behind independently scoped access, including in the storage
helper. Relaxing the inner bound let a deliberately injected helper
mix jobs. Keep the D13 checks for both layers. The experiment leaves
the public names, broader storage proof and integration with multiple
blocks open. The downstream requirement does not commit LLVMKit to
the trial's `Owned` or `Family` types.

## One source instruction

**Downstream requirement.** The lifter records the semantics of each
executed source instruction in LLVM IR. A branch event is the first
concrete reporting need. Further report contents remain open. The
application decides how to explore paths. LLVMKit supplies IR operations
and typed results. Preserving semantics allows folding, reuse and
optimization. An execution trace would be a separate requirement.

**Downstream boundary.** The application supplies decoded instructions
through its own trait, with or without `rusty_box`. The same lifting step
can borrow the instruction in either case. The lifter retains its state,
worklist and builder. LLVMKit needs no instruction source, decoder trait
or emulator dependency.

**Recommendation for review.** Keep an ordinary success distinct from
a branch with an unknown direction or destination. Return an owned
event that the caller can retain across the next step. Keep the
current SSA definitions in the lifter's typed state. Leave historical
register snapshots and automatic export of IDs undecided.

The [step experiment](experiments/brand-probe/factory.md#one-report-per-source-instruction)
tests returning data across the scoped visit. Folding can remove the
need for an instruction, and a single source operation can require
several IR instructions. Keep the generic LLVMKit requirement narrow.
The writer must allow emission and observation within the visit,
then allow an owned result to leave without extending the writer loan.
Do not infer rollback, completion of a block or permanent truth of a
path-dependent analysis from the existence of a report.

## Folder contract

**Working decision.** Keep the default constant folder, `NoFolder` and
optional custom folders. Give them the same contract. The folder can
return a valid replacement or decline. Only the builder emits the
requested instruction. No folder-specific error type or parallel family
of fallible operations is needed.

```text
block.int_add(x, y)
    Some(value)  → return that typed value
    None         → emit the add and return its typed result
```

This choice stays inside the builder. Both ordinary and scoped callers
receive the actual result directly when the other prerequisites are
established. A requested instruction name applies only to a newly emitted
instruction. Reusing an input leaves its name and identity intact.

Restrict the hook's output to values available here, from this owner,
with the exact result type. For example, an integer comparison needs its
boolean result type even though its operands are wider. Use the same
evidence as ordinary emission. A foreign or unavailable value must be
impossible to supply. Silently treating a rejected substitution as
`None` would hide a bug. The author of a custom rule is responsible for
its mathematical correctness under LLVM semantics, including flags and
poison. A well-typed replacement can still compute the wrong answer.

[LLVM CreateAdd](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h#L1403-L1410)
uses the supplied result or inserts an instruction.
[Mergen](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/OperandUtils.ipp#L829-L841)
returns the input for a symbolic integer plus zero. This simplification
is an example of a policy a client can choose. It need not become a
default llvmkit rule.

**Production gap.** The current [folder trait](../../../../crates/llvmkit-ir/src/ir_builder/folder.rs)
uses `IrResult<Option<_>>`. [IrBuilder::accept_folded_int](../../../../crates/llvmkit-ir/src/ir_builder.rs)
checks owner, exact type and availability after the hook. Keep those
protections until the proposed types carry the same guarantees, including
inside the library. Run hooks before dependent graph writes.

At [9477a7d5](https://github.com/r3bb1t/llvmkit/commit/9477a7d5), the
following existing tests passed. They cover current behavior, including
[typed hooks in both builders](../../../../crates/llvmkit-ir/tests/position_folder.rs)
and [rejection of a foreign result](../../../../crates/llvmkit-ir/tests/cross_module_handles.rs).
The proposed compile-time rejection remains to be demonstrated.

```sh
cargo +1.96.0 test --locked --offline -p llvmkit-ir \
    --test position_folder --test cross_module_handles --test constant_folder_builder --quiet
```

## Duplicate names

> [!WARNING]
> **The final local name can differ from the requested name.**
> When creating an instruction, basic block or function parameter, the
> builder replaces each NUL byte (`\0`) with `_` before applying LLVM's
> duplicate suffixes. For example, `"rax\0lo"` and `"rax_lo"` can become
> `%rax_lo` and `%rax_lo1`. Keep the typed ID if you need to refer to the
> same value later.

**Working decision.** Pass an ordinary Rust string as the last argument
when naming a result. The request belongs to that operation alone.
Put the warning in the builder guide and link to it from the named
methods' rustdoc. Calls emit no diagnostic.

**Trial spelling.** Give each operation that can name its result an
unnamed method and a `_named` companion. Use the same convention in
ordinary code and scoped callbacks.

```rust
let a = block.int_add(x, y);
let b = block.int_add_named(a, y, "sum");
let c = block.with_position(|w| w.int_mul_named(b, x, "product"));
```

The [bin_lift arithmetic helpers](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-llvmkit/src/builder.rs#L303-L335)
repeatedly supply an empty string. The shorter form removes that
argument. The trade-off is a longer completion list, especially for
operations such as `int_add_with_flags` and `int_add_with_flags_named`.
For a nameable result both methods should share one implementation
with the same operand constraints, return type, errors, folding and
publication. Only the requested spelling differs.

Only offer `_named` when a new result could take a name. For example,
`load` can have a companion. A void `store`, `br` or `ret` cannot.
For a call, require evidence of a non-void result before accepting a
name. This prevents a caller from supplying a name that the current
[`publish_instruction`](../../../../crates/llvmkit-ir/src/ir_builder.rs)
would silently discard on a void instruction.

The [standalone trial](experiments/context-probe/README.md#trying-the-paired-methods)
exercises these calls on regular and scoped builders. It compares
the recorded operands and flags, checks a fold that reuses its input
and tests the void restriction with fixed signatures.

**Working decision.** Mirror LLVM's automatic suffix selection for
duplicate naming requests. A collision introduces no caller error.
Keep the existing value's name. Give a newly emitted instruction the
available spelling. Ordinary and scoped calls share the naming policy.
If the [folder](#folder-contract) returns an existing value, leave its
name untouched and spend no suffix.

```text
Requested in a fresh function     sum    sum     tmp    tmp
Assigned by LLVM                 %sum   %sum1   %tmp   %tmp2
```

The function's symbol table shares a counter across local names.
Skip occupied candidates. Follow the [upstream global rules](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/ValueSymbolTable.cpp#L42-L80)
when assigning global names, including the NVPTX exception. A request
to find an existing external symbol is a separate operation. For example,
[Mergen's known calls](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/Semantics_Helpers.ipp#L154-L171)
use [getOrInsertFunction](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Module.cpp#L205-L225).
Keep exact symbol lookup and signature checking separate from naming
a fresh definition. This decision does not repair malformed input at parse time.

**Scope.** NUL replacement is an llvmkit convenience for local builder
requests. Preserve the rest of the string, including bytes after the NUL.
Keep exact symbol lookup, external symbol names and imported IR strict.
An external function named `"read\0file"` must never resolve to
`"read_file"` through this rule. Support for arbitrary non-UTF-8 LLVM
names remains a separate [representation issue](../../../divergences.md#d30--a-name-or-string-that-is-not-valid-utf-8-is-refused).

**Production gap.** The current shared name validator rejects NUL.
Keep the conversion at the local builder boundary so other callers retain
strict validation. [ValueSymbolTable::select](../../../../crates/llvmkit-ir/src/value_symbol_table.rs)
already handles normal collisions. It can still return `NameExhausted`
after a full suffix cycle. LLVM uses a [finite counter](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/ValueSymbolTable.h#L142)
and retries. A direct-return implementation needs a terminating rule
even if that cycle has no free spelling. Investigate extending the suffix
space only after exhausting the LLVM candidates. Keep name length limits
and storage representation in that analysis. No suppressed error,
infinite retry or implicit removal of a name.

At [f1298ab7](https://github.com/r3bb1t/llvmkit/commit/f1298ab7) the
following selections passed. They cover [shared local suffixes](../../../../crates/llvmkit-ir/tests/medium_builder_int.rs),
[global renaming](../../../../crates/llvmkit-ir/tests/global_value_names.rs),
[a folded result](../../../../crates/llvmkit-ir/tests/position_folder.rs)
and the [existing duplicate function rejection](../../../../crates/llvmkit-ir/tests/vertical_slice.rs).

```sh
cargo +1.96.0 test --locked --offline -p llvmkit-ir --lib value_symbol_table:: --quiet
cargo +1.96.0 test --locked --offline -p llvmkit-ir --test medium_builder_int \
    --test global_value_names --test position_folder --test vertical_slice --quiet
```

## Folding and defined behavior

The distinction matters even with literals of identical static type.
[This standalone caller](experiments/fold-preconditions.rs) built and
verified a module using [7463c50b](https://github.com/r3bb1t/llvmkit/commit/7463c50b).
The following are observed results.

| Operation | Default folder | `NoFolder` | Both verify |
| --- | --- | --- | --- |
| `udiv i32 7, 0` | `ret i32 poison` | division then return | yes |
| `udiv exact i32 7, 2` | `ret i32 3` | exact division then return | yes |

LLVM 22.1.2 also verified both explicit instructions. That does not
make them interchangeable for every purpose. Executing the first is
immediate undefined behavior. The second produces poison. An optimizer
can refine behavior. [LLVM's constant folder](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/ConstantFolder.h#L56-L66)
can reach a [division by zero fold](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/ConstantFold.cpp#L726-L738)
or a plain arithmetic fold. Compare
[llvmkit's exact folder](../../../../crates/llvmkit-ir/src/ir_builder/constant_folder.rs#L832-L854)
and the [LangRef rules](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst#L10614-L10681).
This is a reason to separate proof of source semantics from a successful
optimization, even if the arithmetic result is a concrete integer.

```text
typed inputs ──► LLVM operand rules ──► configured folder ──► typed result
```

* An ordinary wrapping add needs no divide-by-zero or overflow proof.
  Preserve types through folding. Keep facts about the returned definition
  distinct from facts about the operation requested. Never claim that an
  instruction exists merely because an operation was requested.
* For a defined scalar unsigned division, obtain a defined nonzero
  divisor. To promise a defined result, also account for the numerator.
  Signed division must exclude signed minimum divided by minus one.
  `exact` requires a divisibility guarantee to exclude poison. For vector
  operations establish the relevant conditions for every participating
  lane. Keep these obligations local to their operations.
* A conditional branch can establish nonzero on the appropriate successor
  for **that exact stable value**. A freshly loaded value or a second
  `freeze` of the same input cannot inherit that fact. An arbitrary
  `undef`-dependent computation need not agree across uses. If the
  application chooses to [freeze](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst#L13401-L13415),
  reuse that result for both the test and the division. Freezing alone
  cannot establish nonzero.
* An ordinary LLVM builder can express division even with a known zero
  divisor. It must not secretly insert a trap, fallback, `freeze`,
  branch or assumption. An explicitly selected folder may return a
  constant under LLVM rules. Choose instruction emission without folding
  when preserving the instruction itself matters. Never perform a
  panicking Rust division as a way to implement LLVM behavior.

[Mergen's arithmetic translation](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/Semantics_Arithmetic.ipp#L1302-L1378)
uses both direct constant arithmetic and IR folding. Handling source
language errors or machine exceptions belongs in the application.
[LLVM's UB manual](https://llvm.org/docs/UndefinedBehavior.html)
describes the danger of moving a division above its guard.

**Revised working decision for D10.** The ordinary operation has LLVM's
execution semantics. Neither the exclusive writer nor the closure form
requires a nonzero witness for `udiv`. The stronger facts above matter
only when claiming defined execution or justifying a transformation.
This supersedes the earlier requirement to prove nonzero by default.
The proposal changes the scope of the published D10 and awaits doctrine
review. Structural checks, type safety and Rust host safety remain mandatory.

### Reproduce the folding comparison

Run from the worktree root on Rust 1.96.0. The output is textual IR.

```sh
out=$(mktemp -d)
cargo +1.96.0 build --locked -p llvmkit-ir --lib --message-format=json > "$out/build.jsonl"
lib=$(python3 -c 'import json,sys
print(next(r["filenames"][0] for r in map(json.loads, sys.stdin)
           if r.get("target", {}).get("name") == "llvmkit_ir"))' < "$out/build.jsonl")
rustc +1.96.0 --edition 2024 --extern llvmkit_ir="$lib" \
    -L "dependency=$(dirname "$lib")/deps" \
    docs/design/ownership-implementation/m6c/experiments/fold-preconditions.rs \
    -o "$out/compare"
"$out/compare"
```

## Publication and failure

The useful unit of preparation is an operation with known effects.
One admission at the top of an arbitrary loop cannot predict its
storage requirements. No public budget, pre-counting or suspended
instruction stream is required.

```text
convert inputs → check facts → plan effects → reserve → publish → observe
       consumer code allowed                │ library │ consumer code allowed
```

1. Resolve external inputs, including conversions and a custom folder,
   without exposing partially changed state. Admit the actual result.
   Materialize any owned input and finish running downstream destructors
   that would otherwise fall inside publication. Keep the site fixed.
2. Determine all affected entries and projected counts before making
   semantic changes. Include new constants, names, use lists, successors,
   layout, revision changes and duplicate occurrences where applicable.
   If a component cannot be prepared without writes, account for it as
   a separate explicit effect or retain recovery. A refusal must preserve
   previously successful operations. A changed allocation capacity is
   private and cannot be an observable graph change.
3. A private, single-use prepared operation may commit directly **only**
   once all remaining steps are total. Do not expose callbacks, allow a
   foreign destructor, allocate unprepared storage or do fallible lookup
   between the first and last dependent write. Dropping or forgetting a
   prepared operation must never commit it. The public operation still
   publishes immediately. A later callback failure leaves a completed
   operation visible.
4. Keep M5 interruption protection until a stronger replacement is
   established at **every** writer. An unexpected interruption during
   a write must keep the graph unavailable, including to a caller that
   caught the unwind inside its own scoped callback. Do not turn this
   recovery path into a normal admission check.

### Consequence for Rust results

**Working decision.** Use Rust's standard allocation policy for ordinary
construction. Growing storage alone does not justify `Result`. Return a
typed value directly when the operation has no remaining recoverable
failure. Apply the same rule to ordinary and scoped calls.

```rust
let x = block.admit(saved)?;          // A separately stored ID can be foreign
let y = block.int_add(x, x);          // Already usable and the same exact type
let z = block.with_position(|w| w.int_add(y, x));
let id = z.id();
```

These calls work in the [isolated context model](experiments/context-probe/README.md)
when the caller handles the lookup error. The same rule should apply to
an exact type relationship established dynamically. Under the
[folder contract](#folder-contract), declining a fold is normal success.
No implicit cast, suppressed error, deferred failure or panic
converts a fallible operation into a direct one.

Rust's [default allocation failure handler](https://doc.rust-lang.org/std/alloc/fn.handle_alloc_error.html)
normally aborts a process linked with `std`. Ordinary operations assume
available host memory and representable allocations. A
[collection capacity overflow](https://doc.rust-lang.org/std/vec/struct.Vec.html#method.push)
can panic before allocation. Validate external sizes where they enter,
keep physical storage representable and handle LLVM format limits
explicitly. A deliberate caller budget or a fixed internal counter is a
separate constraint. No new abort or panic path is licensed.

**Production gap at [e304ed51](https://github.com/r3bb1t/llvmkit/commit/e304ed51).**
[IrBuilder::int_binop_outcome](../../../../crates/llvmkit-ir/src/ir_builder.rs)
still accepts dynamic widths and a fallible folder. An emitted unnamed
instruction passes through [begin_publication](../../../../crates/llvmkit-ir/src/module/publication_authority.rs).
It can encounter an interrupted edit, assembly printing or an exhausted
revision. Exclusive access should rule out conflicting readers. Keep
interruption recovery until partial updates are impossible. Investigate
replacing the edit counter with a fresh identity for retained analyses
where only equality matters. A write would invalidate the current identity.
Verify cache use, verification state, constant uses and edit targets
individually before changing that representation. Never wrap a counter
and let an old observation become current again.

### Evidence and counterexample

[The isolated model](experiments/publication.rs) appends an instruction,
both occurrences of a repeated operand and a revision. The weak control
calls a downstream destructor between writes. When it unwinds the graph
has a use without its instruction. The prepared version preserves the
earlier graph through conversion and destructor unwinds, a forgotten
preparation and deliberate exhaustion of a tiny revision counter. An
unwind after a successful operation preserves its writes. The driver
checks the actual unwind payload. Run from the repository root.

```sh
out=$(mktemp -d)
for c in 1.96.0 stable
do
    rustc +"$c" --edition 2024 -D warnings \
        docs/design/ownership-implementation/m6c/experiments/publication.rs -o "$out/check"
    "$out/check"
done
```

Both Rust 1.96.0 and 1.101.0 passed against the design baseline
[47af431e](https://github.com/r3bb1t/llvmkit/commit/47af431e).
This is a finite trace using [Vec capacity guarantees](https://doc.rust-lang.org/std/vec/struct.Vec.html#guarantees).
It has no graph aliases, interners, name table, nested publication or
allocator fault injection. It neither proves totality of real storage
nor handles process abort. See [Rust exception safety](https://doc.rust-lang.org/nomicon/exception-safety.html).

rust-analyzer traced [builder publication](../../../../crates/llvmkit-ir/src/ir_builder.rs#L12240)
through [use registration](../../../../crates/llvmkit-ir/src/instruction.rs#L3808)
and [edit completion](../../../../crates/llvmkit-ir/src/module/publication_authority.rs#L39).
The [production fault case](../../../../crates/llvmkit-ir/src/ir_builder/emission_fault_tests.rs#L118-L176)
exercises an interrupted insertion. LLVM's
[callback inserter](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h#L60-L90)
runs its callback after the default insertion. Preserve the stronger
llvmkit requirement that all observable effects agree, including reverse
uses and analysis invalidation.

## Exact schema identity

There is a concrete D13 failure in the current field projection.
A downstream caller can change which Rust schema a witness denotes
through subtyping. [Rust's TypeId documentation](https://doc.rust-lang.org/std/any/struct.TypeId.html#danger-of-improper-variance)
explains how distinct `'static` types can have this relationship.

```text
proof of General { i32 } ── implicit retag ──► claims Specific { i64, i64 }
                                                  │
                                              read field 1
                                                  │
                                             current panic
```

**Design requirement.** Make the parameters carrying exact identity
invariant throughout the proof chain, including nested fields and IDs.
For example, use the equivalent of `PhantomData<fn(S) -> S>` where the
exact schema matters. This requirement concerns proof identity. Ordinary
observation lifetimes may still shorten when sound. Freshness, owner
membership and liveness are separate requirements.

* A downstream declaration or derive may describe its fields using a
  closed set of layouts. The library owns proof construction. Include
  the nominal tag, ordered fields, nested identities and packing in
  the evidence. A caller-provided name, conversion or trait method
  cannot establish a relationship with a physical body.
* Distinguish declaring a fresh identified type, retrieving an established
  one and binding an existing imported type. Reject an exact binding
  conflict, including packing or an incompatible nested type. Use a
  distinct structural operation for literal types. Printed names are
  presentation or explicit lookup inputs. They cannot merge identities.
* A static selector must carry the selected field type to emission.
  Project from the admitted shape directly. Never use an assertion to
  reconstruct that relationship from an arbitrary stored body. A
  runtime field index still needs checked selection.
* An opaque pointer retains address space. A typed access carries its
  access type separately. It cannot certify the address is dereferenceable,
  suitably aligned or within the lifetime of an allocation.

[LLVM separates literal and identified structs](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst#L644-L656).
[Clang carries extra information in Address](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/OpaquePointers.rst#L205-L218).
[Mergen computes a byte address before choosing a load width](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/OperandUtils.ipp#L1459-L1488).
A [reported LLVM migration problem](https://github.com/llvm/llvm-project/issues/148100)
illustrates the ambiguity of recovering a pointee from a pointer alone.

### Typed field access across visits

**Keep the field's exact access type through the load.** The
[combined experiment](experiments/composition/memory.md) uses the real
derive. A selector for `Record::offset` carries enough information to load
an `i64`, add `4i64` and store the result directly with either builder.
A dynamic index needs one checked selection. Passing an address to
another helper or reopening the same pending block introduces no new
uncertainty about the access width.

Carry the base alignment separately and reduce it using the target's
field offset. Keep the aggregate identity invariant through the saved ID.
In the trial, weakening just that ID reopened nominal substitution
through both address types. Keep access availability tied to the block.
An independent ID can still be compared after the writer ends.

### Plain pointer access

**Working choice A.** For an ordinary load through an opaque pointer,
choose the type at the call. A store takes its type from the value.
Require no intermediate wrapper. Both builder styles should accept the
same operations. The spellings below are sketches. See
[alignment for ordinary memory](#alignment-for-ordinary-memory).

```rust
// Plain pointer to bytes
block.store(0x1122_3344_5566_7788i64, ptr);
let first = block.load_as::<i8>(ptr);

// Field selected from a known schema
let offset = block.field_gep(record, RecordFields::OFFSET);
let old = block.load(offset);
block.store(old, offset);
```

[Mergen's test](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/test/Tester.hpp#L5690-L5713)
writes a 64-bit value and reads the low byte at the same address.
Its [memory helper](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/OperandUtils.ipp#L1459-L1512)
uses a byte GEP, gives the width to its solver and creates a typed load
on demand. A store uses the supplied value. The [caller](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/OperandUtils.ipp#L1638-L1665)
explicitly adjusts the value to its intended width before the store.
[bin_lift](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-llvmkit/src/builder.rs#L422-L456)
also supplies a width on reads and a value on writes.

An `i8` load produces an exact `i8` even after an `i64` store. It reads
one byte at that address. The target's byte order determines which byte
of the integer that is. No conversion is implied. A runtime width needs
an admitted type at the load. Keep the exact result type through helpers.

Preserve the typed field path. Reject an `i32` store to the `i64` field
and prevent the plain-pointer overload from silently accepting a field
as an untyped address. Internally retain the exact access type through
publication. A future reusable access description would need a separate
use case that benefits from linking several operations.

### Alignment for ordinary memory

**Working decision.** For new non-atomic loads and stores, both builder
styles default to the strongest alignment established for the address
that remains valid at the use. Emit explicit `align 1` when no stronger
guarantee exists. The width of an access alone proves nothing about its
address. Keep established facts across builder visits. A partial set of
predecessors cannot establish a lasting guarantee at a join.

For example, the [packed field reproducer](experiments/composition/memory.md#current-library-overstates-packed-field-alignment)
starts with an 8-byte aligned allocation. Its second field starts 4 bytes
later. Both the load and the store should use `align 4` even on a target
where the ABI alignment of `i64` is 8.

[LLVM's builder](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h#L1858-L1892)
and LLVMKit's [load](../../../../crates/llvmkit-ir/src/ir_builder.rs#L6868)
and [store](../../../../crates/llvmkit-ir/src/ir_builder.rs#L7194)
use the ABI alignment when the caller omits it. An arbitrary byte
address can lack that guarantee. [LLVM's rules](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst#L11608-L11616)
make an overstated alignment undefined behavior. In [existing LLVM IR](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst#L11618-L11620),
omitted alignment on an ordinary non-atomic load means ABI alignment.
Preserve that meaning on import and respect explicit alignments.

This is a planned [difference in builder defaults](#llvm-compatibility).
Callers can request LLVM's default by explicitly supplying the target ABI
alignment when they can guarantee it. Validate the alignment's numeric
form when constructing it. A well-formed alignment alone cannot prove
the address satisfies the caller's promise. Atomic operations have
separate requirements.

### Linked schema observations

The [earlier evidence](experiments/README.md) was metadata-only.
The [new script](experiments/schema-observation.py) builds the default
library and runs the existing archived caller in a separate process.
Run from the root of [e65cffdb](https://github.com/r3bb1t/llvmkit/commit/e65cffdb)
with the new script, or at this docs-only checkpoint. The production
crate sources are unchanged from the earlier `ee05047b` baseline.

```sh
python3 docs/design/ownership-implementation/m6c/experiments/schema-observation.py 1.96.0
python3 docs/design/ownership-implementation/m6c/experiments/schema-observation.py stable
```

Both Rust 1.96.0 and 1.101.0 gave the following outcomes.

| Fixture | Observation |
| --- | --- |
| [Single declaration](experiments/nominal.rs), no overlapping implementations, warnings denied | Retagging `StructOf`, `SchemaValue` and `LoweredField` compiled. This changes nominal identity only. |
| Same source with the invariant control | Retagging `StaticAccessValue` failed with E0308. |
| Archived declarations with different layouts | Default compilation warned about conflicting implementations. Denying warnings refused this fixture without its local lint allowance. |
| [Archived caller](experiments/variance-runtime-main.rs) with the original fixture's `allow(coherence_leak_check)` | Linked successfully with warnings denied elsewhere. The process exited 101 at [read_field](../../../../crates/llvmkit-ir/src/ir_builder.rs#L5078) on the supposedly impossible field selection. |

The physical mismatch is conditional on the distinct-layout declarations.
The simpler nominal issue stands independently. rust-analyzer resolved
the type returned by [the schema writer](../../../../crates/llvmkit-ir/src/module/identified_types.rs#L116)
to [StructOf](../../../../crates/llvmkit-ir/src/struct_schema.rs#L615).
Inspect the covariant markers in that definition,
[SchemaValue](../../../../crates/llvmkit-ir/src/struct_schema.rs#L539)
and [LoweredField](../../../../crates/llvmkit-ir/src/struct_schema.rs#L675).
No fix is included. Require the nominal case to fail on the redesigned
API regardless of the future status of the lint. Also retain legitimate
same-schema controls. Do not rely on a compiler warning to enforce D13.

## Exact operand relationships

Consider a helper that can reuse either operand and return a value of
their exact type. A regular generic suffices if `S` means one type.
Two arbitrary `IntDyn` values could be `i37` and `i64`. A shared Rust
category alone cannot establish that they agree.

```text
known i37 + known i37  ────────────────────► same generic helper
imported x and y       ── check once ──┐           ▲
classified add         ── already known ┴── exact S ┘
```

Keep a relationship as data when it must survive storage. Optionally
open it with a fresh type for a sequence of ordinary operations. A scoped
closure can perform the same opening internally. A library helper with
an already classified add should take that add, preserve both operand
roles and pass on its evidence. Never rematch it, silently cast a value
or require guessing its width from a finite list.

```rust
// From the shape-only model. The same helper handles static and imported values.
fn reuse<S>(first: bool, lhs: Value<S>, rhs: Value<S>) -> Value<S> {
    if first { lhs } else { rhs }
}

let saved = {
    make_guard!(key);
    let [x, y] = Pair::admit(a, b)?.open(key);
    let result = reuse(false, x, y);
    Pair::retain(x, result)
};
let returned = saved.with(|[x, y]| reuse(false, x, y).id());
```

The example shows the transfer of a proof when a helper returns an
existing definition. The equality survives closing and reopening the
pair. Two separate openings produce independent types, even when they
happen to describe identical widths. Combining them requires retaining
a common proof or explicitly establishing equality across them.
Use a plain shared generic for static cases. Do not require a separate
guard or a pair wrapper for every static add.

Choose the precise relationship an opcode needs. Equal vector element
types alone cannot establish matching lane counts and scalability.
A vector comparison, for example, preserves lane shape while producing
an i1 element type. A pointer address space cannot certify a memory
access schema. A dynamic shape proof supplies no owner, liveness or
position proof. Keep those independent under D16.

### Evidence for generic helpers

[The shape model](experiments/owner-loan-probe/shapes.rs) uses synthetic
input descriptors, with no graph, arithmetic, folder or instruction
storage. Run the [same caller harness](experiments/owner-loan-probe/README.md#results-and-limitations)
against [ef1ef5e5](https://github.com/r3bb1t/llvmkit/commit/ef1ef5e5)
with these docs-only additions. On Rust 1.96.0 and 1.101.0, it accepted
static and recovered exact types, refused differing widths, scalar
versus vector and fixed versus scalable shapes at admission, and
rejected independent shape mixing and pair forgery at compile time.
The compile failures cover callers. The storage boundary still needs
the D13 controls.

Compare the existing [i37 case](../../../../crates/llvmkit-ir/tests/semantic_integer_instructions.rs#L128-L156),
[admission method](../../../../crates/llvmkit-ir/src/ir_builder/position.rs#L827)
and [classified editor](../../../../crates/llvmkit-ir/src/integer_binary.rs#L404).
[LLVM's verifier](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp#L4317-L4345)
requires type equality. MLIR distinguishes
[matching shape](https://mlir.llvm.org/doxygen/classmlir_1_1OpTrait_1_1SameOperandsAndResultShape.html)
from [matching type](https://mlir.llvm.org/doxygen/classmlir_1_1OpTrait_1_1SameOperandsAndResultType.html).
[Mergen's arithmetic helper](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/OperandUtils.ipp#L895-L935)
illustrates the need to carry the resulting value across folding.

## Observation during construction

A frontend storing an integer result needs to answer two questions.

| Question | Authority for the answer |
| --- | --- |
| Is the exact result a `ConstantInt`? | Inspect the actual definition, including a result returned by the folder. |
| Does analysis currently prove a constant value? | Inspect the graph and any path assumptions under which the analysis is justified. |

One answer can change while the other stays the same. I ran
[the standalone query](experiments/known-bits-at-joins.rs) against
[27e7de52](https://github.com/r3bb1t/llvmkit/commit/27e7de52).
It uses three independently completed and verified functions.
Each has a PHI whose first input is 42.

| Other path | Actual constant object | `compute_known_bits` gives a constant |
| --- | --- | --- |
| Returns early | no | 42 |
| Supplies 42 | no | 42 |
| Supplies 43 | no | no |

The query checks the broader `Constant` category. The PHI fails even
that test. The negative analysis result in the last row says that the
full constant is unknown. Other bits can still be known. No pass replaced
the PHI in this experiment.

**Construction rule.** Allow direct observation of already established
facts under a short read, including the actual folded result. An
application can retain its typed ID and exact literal bits across later
writer loans while the underlying definition is preserved. It can also
store conditional analysis results as its own data. A result relying on
the current predecessor set, memory, flags or assumptions cannot become
a durable operand proof solely because it was saved. Give analysis of a
draft only the inputs it can soundly reason about. Model missing PHI
inputs as unknown for a conservative analysis or decline the query.
Never feed an incomplete PHI to a finished-graph analysis as if all
inputs were present. Even a sealed PHI can depend on other open PHIs.

```text
actual constant 42       → store the exact value and its type
PHI inferred to be 42    → retain the PHI ID and the reason for the inference
new input 43             → retain the ID, reconsider that inference
```

[The Mergen article](https://nac-l.github.io/2025/01/25/lifting_0.html)
discusses using LLVM reasoning to choose where to continue. The
[solver](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/analysis/PathSolver.ipp#L426-L469)
keeps branch assumptions separate and leaves an unresolved default
for heuristic outcomes. The client owns the choice to follow a path,
fork work or defer a decision. A compiler folding conditions has the
same underlying need. An unconditional IR rewrite requires a proof
valid at the use, independent of temporary client assumptions.

See [llvmkit's PHI analysis](../../../../crates/llvmkit-ir/src/analysis/value_tracking.rs#L2142)
and [LLVM's incoming context and intersection](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/Analysis/ValueTracking.cpp#L1918-L1977).
Reproduce on Rust 1.96.0 from the repository root.

```sh
out=$(mktemp -d)
cargo +1.96.0 build --locked -p llvmkit-asmparser --lib --message-format=json > "$out/build.jsonl"
read_lib() {
    python3 -c 'import json,sys
print(next(r["filenames"][0] for r in map(json.loads, sys.stdin)
           if r.get("target", {}).get("name") == sys.argv[1]))' "$1" < "$out/build.jsonl"
}
parser=$(read_lib llvmkit_asmparser)
rustc +1.96.0 --edition 2024 -D warnings --extern llvmkit_ir="$(read_lib llvmkit_ir)" \
    --extern llvmkit_asmparser="$parser" -L "dependency=$(dirname "$parser")/deps" \
    docs/design/ownership-implementation/m6c/experiments/known-bits-at-joins.rs \
    -o "$out/check"
"$out/check"
```
