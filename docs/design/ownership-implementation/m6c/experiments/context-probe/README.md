# Can an ordinary block builder reject foreign operands without a macro?

Yes in this isolated model. The [caller](src/main.rs) owns a collection
of graphs of the same Rust type. It takes ordinary mutable references,
calls a helper inside and outside a closure, visits a different job,
and returns to the original job. The [library](src/lib.rs) uses safe
Rust and the standard library. The graph records integer arithmetic
and calls in a single append-only entry. This is compiler evidence
for a proposal, separate from the production API.

For independent workers, see the [thread and scope experiment](#independent-workers).
The original registry below remains a comparison.

## What supplies the identity?

```rust
enum Lift {}
enum Rebuild {}
let mut lift = BuilderContext::<Lift>::acquire()?;
let mut rebuild = BuilderContext::<Rebuild>::acquire()?;

let mut a = first.entry(&mut lift);
let mut b = second.entry(&mut rebuild);
let x = a.arg();
let y = b.arg();
let sum = b.int_add(y, y);
// b.int_add(y, x);   // expected Named<Rebuild>, found Named<Lift>
```

Only context acquisition in this excerpt returns a result.
The model checks for a duplicate context at acquisition. A context
can serve many jobs sequentially. Opening a known entry borrows
both graph and context for the same lifetime. The value carries that
lifetime and the context type invariantly. The exclusive borrow
keeps the context occupied while a value can still be used. The
shorter borrow of the helper's `&mut BlockBuilder` ends at each call.

```text
Lift context      [A, save x]   [B]   [A, recover x]
Rebuild context   [B, save y]
```

A different context type separates simultaneous builders. A second
live context with the same type is refused even on another thread.
The fixed-size registry is a test stand-in. It can fill, and leaking a
context leaves its claim occupied. This is a real cost for recursive
and parallel applications. No recommendation to add another process
registry follows from the experiment.

For an already unique, live, named module, try using the existing
exclusive module borrow directly. See `UniqueBrand` and `BrandGuard`
in [module.rs](../../../../../../crates/llvmkit-ir/src/module.rs).
That route is a design inference. The model tests the harder case
where graph types coincide. A permanent ID from an earlier use of a
reusable name still needs instance evidence.

The scoped `with_entry` route uses a higher-ranked callback and a
distinct `Scoped` marker. It needs no registry. A reborrow via
`with_position` stays at the same fixed position so its result
can be used by the original builder. Both paths use the same
`twice` helper and `int_add`. Both return typed values directly.

The [previous variant](https://github.com/r3bb1t/llvmkit/commit/e304ed51)
used `try_reserve`. This variant uses standard collection growth and
assumes representable capacities. It exercises the [updated return
policy](../../decisions.md#consequence-for-rust-results). It has no
custom folder, revision counter or reverse-use
publication. It does not establish that production writes are total.

## Independent workers

The [worker caller](src/bin/workers.rs) uses the same Rust function
through both entry points. A caller that owns a worker can run its
whole loop with ordinary mutable references.

```rust
fn start<K>(context: &mut WorkerContext<'_, K>) -> Job {
    let mut job = Job::new();
    job.step(context);
    job
}

let mut context = WorkerContext::try_current()?;
let mut a = start(&mut context);
let mut b = WorkerContext::scope(start);
let saved = a.step(&mut context);
```

In the ordinary case the caller explicitly claims a context once
per worker. The [implementation](src/worker.rs) uses a thread-local
bit. The caller writes no macro. Independent threads do not compete
for this bit. A second independent claim on the same thread returns
`Busy`. An inaccessible [thread-local key](https://doc.rust-lang.org/std/thread/struct.LocalKey.html#method.try_with)
returns `Unavailable`. Forgetting the context leaves the thread occupied.
Do not hold the claim across unrelated work on a shared executor.

Simultaneous ordinary builders can share a parent by splitting it.

```rust
let (mut left, mut right) = context.split();
let mut first = a.graph.entry_in(&mut left);
let mut second = b.graph.entry_in(&mut right);
let x = first.admit(saved)?;
let y = second.arg();
let sum = second.int_add(y, y);
// second.int_add(x, y);  // E0308, expected Right, found Left
```

The exclusive parent borrow prevents another split while a child
is still usable. The distinct types separate the children. A further
split retains its parent's identity. The types grow with nesting.
Use ordinary helpers generic in the identity, as in `twice`.

The scoped form uses a [higher-ranked callback](https://doc.rust-lang.org/reference/trait-bounds.html#higher-ranked-trait-bounds)
to introduce a fresh identity. It takes no thread-local slot.
It can nest, return the owned job and lend the context to a scoped
thread. Putting the lifetime directly on `WorkerContext<'id, K>`
lets Rust accept `scope(start)` as written above. This form still
requires the work using that identity to run inside the call.

### What must stay on the worker?

```text
thread A      context → builder → live integer, bound map     stays on A
              job with graph, saved IDs and owned map ─────┐
thread B      its own context → reopen job ◄───────────────┘
```

With the ordinary thread-local claim, keep the context, its builders,
live operands and bound maps neither `Send` nor `Sync`. A function
pointer marker enforces invariance but does not propagate those
restrictions. The live proof also carries `K` through `PhantomData`.
The thread-local marker allocates no `Rc`.

The [driver](check.py) also builds deliberately weaker libraries
in memory. With the claim disabled, separate ordinary borrows
can coincide and the second graph accepts an operand from the first.
With just the function pointer marker, a caller can send the live
operand to another thread. That thread can use safe `Box::leak` to
hold its own context and graph long enough to accept the foreign
operand. The corrected probe rejects that caller with E0277.
The tests also exercise separate claims across a barrier, handing
jobs back to the caller, a nested split and escaping a fresh scope.
See [reproduction](#reproduce).

### Limits of the comparison

An unconstrained factory returning the same Rust type did not
establish uniqueness. The [weak control](weak.rs) also unifies
two calls to a factory returning `impl Fn()` and two evaluations of
the same closure expression. These are counterexamples to specific
designs. They do not prove a macro is necessary.

The [guard trial](../owner-loan-probe/README.md) is still a candidate
if unrelated callers must create independent, infallible contexts
on the same thread without callbacks. It introduces a caller macro
and less direct diagnostics. The ordinary thread-local route keeps
one genuine acquisition failure at the boundary. The scoped route
can avoid both costs when a callback fits.

The experiment leaves the graph's separate numeric ID allocation
intact. It covers a fixed append point. Neither general dominance
nor the [internal storage test](../../decisions.md#internal-acceptance-test)
follows from the worker tests.

## Trying the paired methods

Run the [naming example](src/bin/names.rs) from this directory.

```sh
cargo +stable run --locked --offline --bin names
```

The same helper can take a regular builder or run inside `with_entry`.
The name goes last, including on operations with flags.

```rust
fn emit<K>(block: &mut BlockBuilder<'_, K>) {
    let x = block.arg();
    let a = block.int_add(x, x);
    let b = block.int_add_named(a, x, "sum");
    let c = block.with_position(|w| w.int_mul_named(b, x, "product"));
    let result = block.call_named(TRANSFORM, c, "result");
    block.call(LOG, result);
    // block.call_named(LOG, result, "logged"); // E0308, LOG returns void
}
```

The [paired methods](src/naming.rs) share the same emission path.
The example compares operations, flags and operand positions with
and without names. It saves a typed ID from an ordinary builder,
then admits it in a later scoped visit. Choosing a name needs no
extra check at that boundary.

The example follows these requests through the same graph.

```text
Operation              Requested     Assigned
add                    sum           %sum
add zero               sum           reuses %sum
multiply               sum           %sum1
add with flags         rax\0lo       %rax_lo
call returning i64     rax_lo        %rax_lo2
void call              —             —
unnamed add            —             —
add on a later visit   sum           %sum3
multiply               ""            —
```

The simplification `x + 0 → x` illustrates a folder returning an
operand. It spends no suffix and leaves the operand's name alone.
The model uses `i64`, fixed callees and short local names. It emits
no LLVM IR and makes no prediction about a particular LLVM folder.
See the [naming decision](../../decisions.md#duplicate-names) for
the production limits that the trace leaves open.

## What can survive a visit?

The caller owns a `Values<Reg>` between visits. `Reg` is defined in
the caller. The collection holds typed IDs privately and carries the
owner that minted it. Binding it to a writer checks that owner once.
A missing key still returns `None`. A successful lookup needs no
further owner comparison. Inserting a value obtained from the other
active builder is a type error. An arbitrary ID from a separate map
uses checked `admit` instead.

This relies on a single append-only entry with no alternate paths.
It establishes no general dominance rule. A module match cannot prove
that a definition from a sibling block is available. The private
representation still contains ordinary IDs. It does not settle
[D13](../../decisions.md#internal-acceptance-test) for internal helpers.
Deletion, general folding, shared control flow, general typing, allocator policy,
performance and integration with llvmkit are outside this model.

## Why the context lives outside the writer

The [weak control](weak.rs) puts the exclusive claim inside a writer
whose values borrow only the graph. The caller saves a live value,
drops the writer and opens a different graph using the released name.
Rust accepts the foreign value. This control also demonstrates that
a factory returning `impl Trait` and a repeated closure expression
can produce identical types across calls.

In the stronger version, using the old value after releasing the
context requires the old borrow to remain live. Rust rejects the
release. Independently, the earlier [borrow control](../owner-loan-probe/weak.rs)
shows why plain invariant borrows of different graphs can coincide.

## Reproduce

From this directory, against the production baseline
[f6ec0974](https://github.com/r3bb1t/llvmkit/commit/f6ec0974),
run the following with rustup and Python. Stable was Rust 1.101.0.

```sh
set -e
for v in 1.96.0 stable
do
    cargo +"$v" fmt --all -- --check
    rustfmt +"$v" --check --edition 2024 weak.rs
    cargo +"$v" clippy --locked --offline --all-targets -- -D warnings
    python3 check.py "$v"
done
```

The [driver](check.py) runs the callers and weak control, then pairs
each invalid use with a valid counterpart. Both toolchains produced
E0308 at the mixed add, E0499 for overlapping context use and E0505
for releasing a context while its value was still needed. The nested
scope example failed with E0521 even with a named add. Naming a
void call failed with E0308 on both entry paths. The weak controls
print intentional counterexamples. These checks cover specific
callers. Soundness requires a separate argument.

## Related designs

* [qcell's TLCellOwner](https://docs.rs/qcell/latest/qcell/struct.TLCellOwner.html)
  limits a marker to one owner per thread. The worker experiment
  uses a single bit and splits a parent borrow into distinct types.
* [LLVMContext](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/LLVMContext.h#L63-L69)
  recommends a context per thread. [Mergen](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass.hpp#L1307-L1313)
  holds a context on the lifter. Those contexts own LLVM data.
  The context in this Rust experiment only supplies identity.
* [qcell's TCellOwner](https://docs.rs/qcell/latest/qcell/struct.TCellOwner.html#method.try_new)
  demonstrates a checked claim per marker type.
  [Rust's TypeId documentation](https://doc.rust-lang.org/std/any/struct.TypeId.html#danger-of-improper-variance)
  explains why type variance matters.
* [GhostToken](https://docs.rs/ghost-cell/latest/ghost_cell/ghost_cell/struct.GhostToken.html)
  scopes a fresh identity using a callback.
  [Generativity](https://docs.rs/generativity/latest/generativity/)
  provides the caller macro compared in the [earlier experiment](../owner-loan-probe/README.md).
* [Cranelift's FunctionBuilderContext](https://docs.rs/cranelift-frontend/latest/cranelift_frontend/struct.FunctionBuilderContext.html)
  reuses resources across functions. That is a precedent for the
  calling shape only. The identity rule here is our proposal.
