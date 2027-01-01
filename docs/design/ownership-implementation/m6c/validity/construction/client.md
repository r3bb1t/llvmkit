# Application state across a real change of writer

[Run the caller](client.rs) with `python3 trial.py client` and
`python3 trial.py client stable` from this directory against LLVMKit
source `e9b0f0af`. The fixture builds on [the chain experiment](chain.md).
The session and the trait belong to the **caller**.

```rust
let mut app = Session { words: [x, y, entry.constant(40), entry.constant(2)] };
app.step(Plus(A, B), &mut entry);
entry.with(|w| app.step(Plus(Address, Offset), w));
let event = app.step(Target(Address), &mut entry); // Exact(42)
let mut next = entry.br();
app.step(Plus(A, Address), &mut next);
let event = next.with(|w| app.step(Target(A), w)); // Symbolic(word)
```

The actual driver checks both events and returns the symbolic result.
Each `step` borrows the backend through `&mut B`. The word type belongs
to the active function independently of that borrow. The session can
also use a concrete integer backend. Its getter and setter know nothing
about an LLVM module. Only the driver holding the block can terminate
it. A compiler expression visitor can use exactly the same arithmetic
trait with a table of local variables.

```text
                    application state
entry     x + y   → A ───────────────────────────────┐
          40 + 2  → Address = 42  (no instruction)   │
          br                                         │
next      A + 42  ◄──────────────────────────────────┘
          ret result
```

For Rust 1.96.0 and 1.101.0 the driver compares both new outputs with
the exact expected text, parses and verifies them along with the chain
controls. It checks 45 on concrete inputs 1 and 2. Rust rejects a session
from a different opening and use of the consumed entry. The example
assumes the only possible path into `next` goes through `entry`.
A bypass would require [stronger availability evidence](../availability.md).
No machine instructions are decoded and no LLVM IR is executed here.

## Why this split fits the references

* [bin_lift's IrBuilder](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/ir.rs)
  uses a common value type, cloneable labels and an insertion point.
  [Session::step](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/session.rs) already borrows a
  backend. In the [adapter](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-llvmkit/src/builder.rs),
  `position_at` takes a block from a slot and expects it to be present.
  `iadd` expects dynamic admission to succeed. Preserve the borrowing
  shape. Give arithmetic the exact word type and require the owning
  writer for terminators. Compare [session_drives_llvmkit_builder_inside_with_new](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-llvmkit/tests/session_drives_llvmkit.rs)
  with [lifted_add_end_to_end_verifies](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-llvmkit/tests/end_to_end.rs).
* [Mergen's lift_add_sub](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/Semantics_Arithmetic.ipp)
  passes the folder result to deferred flag computations and
  `SetIndexValue`. The [walkthrough](https://nac-l.github.io/2025/01/25/lifting_0.html)
  and [path example](../../decisions.md#observation-during-construction)
  motivate the distinction between an actual constant and a conclusion
  dependent on the current path. No flag or work scheduling policy
  belongs in the IR builder.
* In [LLVM 22.1.4](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h)
  and [pinned main](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/include/llvm/IR/IRBuilder.h)
  `IRBuilder::CreateAdd` consults `FoldNoWrapBinOp` before insertion.
  An existing operand, a constant and an instruction result can all
  satisfy one result type. These probes choose zero simplification in
  addition to wrapping constant addition. This is a fixture choice.
  Preserve the configured [folder contract](../../decisions.md#folder-contract).
  Follow [IrBuilder::int_add](../../../../../../crates/llvmkit-ir/src/ir_builder.rs)
  to `int_add_with_flags` with rust-analyzer. The production method
  still returns a result and accounts for the insertion state.
