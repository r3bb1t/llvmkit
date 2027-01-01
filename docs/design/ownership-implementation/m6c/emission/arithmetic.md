# Shape inference in ordinary expressions

[External consumer](lab/examples/arithmetic.rs) · [Signature model](lab/src/operands.rs) ·
[Controls](controls/arithmetic.rs)

```rust
let a = entry.int_add(x, y);
let b = entry.int_mul(a, 2i64);
let c = entry.int_add(a, b);
```

The consumer also passes `a` through an ordinary helper and uses the
result in a later closure. Nothing in the result borrows the particular
`&mut` call. `Value<'f, T>` uses the opening of this block for availability
and an invariant exact Rust shape. A sealed literal operand is permitted
when its Rust type already specifies the exact shape. Keep the operation
signedness explicit. No numeric widening, broadcasting or pointer
interpretation by inference.

The first trial's open `Into` allowed arbitrary conversion code in the
emission path. Replace it with the sealed relation in the current trial.
For a downstream `Pretend` operand the compiler now refuses the attempted
implementation. Do not let conversion hooks run inside publication.

## A useful simplification

The first generic minimum needed an extra `where T::Mask: Condition<T>`
to use its own comparison. Putting that invariant on the shape's mask
projection made this work on Rust 1.96 and current stable.

```rust
fn choose<'f, C, T: Integer>(
    block: &mut Block<'f, C>, x: Value<'f, T>, y: Value<'f, T>
) -> Value<'f, T> {
    let c = block.icmp(IntPredicate::Slt, x, y);
    block.select(c, x, y)
}
```

A scalar test can select whole vectors, while a lane mask must match
the exact count and scalability. A zero shuffle mask can change the
count. The trial deliberately uses a poison seed, inserts a real value
in lane zero, then broadcasts only that lane. No implicit filler value.

## What was established

Run `python3 run.py 1.96.0` and `python3 run.py stable` against production
source `038fed9e`. The external arithmetic example compares direct and
scoped output byte for byte and the separate reader parses and verifies
it. It uses LLVMKit's `StaticIntWidth`, `StaticFloatKind`, `Width`, `Len`,
`ScalableLen`, `VecLen` and both predicate enums. A real i137 value is
formed through `zext`, added and truncated. Only the implemented subset
of shapes is admitted. A primitive literal for i137 is rejected.

The compiler rejects mixing i32 and i64, incompatible count kinds,
a wrong mask, predicate, operation category, shuffle scale and an
inapplicable flag. Invalid static width or extension direction gives
E0080 at monomorphization. Run a build, since a check-only or IDE pass
may miss those errors. The assertion is a compile-time guard. No
runtime branch implements it. Prefer LLVMKit's existing `WiderThan`
where available and keep explicit checks for runtime dimensions.

The trial's `int_add_with` returns an inserted add or a reused value.
The literal case folds 40 plus 2 and consumes no name or instruction.
A separate nonconstant sum receives signed no-wrap. Ordinary addition
extracts the value from the same path. See
[LLVM 22.1.4 IRBuilder::CreateAdd](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h)
and [ConstantFolder::FoldNoWrapBinOp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/ConstantFolder.h).
The model implements only selected i64 folds and assigns fixture names
using a static string and a position. It does not model LLVM's full
folder, symbol uniqueness or flagged constant semantics.

The generic lowering helper in this trace still accepts a result marker
and a string. It is unsuitable for D13 in production. Require a sealed,
typed opcode record with a derived result before encoding. In particular
a text serializer cannot be the source of truth for the production graph.
