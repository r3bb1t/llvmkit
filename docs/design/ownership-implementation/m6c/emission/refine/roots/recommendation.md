# Independent owners, ordinary instruction construction

**Remove the thread claim. Own a module normally and bind a fresh
identity only for the code that needs to manipulate its live operands.**
The application does not need a public context parameter. Keep the
approved emitter, field paths, exact arithmetic, helper reborrows and
consuming terminators.

[Complete examples](examples) · [Compiler and LLVM evidence](README.md#verification)
· [Editor findings](editor.md) · [Previous instruction design](../recommendation.md)

## What I would give callers

### Ordinary Rust, one lexical binding

```rust
let mut owner = Module::new();
bind_module!(module = &mut owner);

let mut entry = module.add_function::<fn(i64, i64) -> i64>("sum")?.entry();
let (x, y) = entry.params();
let sum = entry.int_add(x, y);
entry.ret(sum);
```

Bind once, outside the function loop. A library can do the same while
the caller's block is still open. Forgetting a binding reserves nothing
on the thread. Losing an unfinished writer still leaves work in its own
module. [Compiling lexical caller](examples/lexical.rs).

The binding creates a temporary view, not another copy of the module.
`ret` consumes the block and commits to its original storage. It can
return the existing parent authority. An ordinary caller may let that
loan end and continue through the original view. Never hand back a
mutable reference to the **identity source**. Doing so can let a stale
value enter the next function, as the
[alias counterexample](../../../validity/construction/loans.rs) shows.

### Same imperative body with no macro

```rust
let mut owner = Module::new();
owner.scope(|mut module| {
    for name in ["sum", "another"] {
        build(&mut module, name)?;
    }
    Ok::<_, Error>(())
})?;
```

```rust
type Sum = fn(i64, i64) -> i64;

fn build<R>(m: &mut Bound<'_, R>, name: &str) -> Result<(), Error> {
    let mut b = m.add_function::<Sum>(name)?.entry();
    let (x, y) = b.params();
    let v = b.int_add(x, y);
    let result = twice(b.emitter(), v);
    b.ret(result);
    Ok(())
}

fn twice<P>(mut out: Emitter<'_, P>, v: Int<P>) -> Int<P> {
    out.int_add(v, v)
}
```

[Compiling module scope](examples/outer.rs). The lexical macro and the
callback produce the same view with different private root markers.
The `build` helper works for either. `twice` does not know how the owner
was opened. There is no extra callback per function or instruction.

### A stored session returning from a library

```rust
struct Session {
    function: OwnedFunction<fn(i64, i64) -> i64>,
    current: Option<Id<i64>>,
    visits: usize,
}
```

[Full session and queue](examples/movable.rs). This state has no
builder lifetime. A step can hide the temporary binder inside the
library. The caller uses ordinary `session.step(n)?`. Its only
modeled refusal here is an externally stored ID belonging elsewhere.

```rust
let id = self.function.visit(|entry| {
    let (x, step) = entry.params();
    let old = match &self.current {
        None => x,
        Some(id) => entry.admit(id)?,
    };
    let value = update(entry.emitter(), old, step, n);
    Ok(entry.id(value))
})?;
self.current = Some(id);
```

For a borrowed function, use the same `visit` on the existing
`FunctionBuilder`. The final owning visit uses `with_entry` or
`try_with_entry` and a consuming terminator. See [the caller that
reopens a saved prefix](examples/reopen.rs). The movable trial owns
one open body. It demonstrates the ownership contract. It does not
establish a need for a second public function-builder hierarchy.

## Comparison

| Choice | What worked | Smallest cost |
| --- | --- | --- |
| Fully ordinary independent session | Ordinary factory, storage in a Vec, moves and nested libraries. Fully ordinary methods taking typed IDs are possible. | Same-type independent borrowers do not produce statically different operands by themselves. Check external IDs at use or introduce a local binder. |
| Outer generative scope | [One driver](examples/driver.rs) can operate on many modules. [Module scope](examples/outer.rs) hides the anchor. | The driver form passes an explicit root and splits it for simultaneous writers. The module form scopes each independent owner. |
| Lexical identity | [One binding](lexical.md) allows ordinary definitions and simultaneous builders with no public context. | The **view** remains lexical. Return or store the owner. The guard dependency is optional. Some errors point at the binding. |
| Internal short scopes | [Temporary visits](visits.md) support repeated scheduling and re-entry from normal stored application state. | Only persistent data leaves each visit. Use an owning visit for termination. |
| Dynamic owner admission plus local evidence | [The peer library](boundary.md) checks supplied IDs once per visit, then repeatedly calls the same direct arithmetic helper. | Supplying independent IDs anew on every operation inherently reopens the owner question. Keep the admitted point for work that belongs together. |

**Recommendation.** Make `Module::scope` and the lexical binding
first-class ways to get the same ordinary writer. Keep the unbound
owner's scoped entry and visit methods. Leave the explicit driver
context out of the default surface. The caller never needs
`Context::try_current`, a worker limit, a global registry, a raw guard
or a construction job. The macro is optional. It earns its place only
for code that wants a caller-side lexical region without a callback.

## Why the extra boundary is real

```text
owner A ── check ID A ──► available A ───┐
                                         ├─ same Rust type if the only
owner B ── check ID B ──► available B ───┘  marker is a borrow lifetime
```

[The minimal weak program](independent.rs) successfully checks
separate owners, then passes an accepted value to a different pinned
writer. Both rustc versions compile it. Invariance prevents shortening
a lifetime. It does not prevent two distinct borrowers from receiving
the same lifetime in the first place. Pinning prevents relocation.
It does not give an allocation its own Rust type. Repeated opaque
factory returns and closure expression sites also coincide in the
[previous executable controls](../weak.rs).

For an operation accepting a freely passed value solely by static
type, equal input types are interchangeable to rustc. With distinct,
independently constructed runtime owners of the same type, a safe
API needs a source of static distinction, an admission check where
unrelated inputs meet, or a representation that makes crossing
impossible. These experiments establish the tradeoff for this
ordinary value-passing interface. They do not prove a language-wide
impossibility or the necessity of one particular macro.

## What survives a loan?

```text
owned module       B + particular owner identity + graph
    │
    ├─ stored ID   owner + local origin when needed + exact shape + identity
    ├─ saved fact  immutable relation tied to those exact identities
    │
    └─ fresh view  unique root + exclusive current point
         ├─ emitter loan 1 ──► value available here
         └─ emitter loan 2 ◄── reuse directly
```

- **Short reborrow.** A helper cannot reposition the writer. The point
  stays the same. Reuse a local operand directly.
- **New visit.** Reacquire mutation authority. A typed function owner
  already knows the signature. For supplied persistent IDs validate
  the actual owner and availability at the destination. Different
  static module brands are a type error. Equal brands still need the
  retained allocation identity. Only owner constants in the fixture
  can cross function boundaries. [Full contract](boundary.md).
- **Immutable relations.** An exact width lifetime cannot escape. The
  equality of a particular pair can survive. The [i137 trial](relation.md)
  checks equality once, stores both identities and their shared width,
  moves the owner and rebuilds fresh local evidence in two later visits.
  It checks origin each time and never repeats the width comparison.
  A changed pair requires a new proof.
- **Lost handle.** No destructor releases a global claim. The original
  module still distinguishes its incomplete prefix from a completed
  body. A failed admission never authorizes recovery from an interrupted
  low-level publication.

## Limits and next step

The lexical spelling uses an existing generativity library internally.
The macro-free configuration builds without it. rust-analyzer displays
the point marker when inspecting the full block. It may suggest `ret`
on a borrowed visit even though rustc refuses to move the block there.
A lexical mix can generate E0716 at the macro invocation.

These are single-body, append-only research fixtures. The emission
methods' production effects remain subject to the [earlier audit](../effects.md).
No broader availability, panic-freedom, concurrency or production
verification claim follows. The exact spellings of the lexical helper,
owned state and saved pair remain experimental.

The root question can be decided independently of those spellings.
I recommend rejecting mandatory TLS and accepting a fresh borrowed
view as the common source of local authority. If approved for later
implementation, first preserve the brand and counterexample controls,
then integrate view creation with the existing emitter, and only then
carry persistent evidence through real owner admission. Production
work and M7 remain paused.
