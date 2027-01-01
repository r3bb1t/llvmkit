# Can the next helper use the result without narrowing?

[Compiling caller](examples/retain.rs) · [Negative controls](controls/retain.json)
· [Private issuer mutation](cast_checks.py)

Yes for the tested consumer. The arithmetic helper receives a known i8
result from an unknown-width source. It also receives an ordinary typed
parameter of that width. Both work in the same loop. The result of a
separate folded operation has the same type. The existing builder is
still fallible. See the example for complete code.

```rust
let low = Exact::trunc(&b, dynamic, m.i8_type())?;
let state = State { low, step: Exact::known(step.id()) };
let constant = b.int_add(258_i64, 1_i64, "constant")?;
let folded = Exact::trunc(&b, constant.as_dyn(), m.i8_type())?;
b.br(tail.id())?;

let b = IrBuilder::at_end(&mut key, tail)?;
let next = repeat(&b, state.low, state.step, 2)?;
let same = next.equal(&b, folded)?;
b.ret(same)?;
```

The full example also rejects a same-width operand from a different
module. rust-analyzer reported Exact<i8> for low, folded and next, and
IntValueId<bool, DynBrand> for same. No universal value, narrowing or
try_into is used anywhere in this caller or its adapter. LLVM 22.1.4
accepted the emitted function. The observed body contains:

```llvm
entry:
  %low = trunc i64 %0 to i8
  br label %tail

tail:
  %add = add i8 %low, %1
  %add1 = add i8 %add, %1
  %same = icmp eq i8 %add1, 3
  ret i1 %same
```

The constants folded. No instruction identity was needed to keep the 3.
The separate [conversion example](examples/casts.rs) instead recovers
a *production* IntValueId<i8> from trunc_dyn through narrowing. The
two experiments establish different things.

## Why the successful wrapper is still insufficient for D13

The adapter stores an IntValueId<IntDyn> and carries W on Exact<W>.
It preserves the producer's fact at the consumer boundary. The current
backend still checks runtime widths when consuming those dynamic IDs
(ir_builder.rs int_binop_outcome and the comparison path). Connecting
the same result directly to an existing IntValueId<i8>-only caller
would still need a conversion. Do not ship this parallel ID hierarchy.

The compiler rejects changing a retained byte into i64, mixing an i64
step with the byte, substituting a dynamic integer for an exact operand
and reading the private payload. But changing the **issuer** to store
the original i64 source after successfully emitting the truncation still
compiles. The first real add rejected this altered program with
OperandTypesDiffer. A check after the false claim came too late.
In contrast, the [typed producer control](controls/casts.json) replaces
a typed i32 result with the i64 source at the same point and fails
at compilation with E0308.

### Production direction for discussion

Use the destination as the result type at the first operation-specific
boundary and keep the same marker through registration. For example:

```text
source integer + destination i8
             ↓ admit missing width relation
      admitted truncation to i8
           ↙              ↘
  folded i8           inserted i8
           ↘              ↙
      same typed result API
```

* A checked admission owns its exact operands and destination. Its
  result type is derived by the sealed opcode contract. No free result
  marker, independent arbitrary slot or public completion proof.
* The lowering operation consumes that admitted operation. Its folder
  path returns a result of the derived type or declines. An independent
  dynamic folder proposal is admitted before it can stand in for the
  result. Its insertion path issues a typed definition from the new
  registered row. Preserve D5's authoritative registration.
* The issuer alone binds a fresh allocation to the admitted row. A
  generic crate-wide function taking a bare slot, tag and caller-chosen
  type would reopen the bug. The remaining primitive needs same-module
  substitution tests and checks on interrupted publication before any
  claim of production assurance.
* A normal helper needs only the operation on the typed operand. Exact,
  Known and the shape trial's Sum are lab names. Preserve existing
  imperative and scoped entry, with neither a second user-facing
  hierarchy nor a special application framework.

For the consumer, a dynamic truncation can genuinely fail when the
source might already be i8 or narrower. Success to i8 should feed an
ordinary byte operation immediately. A source already established
as wider and available discharges those premises. Neither case justifies
another runtime width test purely to recover what the operation promised.
