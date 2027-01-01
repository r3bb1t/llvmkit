# When can ret be the last call?

[Index](README.md) · [Rust example](sum.rs) · [Borrow counterexample](borrow.rs)

**D1, D2, D4, D7, D8, D13 and draft D17.** A last terminator can return
the completed object when the writer holds the last outstanding work.
No separate completion method or user-supplied evidence is needed.

```rust
let function = module.add_function::<i64, (i64, i64)>("sum");
let (x, y) = function.params();
let mut entry = function.append_block("entry");
let sum = entry.int_add(x, y);
let module = entry.ret(sum);
```

This is the body of the working trial, with the result bound for further use.
It also works with the return as a tail expression. Each add immediately
appends its operands or returns a folded result. The terminal operation
moves the vector of operations into a definition alongside its real return.
There is one copy of the instruction data. A retained backing store lets
the test inspect abandoned work. The live writer and completed view each
hold exclusive access in turn. The trial's `Archive` is test instrumentation
to keep storage alive across simulated abandonment. Exposing that container
would complicate the public API.

## Why the exact semicolon matters

```rust
let w = borrow_block(&mut module);
if done { w.ret(sum); } else { std::mem::forget(w); }
// Both paths restore access to the same binding and the same Rust type.
```

The parent type contains no evidence about which operation ran. A
destructor can observe ordinary drop but can be skipped in safe Rust.
An early return, a caught unwind and ManuallyDrop are also exercised in
[the control](borrow.rs). In the forgotten case the prefix is still
present and there is no terminator. Returning the original parent as a
definitely complete graph on both paths would be wrong. Requiring
`#[must_use]` or running this inside an unrestricted closure changes
neither fact. [Rust forget contract](https://doc.rust-lang.org/std/mem/fn.forget.html).

There are distinct honest choices.

* Keep the exact statement form for a borrowed builder. On success the
  data is complete immediately. The parent remains a builder whose state
  can vary at runtime. Pretending that a later checked export is infallible
  construction would just move the failure.
* Transfer exclusive access and return the module from the last operation.
  The binding above is the module itself. Forgetting the writer leaves
  no way to call a complete-only method on the old binding. If a caller
  wants recovery, retain the in-progress state with the owner.
* A scoped helper can require the same returned object. Merely reaching
  the end of a closure returning unit cannot mean success. Let callers
  return an application error explicitly when abandoning a scope.

## A runtime number of functions

The [smaller counterexample](loans.rs) tries to use the lifetime of
`&mut Module` as the function's lifetime. Reborrow from the original
place and rustc rejects the stale use with E0499. Return the very same
mutable reference from the first function, start the next through that
reference, and the stale local compiles. The independent source number
detects the mismatch. An invariant marker cannot make an already shared
lifetime fresh.

The [revised trial](sum.rs) has another way to start a function. Give it
an independent scope, consume the current module, and have `ret` return
the original module type. The temporary identity belongs only to this
function. Its local operands cannot escape. This keeps the type the
same across iterations. No counter or allocation for the brand itself.

```rust
generativity::make_guard!(fresh);
batch = body(batch.fresh(fresh).add_function::<i64, (i64, i64)>("f"));
batch = batch.define("g", |f| body(f));
```

The direct experiment pays for a new guard per dynamic definition.
The callback opens the scope internally. Passing the generic function
item `body` directly in this example fails on both compilers. The small
closure lets Rust instantiate the helper at the fresh lifetime. Keep
this diagnostic cost visible. An inference-friendly production API
would put fresh entry at the function boundary. Existing saved IDs that
have to escape would retain static role and type with checked lookup.
This model keeps the local operands within the current definition.

## Evidence and limits

From this directory at LLVMKit source `e9b0f0af`, run `python3 trial.py sum`
and `python3 trial.py sum stable`. Rust 1.96.0 and 1.101.0 reject 10 sum controls
per compiler, including two uses of a consumed writer, a wrong return,
a different construction, a prior function, premature complete access
and escaping a scope. The driver checks 68 real additions across 4 texts,
including a saved value in a map used in a subsequent closure. Folding
`x + 0` adds no instruction. LLVMKit parses and verifies the emitted texts.
The borrow control tests 5 exits and checks the exact unwind payload.
The additional loan probe checks both borrow outcomes. The final text contains
64 functions from 32 iterations alternating both forms. These scripts
run outside the workspace packages.

The ordinary path uses the previous trial's locked generativity guard
once per module. That dependency uses unsafe internally. Trial sources
forbid unsafe. The scoped path uses a higher-ranked closure. The function
marker grows with the number of statically chained functions. A runtime
loop cannot assign `Next<F>` to `F`. The fresh-function route above
avoids that growth. The implementation still stores raw local operands internally,
so it is insufficient for D13. The test grammar assumes fresh legal names,
a fixed signature, one entry per function, and offers only a small subset
of folding. The suffix on the second function is fixture-specific.
The allocation model assumes representable collections. `reserve` happens
before moving the active prefix. This is not a capacity policy.

## Correspondence to LLVM and today's implementation

[22.1.4 positioning](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h#L207-L210)
selects the end. [CreateAdd](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h#L1403-L1411)
asks the folder before insertion. [CreateRet](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h#L1172-L1176)
inserts a terminator. The [verifier](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp#L3377-L3417)
requires termination and consistent predecessors. On the main revision
resolved for this investigation compare [positioning](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/include/llvm/IR/IRBuilder.h#L197),
[return](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/include/llvm/IR/IRBuilder.h#L1194),
[add](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/include/llvm/IR/IRBuilder.h#L1424) and
[the missing terminator check](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/lib/IR/Verifier.cpp#L251-L261).

Rust-analyzer at `e9b0f0af` resolves these from the repository root.

```sh
ra def crates/llvmkit-ir/src/function.rs 1181 21
ra def crates/llvmkit-ir/src/ir_builder.rs 1156 41
ra def crates/llvmkit-ir/src/ir_builder.rs 2346 16
ra def crates/llvmkit-ir/src/ir_builder.rs 12830 18
ra def crates/llvmkit-ir/src/ir_builder.rs 12833 27
ra def crates/llvmkit-ir/src/ir_builder.rs 12644 16
ra def crates/llvmkit-ir/src/ir_builder.rs 12247 16
```

The [current ret](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L12826)
already takes self. It admits the return, appends through publication,
then retags the block. A static return type discharges one check.
Admission of external values and interruption of a writer require their
own arguments. The trial removes those routes from its small grammar.
