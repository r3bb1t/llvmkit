# A lexical root for ordinary callers

[Caller](examples/lexical.rs) · [Controls](controls/lexical.rs) ·
[Public macro](src/lib.rs) · [Trusted binding](../src/definitions/root.rs)

```rust
let mut owned = Module::new();
bind_module!(module = &mut owned);

for name in ["sum", "again"] {
    repeat(&mut module, name)?;
}
let mut entry = module.add_function::<Pair>("last")?.entry();
let (x, y) = entry.params();
let z = entry.int_mul(x, y);
entry.ret(z);
```

No application context, operation macro or per-function guard. This is
the same Bound as the outer-scope example with an invariant lexical
root. Helpers are ordinary Rust functions. A dependency creates and
returns a new owned module while its caller still holds two borrowed
roots. The module can move after the borrow ends. A borrowed root cannot
escape its defining region.

The expansion uses [generativity 1.2.1](https://docs.rs/generativity/1.2.1/generativity/macro.make_guard.html)
once, privately to the caller's spelling. This existing dependency uses
unsafe internals and precise local drop timing to create the proof.
The consumer examples forbid unsafe code. The expansion needs a
public but documentation-hidden path across crate boundaries. The
binding function requires a real, consumed Guard and never accepts an
arbitrary anchor or marker. Macro hygiene alone would be insufficient.
The scoped and lexical root types are explicitly distinct. Neither
can be repurposed as the other.

The cost is lexical extent. An application cannot return a live binding
or place it in a lifetime-independent job. Keep the owner and typed IDs
there. Bind again when ordinary emission is needed. Forgetting the
binding consumes no slot. An unfinished function still belongs to the
module on which it started.

Run `python3 check.py 1.96.0` and `python3 check.py stable`. Direct
mixing of two lexical roots, carrying a value through repeated visits
to the same expansion site, and returning the root from a function
produce E0716. The error may point to the macro expansion and say
“temporary value dropped while borrowed”. That is less informative
than the ordinary overlapping-borrow error E0499 on a stale function.
Mixing a scoped and lexical point is E0308. Omitting the genuine
guard at the hidden binding path fails too.

This proves one working lexical spelling. It does not establish
that every Rust design needs a macro. The scoped forms establish the
opposite for callers that can accommodate a binder.
