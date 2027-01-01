# One loop for two sources of exact type information

[Complete caller](examples/width.rs) · [Refusals](controls/width.rs) ·
[Admission](src/math/width.rs)

```rust
fn sequence<P,T: Integer>(
    ops: &mut impl IntegerOps<P>, mut x: Value<P,T>, y: Value<P,T>, n: usize,
) -> Value<P,T> {
    for _ in 0..n {
        let sum = ops.int_add(x, y);
        x = ops.int_mul(sum, y);
    }
    x
}

let initial = sequence(&mut entry, x, y, n);    // i64
let wide = entry.zext_to(initial, bits)?;
let other = entry.zext_to(y, bits)?;
let (mut e, left, right) = entry.match_width(wide, other)?;
let product = sequence(&mut e, left, right, n);
let result = e.low_word(product);              // explicit truncation
let m = entry.ret(result);
```

Here `?` describes a fallible caller. The executable checks successful
inputs and exercises failed admissions explicitly. The other form is
`entry.with_same_width(wide, other, |mut e, a, b| { ... })`. It calls
the same admission. The callback cannot export the bound type.

| What rust-analyzer shows in the consumer | What the program knows |
| --- | --- |
| `Value<Point<'_, Local>, Runtime>` | One integer with a stored width. Two such values could be i97 and i137. |
| `Value<Point<'_, Local>, ExactWidth<'_>>` | Both inputs and the loop result have the same exact width in this binding. |
| `Value<Point<'_, Local>, i64>` | The explicit low-word operation returns an ordinary value available after the reborrow. |

The binding is invariant. Only the unique block at point P can start
one. A narrow reborrow cannot create another binding. A later match
at that point requires a new mutable borrow of the original block.
Retaining a usable old exact operand across it causes E0499, including
when the two matching operations independently succeeded. The width
alone is insufficient. The proof depends on point uniqueness and
having no second issuer for P. Never expose a second constructor,
a parent reborrow through the emitter or an unchecked ID conversion.
Independent blocks can have overlapping lifetimes because P differs.

This removes an additional guard from the previous [width trial](../width.md).
There is still a cost in expressiveness. Only one such binding per
point can be used at once. For two independent relationships needed
simultaneously, use separate generative binders or admit the entire
related set together. A saved ID may carry the actual width across
visits. It cannot carry a local match or availability merely by
retaining that number. Keep immutable schema facts separately.

The prototype restricts both sources of Runtime to legal zero extensions
from i64. That is why truncating an exact wide value to i64 is direct
here. A general exact width alone cannot justify this narrowing. Keep
the range evidence or check the direction first. Equality also grants
no implicit literal widening. The fixture prints wide arithmetic on
SSA inputs and tests constant folding separately for i64. Generalizing
to vectors requires matching lane shape, scalable kind and element type.
Integer width alone never establishes vector equality.

Run `python3 check.py 1.96.0` and `python3 check.py stable`. Both run
`width` with (iterations, width) of (3,137), (0,65) and (6,97), compare
ordinary and scoped IR, check emitted operations and use the independent
LLVM oracle. The deliberate third extension makes a mismatch with no
partial instruction from the failed match. Passing broad values directly
reports E0277, “expected an exact integer shape, found `Runtime`”.
Allowing an exact value to escape the callback reports E0521.
