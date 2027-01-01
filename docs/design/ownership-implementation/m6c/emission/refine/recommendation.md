# Writing instructions after the API refinement

> **Follow-up.** The instruction experience is approved. For construction
> identity use the [independent-owner recommendation](roots/recommendation.md).
> The thread-local acquisition described in this earlier proposal is
> preserved as a comparison only.

**Use one reusable context for ordinary construction. Give a block the
exclusive right to emit. Keep the function signature on the block, and
keep only the current point and exact shape on an operand.**
The caller needs neither `make_guard!` nor a completion operation.

[Runnable Rust callers](examples) · [Actual LLVM output](records.ll) ·
[What can fail](effects.md) · [Reproduce the experiments](README.md)

This refines the approved direction at
[e36aadf8](https://github.com/r3bb1t/llvmkit/commit/e36aadf8).
It supersedes the earlier entry, guard, helper and shape-binding
spellings. The [instruction families](../reference.md) and
[typed internal issuer](../internal.md) remain the broader design.
Only the research lab has changed. M7 is paused.

## Start here

This function is in [the signature caller](examples/signature.rs).
The direct arithmetic and return are tested in a restricted writer.
Production still has to meet the [publication conditions](effects.md).

```rust
type Sum = fn(i64, i64) -> i64;

fn build<'m>(
    module: ModuleBuilder<'m>,
    name: &str,
    cx: &mut Context,
) -> Result<ModuleBuilder<'m>, Error> {
    let f = module.add_function::<Sum>(name)?;
    let mut entry = f.entry(cx);
    let (x, y) = entry.params();
    let result = entry.int_add(x, y);
    Ok(entry.ret(result))
}
```

```text
module ── add_function ──► function ── entry ──► open block
   ▲                                               │
   └────────────────── ret(value) ◄────────────────┘

application context ─── borrowed for this visit ─── released
```

The module comes back with the same type each time. In a loop write
`module = build(module, name, &mut cx)?;`. The named lifetime in
`build` tells Rust which of the borrowed inputs the result depends on.
The module does not borrow the name or context. A second use of the
block after return is E0382. No `First`, `Next` or `finish()` appears.

The inline spelling is `module.add_function::<fn(i64, i64) -> i64>("sum")?`.
Use the alias only when it helps. For forward declarations the stored
symbol already contains the type.

```rust
let pending = module.declare::<fn(f64) -> f64>("negative")?;
let module = module.define(&pending)?.with_entry(|mut entry| {
    let (x,) = entry.params();
    let result = entry.fneg(x);
    entry.ret(result)
});
```

The old `d.typed()` attached a marker to a fixture ordinal. It did no
validation. Remove it. Real registration, checking a saved symbol and
narrowing an unknown declaration are separate responsibilities.
[Signature rationale and limits](signatures.md).

## Who can emit?

| Situation | Recommended spelling | What the compiler retains |
| --- | --- | --- |
| Ordinary owner | Acquire `Context::try_current()?` once. Use `f.entry(&mut cx)`. | The unique context loan distinguishes visits, including consecutive definitions of the same signature. |
| Simultaneous ordinary owners | `let (mut a, mut b) = cx.split();` | Disjoint invariant child types. The parent cannot be reused while a child is still usable. |
| Independent scoped owner | `Context::scope(\|mut cx\| ...)` around a whole driver | Fresh root without a thread claim. The driver can use ordinary imperative entry calls. |
| Scoped function | `f.with_entry(\|mut b\| ...)` | A fresh visit and a checked return to this exact parent. |
| Scoped code with a real failure | `f.try_with_entry(\|mut b\| ...)` | Use `?` inside the body. An early rejection preserves completed emissions. |
| General instruction helper | `fn bump<P>(mut e: Emitter<'_, P>, a: Address<P, i64>) -> Int<P>` | Nonterminating operations only. The output is independent of the helper loan. |
| Restricted algorithm | `ops: &mut impl IntegerOps<P>` | Static dispatch on the declared operations only. No access to the full writer. |
| Saved application state | `let saved = entry.id(sum);` then `entry.admit(&saved)?` | Stable scalar identity and shape. New availability requires checking the owner and, for a local, the defining body. |

Prefer direct methods for ordinary code. A helper using mixed operations
normally takes `entry.emitter()`. Reserve a sealed capability for code
that should be unable to store, branch or terminate. Keep the method
bodies shared. Only a helper which actually consumes the block and
returns its parent needs the parent's type. See the [helper comparison](helpers.md)
and [fallible callback experiment](errors.md).

The lab exercises the shared-brand case of D7. Keep production's
distinct module brand parameter wherever it is already known, including
declarations and saved IDs. Treat the point as additional evidence of
current availability. Never erase a known owner just to get the shorter
type shown for the default case. Reused or shared brand types still
need the owner tag on admission.

### The cost of removing the guard

A plain constructor returning the same type cannot make different
invocations distinct simply by returning `impl Trait`. Unrelated
mutable borrows can have equal lifetimes. Even a fresh scoped binder
can overlap a sufficiently long-lived ordinary borrow when both issue
the same lifetime-only type. [The weaker programs compile](weak.rs).

The recommendation takes one explicit thread-local root claim for
the ordinary caller. The live context and values stay on the thread.
A forgotten root leaves that claim busy. A borrowed pair handles two
simultaneous writers. It cannot give an unbounded runtime collection
of unrelated, independently owned roots identical static types.
Scoped roots avoid the claim. Keep ordinary point and scoped visit
types disjoint. [Identity argument](identity.md) · [Two owners](session.md).

## A helper and a complete memory update

[The downstream caller](examples/records.rs) builds an array of records,
writes a nested field, updates it and reads back a nested array element.
It runs both ordinary and scoped forms.

```rust
fn bump<P>(mut e: Emitter<'_, P>, offset: Address<P, i64>) -> Int<P> {
    let old = e.load(offset);
    let next = e.int_add(old, 4i64);
    e.store(next, offset);
    next
}

let path = RecordFields::HEADER.then(HeaderFields::OFFSET);
let rows = entry.alloca::<[Record; 4]>()?;
let i = entry.int_and(index, 3i64);
let row = entry.array_gep(rows, i);
let offset = entry.field_gep(row, &path);
entry.store(seed, offset);
let next = bump(entry.emitter(), offset);
let counters = entry.field_gep(row, RecordFields::COUNTERS);
let slot = entry.array_gep(counters, i);
entry.store(next, slot);
let result = entry.load(slot);
let module = entry.ret(result);
```

The field chain is independent of the visit and may live in an
application struct. Rust derives the leaf type from the real LLVMKit
selectors. The application explicitly bounds its index. No implicit
inbounds, narrowing or alignment promise is added.

Keep `?` at allocation. Two legal Rust schemas can disagree on what
the same named LLVM type contains. Both the production caller and
the lab reproduced that conflict. Current production additionally
constrains arrays through `VecElem` in two places. Separate array layout
from vector lane eligibility. [Memory findings](records.md).

## One arithmetic loop

```rust
fn sequence<P, T: Integer>(
    ops: &mut impl IntegerOps<P>, mut x: Value<P, T>, y: Value<P, T>, n: usize,
) -> Value<P, T> {
    for _ in 0..n {
        let sum = ops.int_add(x, y);
        x = ops.int_mul(sum, y);
    }
    x
}

let initial = sequence(&mut entry, x, y, n);
let wide = entry.zext_to(initial, bits)?;
let other = entry.zext_to(y, bits)?;
let (mut e, left, right) = entry.match_width(wide, other)?;
let product = sequence(&mut e, left, right, n);
let result = e.low_word(product);
let module = entry.ret(result);
```

`Runtime` says each value is an integer. `ExactWidth<'_>` carries the
equality established by this particular binding. The loop preserves
it with no repeated comparisons. There can be only one live exclusive
binding per point in this experiment. `low_word` is an explicit
truncation justified here because the only runtime sources were legal
extensions of i64. Equal widths alone would be insufficient. [Full
caller](examples/width.rs) · [Restrictions](exact.md).

## What is ready for a decision?

* Rust enforced owner and point separation in the tested callers,
  consumed terminators, scoped non-escape, narrow authority, exact
  operands and typed paths. The temporary types appear in detailed
  hover, especially on split contexts. No annotation is required at
  ordinary call sites.
* [The real caller](production.rs) folded 40 + 2 to 42. The next
  inserted adds obtained `%sum` and `%sum1`. A caller normally wants
  the value. Keep a detailed emission result for those who need to
  know whether a new instruction exists. [Mergen and bin_lift](session.md)
  motivate retaining results in application state.
* One grammar and one writer serve both access styles. The laboratory
  implements a small subset. Its private rows, scalar IDs, constant
  folder and recovery control demonstrate call contracts. They are
  insufficient to establish general D13 validity or production panic
  freedom.

### Where to keep errors

Keep failures for ambiguous identity, real symbol or schema admission,
runtime relations, unsupported conversions and fallible extension
points. For local names preserve the documented spelling policy and
LLVM collision behavior. Suffix exhaustion still has to be handled.
The [effect table](effects.md) traces every proposed direct result,
including folds, literal materialization, GEP, names and publication.

Direct ordinary operations are conditional on a total private commit.
If a production operation can still refuse a write, keep that exact
error there. Do not hide it inside `entry`, a helper or a last
verification step. The existing interruption barrier remains required.

### Proposed implementation order after approval

1. Fix the root and point contract. Port the weak and negative controls
   before changing any production signature. Keep saved identity
   separate from available operands. Preserve D7 across every ID conversion.
2. Bind supported signatures once at declaration. Implement the two
   entry paths over one consuming block. Preserve early-error prefixes.
3. Prove one production vertical slice covering typed add, constants,
   folding, uses and consuming return against the existing fault tests.
   Make each result direct only where the effect gate is met.
4. Add the restricted reborrow and the small arithmetic capability.
   Reuse the exact operation records for runtime-bound shape equality.
5. Separate array element representation from vector lanes. Extend
   schema admission, compose field selectors and check the named
   record case through the real publisher.
6. Apply the same contracts across the existing emission reference.
   Keep the compiler controls, editor probes and LLVM oracle as checks.
   No change to M7 or to independent verification follows from this trial.

### One policy choice

I recommend allowing the explicit one-per-thread root for ordinary
construction. The alternative, if ambient state is unacceptable even
there, is one outer `Context::scope` or an explicit lexical brand for
unrestricted independent roots. No per-instruction owner comparison
is needed in either design. This policy choice and authorization to
implement are separate. No production work is authorized by this report.
