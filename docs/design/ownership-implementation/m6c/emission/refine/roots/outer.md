# One scope, many ordinary definitions

[External caller](examples/outer.rs) · [Controls](controls/outer.rs) ·
[Binding](../src/definitions/root.rs)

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
fn build<R>(m: &mut Bound<'_, R>, name: &str) -> Result<(), Error> {
    let mut b = m.add_function::<Sum>(name)?.entry();
    let (x, y) = b.params();
    let v = b.int_add(x, y);
    let result = twice(b.emitter(), v);
    b.ret(result);
    Ok(())
}
```

There is no separate context argument. The fresh root lives on an
exclusive module view. A helper borrowing that view can say
`&mut Bound<'_, impl Sized>` if it does not need to relate the root to
another argument. Instruction helpers need only P as before.

The module owner exists before and after the callback. It can be
returned by a library, moved or held in a collection. The root type R
is invariant in a fresh higher-ranked lifetime. Each definition takes
an exclusive borrow of the **original view**. Its point includes this
loan, R and the module brand B. Neither the definition nor the block
can manufacture a second borrow of that same view. The consuming
return commits to the same storage and returns the earlier module
authority. Ordinary callers can end that loan immediately and use
the original view. They do not get a mutable reference to the view
through the terminator. Returning that reference would recreate the
[previous counterexample](../../../validity/construction/loans.rs).

This is a generative scope **per independently bound owner**, outside
the loop. [Scoping an entire driver](examples/driver.rs) gives it the fresh
anchor used for successive independent owners. That spelling needs
an explicit `&mut cx` and a split for two simultaneously open writers.
Neither path needs a thread claim. For simultaneous
owners, give them distinct roots. A scoped value cannot be stored in
an independent application field. A saved scalar ID can.

The root lab depends on the pre-existing emission fixture with its
legacy TLS feature disabled. The fixture's ordinary TLS experiment
remains available in its original workspace for regression. Its
signature, declaration, point, block and ID types now preserve the
real `llvmkit_ir::ModuleBrand` as an invariant parameter defaulting to
`DynBrand`. A repeated brand still needs the distinct retained owner
identity. Constructors here never depend on a name registry.

Run `python3 check.py 1.96.0` and `python3 check.py stable` here
after [setting the oracle](../oracle.md). The runner inspects Cargo
features, builds external examples and verifies each module with
LLVM 22.1.4. Rust rejects overlapping loans, moving the borrowed view,
cross-root use, stale locals and escape of the bound view. An
independently created library module works while the caller still
holds a live operand.
