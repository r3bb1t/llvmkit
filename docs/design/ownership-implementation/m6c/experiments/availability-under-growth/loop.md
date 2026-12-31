# What survives a trip around a loop?

[Working recommendation](../../decisions.md#using-a-value-while-a-block-is-open) ·
[Future paths](README.md#a-sufficient-rule-for-a-stable-use)

```text
              entry
             /     \
      init           other
      base = 10      return 99
         |
         v
      header ◄─────────────┐
      current == 10?       │
         |       └── yes ─► body sends 11
         no
         v
       done    base is 10, current is 11
```

`base` is a specific result. `current` is the input selected when control
enters the header. The first visit gets `base`. The next visit gets the
body's result. The builder has to preserve both identities. Choosing
which one to return is part of defining the program.

Once `other` returns and the branch out of entry is fixed, the remaining
reachable work in this example is downstream of `init`. Leaving the loop
open to another iteration cannot introduce a route around `init`. Before
that return, `other` could still enter the header directly. Even closing
the inputs of `done` would leave that possibility open.

## What Mergen actually does

Source review of [Mergen at 19980570](https://github.com/NaC-L/Mergen/tree/199805706ac00e156cc7e2a53ccc647c380f1786).
These observations concern its construction code and fixtures. They do
not establish what a particular lifted binary does.

* [Target selection](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass.hpp#L1261-L1304)
  can create a fresh IR block for a repeated source address. When it
  recognizes a previously generalized loop it can reuse the header.
  [Replacement of a populated block](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass.hpp#L1243-L1257)
  redirects uses. LLVMKit must treat that operation as editing.
* [Saved state](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L705-L731)
  records the source block. On a
  [return to an existing header](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/analysis/PathSolver.ipp#L110-L115),
  [eligible register and flag PHIs receive inputs](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L1570-L1601).
  This supports keeping inputs open after the body has been written.
* [A documented limitation](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/test/Tester.hpp#L3468-L3527)
  exercises a query from an unrelated block. The
  [helper constructs a PHI in the active header](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L1370-L1412).
  The fixture inspects the returned value. It does not demonstrate a
  rejected LLVM module. A helper may return a typed ID for inspection.
  Returning a usable operand requires evidence at the caller's position.
* In [the register and flag merge helper](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L632-L658),
  an input identical to the initial value can trigger a fallback to
  the first backedge. For example, with initial value `a` and distinct
  backedge sources supplying `a` and `b`, that branch returns `a`.
  This local rule cannot prove that the inputs agree. LLVMKit should
  preserve the caller's explicit inputs, including repeated values.

## Reproduce the distinction

Use the following module as `case.ll`. For the updated value, change
`ret i32 %base` to `ret i32 %current`. For the bypass, change
`ret i32 99` to `br label %header` and append `, [ 99, %other ]` to the PHI.
Keep the PHI complete in each variant.

```llvm
define i32 @example(i1 %take, i32 %n) {
entry:
  br i1 %take, label %init, label %other
init:
  %base = add i32 %n, 1
  br label %header
other:
  ret i32 99
header:
  %current = phi i32 [ %base, %init ], [ %next, %body ]
  %again = icmp eq i32 %current, 10
  br i1 %again, label %body, label %done
body:
  %next = add i32 %current, 1
  br label %header
done:
  ret i32 %base
}

define i32 @demo() {
  %v = call i32 @example(i1 true, i32 9)
  ret i32 %v
}
```

At [bb9b3d93](https://github.com/r3bb1t/llvmkit/commit/bb9b3d9366cc7f14457ba365c8eef7091b7ff357),
compare `llvmkit_asmparser::parse_dynamic(text)?.verify()` with
`llvm-as case.ll -o /dev/null`. For accepted cases inspect
`opt -S -O2 case.ll -o -`. The LLVM reference run used the equivalent
`LLVMParseIRInContext`, `LLVMVerifyModule` and `LLVMRunPasses` with
`default<O2>` on LLVM 22.1.2 from Rust 1.96.0. The return column is
the optimized `@demo` for the specified input.

| Other branch | Return at done | LLVMKit | LLVM | Optimized return |
| --- | --- | --- | --- | --- |
| Returns early | base | Accept | Accept | 10 |
| Returns early | current | Accept | Accept | 11 |
| Enters header | base | Reject | Reject | Invalid use |
| Enters header | current | Accept | Accept | 11 |

LLVM checks the [actual use, including the source edge for a PHI](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Dominators.cpp#L284-L331).
The [LLVMKit SSA builder](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs#L1659)
can create an incomplete PHI when reading a variable in an open block.
The [factorial test](../../../../../../crates/llvmkit-ir/tests/ssa_builder.rs#L364-L455)
fills in the loop inputs after emitting the body.
[Cranelift](https://github.com/bytecodealliance/wasmtime/blob/main/cranelift/frontend/src/ssa.rs)
also delays variable resolution for an open predecessor list.
[LLVM's SSAUpdater](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/Transforms/Utils/SSAUpdater.h#L72-L120)
separates the value at a block's end from the value needed earlier.
Keep variable resolution explicit and separate from ordinary arithmetic.

The relevant suites and finite model passed in this checkout. Repeat
from the repository root at the baseline above. Stable was Rust 1.101.0.

```sh
out=$(mktemp -d)
for v in 1.96.0 stable
do
    cargo +"$v" test --locked -p llvmkit-ir --test ssa_builder \
        --test ssa_publication --test block_call_typed
    rustc +"$v" --edition=2024 -Dwarnings -O \
        docs/design/ownership-implementation/m6c/experiments/availability-under-growth/growth.rs \
        -o "$out/model"
    "$out/model"
done
```

These are checks of completed graphs, existing builders and a finite model.
The Rust representation for an arbitrary queue of open blocks remains open.
