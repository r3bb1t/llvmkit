# Publication research provenance

LLVMKit source baseline bc72da1c. All probes here are external research
programs or temporary instrumentation. No production tests or test registry
entries are added. See [mixed construction](../mixed/UPSTREAM.md),
[emission](../emission/refine/effects.md) and [ownership](../growth/lineage/UPSTREAM.md)
for inherited examples and their LLVM references.

## LLVM llvmorg-22.1.4

The [release instruction list](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/Instruction.def)
feeds [coverage.py](coverage.py). For call accounting compare
[InstrTypes.h](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/InstrTypes.h)
and [User.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/User.cpp).
The general SSA algorithm and role of unchanged mixed controls are
documented in the [mixed study](../mixed/UPSTREAM.md). The prospective
demand check, private interruption experiment and extended tag issuer
are LLVMKit-specific responses to stronger construction requirements.

* [IRBuilder.h](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h)
  `CreateAdd`, `Insert` and `IRBuilderCallbackInserter` distinguish a
  successful fold, insertion and an insertion callback. See also
  [ConstantFolder.h](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/ConstantFolder.h).
* [ValueSymbolTable.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/ValueSymbolTable.cpp)
  `makeUniqueName` and [ValueSymbolTable.h](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/ValueSymbolTable.h)
  `LastUnique` govern collisions. Diagnosing a full cycle and rejecting
  invalid names safely are LLVMKit obligations.
* [Value.h](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/Value.h#L108),
  [User.h](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/User.h#L240)
  and [Instructions.h](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/Instructions.h#L2775)
  give the actual 27-bit operand count and PHI growth rule. See
  [Instructions.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Instructions.cpp)
  for switch layout. Do not equate this implementation bound with
  abstract LangRef semantics. This study retains upstream compatibility.
* [Use.h](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/Use.h),
  [Constants.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Constants.cpp)
  and [LLVMContextImpl.h](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/LLVMContextImpl.h)
  motivate use multiplicity and uniquing.
* [LangRef](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst)
  and [Verifier.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp)
  govern well-formed graphs. The numeric oracles independently check
  what the example programs compute.

## LLVMKit and Rust

Rust-specific negative controls, reduced counters, injected unwinds,
interrupted storage, owner and editor experiments have no upstream C++
equivalent. Compare LLVMKit's `module.rs` tests,
`ir_builder/emission_fault_tests.rs` and `value_symbol_table_tests/exhaustion.rs`.
Use Rust 1.96.0 [Vec guarantees](https://doc.rust-lang.org/1.96.0/std/vec/struct.Vec.html),
[forget](https://doc.rust-lang.org/1.96.0/std/mem/fn.forget.html),
[catch_unwind](https://doc.rust-lang.org/1.96.0/std/panic/fn.catch_unwind.html),
[Arc](https://doc.rust-lang.org/1.96.0/std/sync/struct.Arc.html) and
[allocation failure policy](https://doc.rust-lang.org/1.96.0/std/alloc/fn.handle_alloc_error.html).
Inspect the dependency actually locked here,
[boxcar 0.2.14](https://docs.rs/crate/boxcar/0.2.14/source/src/vec/raw.rs)
(`next_index` and `next_index_overflow`).
