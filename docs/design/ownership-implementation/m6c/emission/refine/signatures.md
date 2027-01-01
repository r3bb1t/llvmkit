# State the signature at creation

[Full caller](examples/signature.rs) · [Type errors](controls/signature.rs) ·
[Declaration model](src/definitions.rs)

In the earlier lab `d` was really a number used for a fixture's
generated name. `d.typed::<S>()` paired that number with a marker.
It did not inspect an existing LLVM declaration. The spelling risks
suggesting a free change of an existing function's type. Remove it.

```rust
let f = module.add_function::<fn(i64, i64) -> i64>("sum")?;
let mut entry = f.entry(cx);
let (x, y) = entry.params();
let sum = entry.int_add(x, y);
Ok(entry.ret(sum))
```

Here cx is a reusable mutable context reference. An application
owning the context writes `f.entry(&mut cx)`. The function builder
is consumed on opening the sole block. There is no call to reposition
a global builder. Pick between direct and scoped entry only after the
declaration has been admitted.

```rust
let pending = module.declare::<fn(f64) -> f64>("negative")?;
// Other definitions may be emitted here.
let module = module.define(&pending)?.with_entry(|mut entry| {
    let (x,) = entry.params();
    let result = entry.fneg(x);
    entry.ret(result)
});
```

A definition is immediate work on one symbol. A declaration alone
reserves an external symbol, so it may legally remain without a body.
The declaration ID carries its signature, owner and identity. On a
stored ID the remaining questions are whether this module owns it
and whether it already has a body. The caller never restates its type.
A dynamic imported declaration would require actual validation before
narrowing. A runtime choice among known signatures can simply use a
Rust match. The common module type comes back on every success.

The real [add_typed_function_of](../../../../../../crates/llvmkit-ir/src/module.rs)
already projects `FunctionSignature::Ret` and `Params`. Rust-analyzer
resolves it to `add_typed_function`, then `typed_function_type`.
Use that one source of type information. The lab implements a closed
subset with named parameter roles. Returning via a void signature
offers only `ret_void`. Unsupported signatures fail at type admission.
The default linkage here is external. Keep explicit nondefault linkage
and ABI properties local to declarations. A Rust marker alone cannot
prove a real target ABI.

[LLVM Function::Create](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Function.cpp)
takes a function type and a name. [Mergen's symbolic lifter](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Symbolic.hpp)
computes a function type from the state it will pass and supplies it at
creation. Keep that decision in the caller. No lifting convention is
assumed by the module builder.

Run `python3 check.py 1.96.0` and `python3 check.py stable` here.
The driver verifies a module containing a forward declaration later
defined, a remaining external declaration, repeated integer functions,
a floating definition and a void sink. It checks unknown owners,
duplicate names, reserved names and duplicate definitions. The lab
deliberately accepts a restricted spelling of symbols. Its rejection
of non-ASCII names is not a proposed LLVM restriction. On a rejected
consuming call the store is retained and can be reacquired. Reuse
that same durable store rather than discarding work.
