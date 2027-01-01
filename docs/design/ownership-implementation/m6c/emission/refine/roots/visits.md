# Owned state, temporary writers

[Movable sessions](examples/movable.rs) · [Visits to an existing function](examples/reopen.rs)
· [Negative cases](controls/visits.rs)

A factory returns a normal owner. No thread claim, lexical root, callback
or lifetime is needed to construct, store, move or interleave it.

```rust
struct Session {
    function: OwnedFunction<fn(i64, i64) -> i64>,
    current: Option<Id<i64>>,
    visits: usize,
}
```

A visit borrows the retained function. That function already has an
admitted signature, so visiting it involves no lookup by name, type
check, owner comparison or second declaration.

```rust
fn step(&mut self, n: usize) -> Result<(), Admission> {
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
    self.visits += 1;
    Ok(())
}
```

`update` is an ordinary generic Rust function. It repeatedly adds and
multiplies without owner comparisons. The caller may release its
emitter, call a dependency with its own session and use live local
values again in the same visit. A later visit may be scheduled after
moving the whole session through a collection. It gets fresh local
evidence. The saved ID still has its owner, defining function, exact
scalar type and stable value identity. The owner check matters because
a client could have exchanged fields of two sessions.

This is not a new requirement to own a single-function module. The
`OwnedFunction` trial is the smallest owned state machine exercising a
single open body. Ordinary `module.add_function::<S>(name)?` returns
the existing borrowed function builder. It also supports `visit` with
the same implementation. The borrowed function cannot be stored
self-referentially alongside its module. Choose an owning state or store
the owner and a checked persistent reference to open work there.

## End of a visit

A borrowed visit gives `&mut Block` to the callback. This permits
ordinary instruction helpers. Moving the block out for a return
instruction fails with E0507. To terminate, take an owning entry using
the ordinary bound API or use `with_entry` or `try_with_entry`.
This keeps the consuming terminator. No suspend method, completion job
or finish step is required.

The consuming owned trial returns the module on success. On callback
failure its experimental pair also returns the owner, boxed on the error
path. It cannot blindly promise an open body. An error can occur
**after** a successful return. The borrowed API leaves the original
owner with the caller either way. [The control](examples/reopen.rs)
covers a rejected import after an add, explicit continuation of that
prefix, and an error after a return. None of these failures injects
an interruption inside an instruction. The prior publication barrier
is unchanged.

## How much syntax can be hidden?

The application never sees Context here. A plain factory and
lifetime-independent sessions coexist with a fresh point, provided the
body runs underneath a binder. The callback can be entirely inside a
library's `step` method. Arbitrary user instructions still need an
appropriate receiver. If returning local values into the caller's
straight-line code is essential, bind once outside those calls with
the [outer view](outer.md) or [lexical view](lexical.md).

Run `python3 check.py 1.96.0` and `python3 check.py stable`. The valid
caller moves independent sessions of the same type, resumes repeatedly,
nests another library and abandons a child. The controls attempt to
export a value or emitter, export through an error, reuse a prior
visit, borrow the same owner recursively, cross two nested visits,
terminate through a loan and mix nominal brands. The executable checks
equal-name foreign identity at runtime. The oracle verifies the
resulting modules.
