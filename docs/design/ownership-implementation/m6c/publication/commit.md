# A direct result requires a closed write path

[Evidence index](README.md) · [Rust experiment](kernel.rs) · [Caller](caller.rs)
· [Unmodified LLVMKit caller](reenter.rs) · [Sources](UPSTREAM.md)

## Three observable outcomes

```text
user code, admission     private graph change         notification
       |                         |                        |
 refusal or unwind        no user code here           may unwind
 keep accepted prefix     complete or contain         keep this write
```

A direct operation is justified if its inputs already carry its semantic
premises, storage can represent the result, and there is no way to
resume an invalid issuer. A fresh exclusive reborrow by itself does
not prove the last condition. The [live writer experiment](README.md#faults-inside-real-construction)
demonstrates why.

1. Give ordinary and scoped writers the same private append capability.
   Keep the root, positioned emitter and observation borrows exclusive
   where mutation could conflict. A read-only folder view cannot issue
   mutations. A renderer cannot hold a writable handle to the same graph.
   End all such loans before the internal publisher is borrowed. Do not
   expose an uncommitted guard or depend on the caller running `Drop`.
2. Run any downstream iteration, conversion, schema discovery, name
   access and folder code before changing dependent state. Consume or
   drop caller-owned temporaries **there**. Convert to library-owned,
   sealed data with no user `Drop`, `Hash`, `Eq`, formatter or callable.
   No callback or implicit destructor may run between checking premises
   and using them. Recheck after a callback only if its capability really
   permits intervening mutations. Prefer denying that capability.
3. Build the actual node, structural use links and dependent records.
   Allocated but unlinked records are the records to install, not a
   second IR or delayed construction job. Never hand a pending ID
   to a caller. Derive indices and reverse uses from the same D5/D13
   role walk. Include multiplicity, name, memberships, revision, any
   redirects and pending SSA state in the same visibility boundary.
4. Commit with a restricted constant set of private operations. Prefer a
   closed, total link step. For a varying number of writes prove the
   whole loop, including counters and destructors. Otherwise prove exact
   restoration for every prefix, or keep the current fail-closed guard and
   the affected writer fallible. Retain the interruption barrier on all
   routes where recovery has not been established. Never make a direct
   issuer coexist with a reachable poisoned owner. A scoped API can also
   catch an unwind **inside** its scope, so closure syntax changes nothing.
5. The graph is coherent before any explicit notification or user return.
   An observer error here describes a **completed** operation. Keep the
   result alongside that error or let the caller notify separately. Never
   repeat the insertion implicitly. A callback with its own sequence
   preserves each completed operation even if it later returns an error.

A failed individual admission changes no semantic state of that operation.
A public multi-step helper can preserve an explicitly documented prefix.
If type A was independently registered before type B was refused, A
persists. A new constant **user** can change reverse uses, so it cannot
be smuggled in as invisible preparation for a refused composite. Either
expose that as its own completed operation or stage it with the consumer.
A purely private, complete leaf cache entry has no observable ID, order,
name, revision or edges until its specified introduction. Prove this
including any storage enumeration. If the ID or order can escape, the
entry is observable. Queries must remain pure.

## Real downstream callbacks

Run `python3 reenter.py` using the [same tool environment](README.md#faults-inside-real-construction).
This uses the production dependency at bc72da1c, compiled in the research
manifest's dev profile, and an external Rust 1.96.0 caller compiled with
`-O -C overflow-checks=yes`. Its LLVM output still references the integer
dispatch, admitted append, publication and unwind paths. Symbol mentions
include metadata. They are not instruction counts or a proof of safety.

* A folding add skipped the name conversion entirely. A refusing assembly
  sink's attempted insertion got `MutationWhilePrinting`. A pre-insertion
  `AsRef` unwind left the printed IR unchanged.
* The same receiver allowed another add **inside** the conversion of
  `outer`. The output orders `inside` before `outer`.
* The destructor of an owned name unwound after binding `after`. The
  next request received `after1`. All four adds were present. LLVM 22.1.4
  returned 46, 47, 54, 62 at argc 1, 2, 9, 17 both before and after O2.

Use a final borrowed `&str` on named methods. Keep NUL rejection on
insertion. This supersedes the earlier local substitution suggestion for
review under the user's no-repair requirement. Do not normalize on the
caller's behalf. Preserve insertion-only naming, including folded operations,
and LLVM duplicate suffixing. Check representable byte length before
concatenation, search the finite suffix space without wraparound aliasing
and diagnose a full cycle. A display-only advisory hint with different
semantics would change this contract. Do not introduce one to remove `?`.

## What the smaller experiment proves

Run `python3 inspect_kernel.py`. The [standalone model](kernel.rs) has one
invariant i32 append point, direct arithmetic, immediate wrapping literal
folding, an add-zero identity rule, structural duplicate uses, consuming
return and a separately fallible choice callback. Callers need no commit
step. Its inline literal representation models bits, not production
constant interning. It tests a different question from the mixed workspace.

* With a private tail guard, faults after the node, first use and both
  uses restored the **entire** empty initial body including its near-carry
  revision. A fault after completion kept both occurrences and advanced
  exactly once. All four cuts passed with equal and distinct inputs.
  The rollback relies on a unique tail, no external observers, exact
  post-state identification and a trusted private unwinder. It does not
  cover arbitrary PHI replacement, general maps under internal failure
  or a second panic in cleanup. Never use public RAII as the guarantee.
* The separate narrow `install` experiment links prepared lists of real
  records, including two contributions to the same use head. It checked
  order and cardinality over 1,024 installs in each configuration. The
  heads are private to the experiment. No consumer `Cell` capability
  follows. Prefer disjoint exclusive fields or grouped mutable heads
  in production. A production token must bind each head to its operand,
  a relationship the isolated splice itself does **not** prove.
* The external consumer caught a pre-decision unwind, closure destructor,
  explicit refusal and post-write notification unwind. The accepted
  prefix remained usable. It returned 44, 46, 56, 104 at argc 1, 2, 7,
  31 raw and optimized. Crossing origins gave E0521, reentry E0499,
  fabrication through private fields E0616 and reuse after return E0382.
* The emitted host LLVM IR on x86-64, Rust 1.96.0, optimized with overflow
  checks enabled, had no direct panic call or growth in `splice` or
  `install`. The latter retained eight deallocation call sites in cleanup
  of list temporaries. The Vec control retained `grow_one`. The larger
  `Body::publish` still contained four direct panic references and allocator
  failure handling, despite none in `int_add` itself. The harness asserts
  the distinction. Neither symbol absence nor a destructor-based rollback
  proves public panic freedom. Audit transitive callees and dependencies.
  These experiments establish feasibility for a narrow link, not a
  recommendation to allocate a linked list node for every use.

**No-unwind perimeter.** Rust has no stable signature bound proving an
arbitrary closure, iterator or destructor cannot panic. `UnwindSafe`
does not do that. A custom callback can diverge, abort, or panic twice.
Do not catch it and manufacture a value. Preserve structure if it unwinds,
propagate its own errors, and document responsibility for its behavior.
Admit recognized rewrites and explicit custom substitutions separately.
No-result means ordinary emission only for a documented decline. A wrong
owner, wrong exact type, unavailable value or callback error is never a
decline. A structurally admitted same-type lie remains a semantic error
of the custom provider.

## Which operations may share a direct writer?

The [authority-only control](authority.rs) adds a restriction that a
short reborrow alone cannot express. It separates two dimensions.

| Before commitment | During commitment | Where it can live |
|---|---|---|
| Total | Total | Direct writer, direct result |
| May refuse | Total after admission | Same direct writer, checked result |
| Total or may refuse | Can leave an interrupted owner | Only behind a capability excluding **every** live direct writer, or the whole reachable writer stays checked |

A name that can be rejected before insertion is compatible with a
subsequent direct add. A named path with an interruptible map write
is different. Even if it returns a `Result`, catching an unwind can
leave its sibling add callable. An error return type does not revoke a
loan. The same applies across unfinished functions sharing one publisher.
Let them hold disjoint local state. Their short active publication loans
must be drawn from a common healthy domain. Do not mix a fallible-only
legacy publisher into that domain through a second local handle.

Run `python3 inspect_kernel.py`. The control used the same helper on
ordinary and scoped loans. An ineligible input preserved the direct
writer, a forgotten public loan left the prefix intact, and a deliberately
interrupted separate owner operation fenced subsequent access. Mutating
both callers to overlap the interruptible operation with the direct
loan gave E0499. The records model only authority. No public split into
two kinds of ordinary block is required. The private issuer stays
inaccessible. Keep both methods on the same public block once **both**
paths meet the middle-column requirement. Until then retain checked
publication on that domain.
