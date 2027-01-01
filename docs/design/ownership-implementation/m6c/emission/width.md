# Reuse a runtime equality check

[Consumer](lab/examples/width.rs) · [Negative programs](controls/width.rs) ·
[Production admission](../../../../../crates/llvmkit-ir/src/ir_builder/position.rs)

The caller can keep a single algorithm for static shapes and a matched
pair of runtime widths.

```rust
fn combine<'f, C, T: Arithmetic>(
    e: &mut Block<'f, C>, x: Value<'f, T>, y: Value<'f, T>
) -> Value<'f, T> {
    let a = e.int_add(x, y);
    e.int_mul(a, x)
}
```

For static i64 call it directly. For widths discovered separately, the
only place equality can first be established is where both widths are
available. See the actual `admit_integer_pair` and
[earlier availability trial](../validity/availability.md). This experiment
takes the next step and uses the same addition and multiplication bodies.

```rust
let a = entry.zext_to(x, input_bits)?;
let b = entry.zext_to(y, output_bits)?;
make_guard!(relation);
let (i, j) = entry.match_width(a, b, relation)?;
let sum = combine(&mut entry, i, j);
let low = entry.low_word(sum);

// Alternative with a local binder
let low = entry.with_same_width(a, b, |e, i, j| {
    let sum = combine(e, i, j);
    e.low_word(sum)
})?;
```

The excerpt assumes an error-returning caller and an already open
block. The executable uses fixture assertions. Bad extension direction
or size is checked before writing. Unequal widths reject entry to the
callback. Addition and multiplication do no width comparison between
operands. The two calls produce another value with exactly the same
width identity. Both operands also carry the current block identity.
A shape check cannot import a foreign operand.

## What persists

Static shapes use unit facts. A runtime integer carries its actual bit
count. A checked pair additionally carries an invariant, fresh lifetime
in its type. Save the original `Id<Runtime>` in application state.
Reopening the same append-only body restores the bit count after the
owner check. The proof that two independent values matched belongs to
its binder. A persistent typed pair could retain that relation as an
aggregate with private construction if there is demand. The example
instead matches independently stored IDs anew. A value of the checked
shape cannot escape alone through the callback. Extracting a static
low word works here because this fixture admits only extensions of i64.
A general conversion would require its own width relation.

The negative programs also reject values from different comparisons
even if the numeric widths happen to match. A shared Rust marker for
every runtime width would let a mismatched pair through. Generalize
the relation to element, count, scalability and other dimensions only
as demanded by each opcode. Avoid a weaker general arithmetic fallback.

## Repeat

With production source `038fed9e`, run `python3 run.py 1.96.0` and
`python3 run.py stable` here. To vary input use
`cargo +1.96.0 run --locked --manifest-path lab/Cargo.toml --example width -- 97`.
The model's accepted widths are the legal extensions in LLVMKit's
integer range. The serializer is a fixture. It establishes neither
total publication nor general folding of arbitrary-width constants.
