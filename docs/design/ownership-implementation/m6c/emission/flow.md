# Calls and control flow at the point of emission

[Caller](lab/examples/flow.rs) · [Restricted model](lab/src/construction/flow.rs) ·
[Rejected substitutions](controls/flow.rs)

```text
                   switch or conditional
                    /              \
                 left             right
           binary(x,y)             y * 2
                    \              /
                   input = phi i64
                     input + 4
                 musttail call + ret
```

The caller emits the left edge, builds the join, terminates it, then
supplies the right edge. The join already uses its stable input before
that edge arrives. At runtime a transfer from the left supplies the call's
result. A transfer from the right supplies the multiplication's result.
Each branch stores its own outgoing value. The textual PHI is a projection
of those edges. The printer supplies no missing values.

```rust
f.with_block(left, |mut a| {
    let (x, y, _) = a.params();
    let sum = a.call(callee, (x, y));
    a.br(join, sum);
})
```

The example handles failure to open a block at the lookup. A typed
destination has one i64 parameter. An incompatible argument is rejected
by Rust. Each position can project the function parameters again. A local
result from another block requires separate evidence. The new destination
becomes usable on the first incoming edge. A subsequent predecessor
cannot reopen its ordinary body. A partial graph remains in owner storage
after abandonment. The owner's `completed` query is a real runtime
observation for an explicit, arbitrary order. It does no repair.

A whole switch has a runtime case uniqueness check. The rejected attempt
returns its exact open writer, so the example retries with a corrected
table. Distinct keys can choose the same arm. Default and cases remain
separate successor occurrences. Compare the [earlier growing switch](../validity/construction/discover.md)
for an input stream where the whole table is unavailable and a repeated
destination itself needs a PHI. The collection of cases in this probe
runs before the terminal write. An unwinding iterator cannot finish it.

## Callees

The lab uses LLVMKit's `FunctionSignature` for actual Rust function types.
A fixed direct binary call receives the exact tuple and produces an i64.
The tail target has the current function's full signature and default
convention. The trial consumes the block and stores the call and matched
return as one fixed suffix. No later ordinary emission is possible. A
general implementation must also account for uses, both instruction
identities, ABI attributes, convention, variadic rules and the supported
revision. See [release and main](../validity/construction/predicates.md).

Rust-analyzer follows [IrBuilder::varargs_call](../../../../../crates/llvmkit-ir/src/ir_builder.rs)
to `PreparedCall::call` and `publish_instruction`. Examine its fixed
arguments and the additional sequence separately. The model's direct
target set has only one symbol per signature and role. The role's
origin is invariant. Production still needs the exact callable ID even
when multiple functions share an identical Rust signature. The language
of a call expression cannot prove the semantics of the called program.

## Reproduction and limits

Run `python3 run.py 1.96.0` and `python3 run.py stable` against production
source `038fed9e`. Both branch forms have their serialized PHI inputs
checked and enter the independent reader. This model fixes the available
positions in advance, but admits runtime visit order and switch cases.
The role-specific receiver constrains methods. This is useful when the
application already knows the region's shape. Requiring clients to assign
roles to arbitrary discovered blocks would violate the usability goal.
The [discovery caller](../validity/construction/discover.rs) is the
complementary test of a graph whose size is unknown. The lab's single
explicit PHI relationship is no general SSA algorithm.
