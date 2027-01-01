# How little does a helper need?

[Compiling caller](examples/helpers.rs) · [Refusals](controls/helpers.rs) ·
[Operation implementation](src/math.rs)

```rust
fn concrete<P>(mut e: Emitter<'_, P>, x: Int<P>, y: Int<P>) -> Int<P> {
    let intermediate = e.int_add(x, y);
    e.int_mul(intermediate, 2i64)
}

fn arithmetic<P>(e: &mut impl IntegerOps<P>, x: Int<P>, y: Int<P>) -> Int<P> {
    let a = e.int_add(x, y);
    e.int_mul(a, 2i64)
}

let a = concrete(entry.emitter(), x, y);
let b = arithmetic(&mut entry, a, x);
let c = entry.int_add(a, b);
```

The point `P` relates both inputs, the writer and the output. The
reborrow in `Emitter<'_, P>` ends at the call. The result has no
dependency on that reborrow. The caller can keep a value and use the
writer again. Neither signature mentions the function return type,
module lifetime or surrounding continuation.

Prefer the concrete view for ordinary multi-operation helpers. It can
issue other permitted nonterminating operations at this point. Hand
out only the operations valid in the current phase. Do not put a
rewind, terminator, parent accessor or unrestricted positioning method
on the view. A second overlapping reborrow fails with E0499.

Use a small sealed trait where the narrower promise matters. In generic
code even obtaining the full emitter fails with E0599. The private
supertrait has **no** methods. A hidden supertrait method returning a
writer would undermine that restriction. An existing writer and its
short reborrow both implement this trait by static forwarding. There
is one insertion and folding path. No trait object, conversion of
values, or trait per arbitrary combination of instructions is needed.
An application can put its own backend interface above this layer.
The sealed trait is an authority boundary within this backend.

## What the caller sees

Run `python3 editor_probe.py` here with a working rust-analyzer and
rust-src, using a separate `CARGO_TARGET_DIR` if needed. The client
opens external example files and requests completion and hover via
LSP. It checks inclusion and exclusion of operations at the call site.

With rust-analyzer 1.96.0 the concrete helper offered `int_add`,
`int_mul`, `literal`, `fneg`. The generic receiver offered just the
integer pair among these. Neither offered `params` or `ret`. For
`entry`, rust-analyzer distinguished `ret_void` from `ret`. Hover on
the call to `arithmetic` displayed the signature above with
`P = Point<'_, Local>`. Hover on the returned binding expanded the
alias to `Value<Point<'_, Local>, i64>`. Hover on a block itself still
shows the signature and origin. Those details are absent from ordinary
helper declarations. Completion is receiver-based, so a concrete
emitter can suggest an operation before its operand types are known.
A wrong literal is rejected at the operand bound.

The example compares ordinary and scoped IR. Constant-only expressions
fold to 42 and 168 and do not create add or multiply rows. This tests
wrapping i64 arithmetic only. The restrictions and success paths are
also checked by `python3 check.py 1.96.0`.
