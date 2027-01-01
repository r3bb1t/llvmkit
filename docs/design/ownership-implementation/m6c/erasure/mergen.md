# Would strict values make a lifter harder to write?

The register file still stores results. A key that only supports comparison
cannot replace them. Use a typed ID as the payload. For a general register,
the **name** selects the slot and the **ID** says what value currently lives
there. The Rust caller can keep using fields, arrays or a HashMap. No
LLVMKit-specific register framework is needed.

## What Mergen actually does

Sources at [19980570](https://github.com/NaC-L/Mergen/tree/199805706ac00e156cc7e2a53ccc647c380f1786/lifter),
following the concolic implementation.

* [LifterClass_Concolic.hpp](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp)
  uses one array of LLVM Value pointers for multiple kinds of register.
  createFunction_impl supplies i64 general registers and i128 XMM inputs.
  set_flag_impl narrows wide inputs to i1 in a separate flag array.
  backup_point copies both. A direct Rust port can separate the two register
  banks once and continue copying typed IDs. Special registers have their
  own rules.
* [OperandUtils.ipp](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/OperandUtils.ipp)
  handles register aliases. GetRegisterValue reads the largest encoding
  and adjusts the width. SetRegisterValue zero-extends a 32-bit write.
  Smaller writes merge with preserved bits. That logic belongs in the
  consumer even with an erased API.
* [Semantics_Arithmetic.ipp](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/Semantics_Arithmetic.ipp)
  lift_add_sub gets decoded operands, uses the folded result for flags
  and writes it using SetIndexValue. There is no need to recover an add
  instruction from the result.

## Compiled example

[registers.rs](examples/registers.rs) uses today's llvmkit-ir, including its
fallible calls. Only equal-width register sources and the zero flag are
modelled. It takes a width and register names at runtime. The two width
arms invoke the same arithmetic helper. In a fuller consumer the decoder
or register accessor can share this dispatch among operations.
The example splits the sequence at a branch to exercise two builder loans.

```text
       add eax, ebx
 RAX i64         RBX i64
    ↓ low 32        ↓ low 32
      └── add i32 ──┘
             ├── compare with zero → ZF i1
             └── zero extend ─────→ RAX i64
             end first builder

       cmovz rax, rbx
 ZF ? RBX : RAX  →  return i64
```

The state is Copy and carries no builder lifetime. There is no per-read
match over LLVM value kinds. A local before/after snapshot checks that
RBX stayed unchanged. In the independent cache probe a mixed set of
integer IDs uses IntDyn. Only the copies passed to the set lose static
width. The register file never reads its operands back from the set.
A flag is an integer in LLVM. An integer alone does not prove byte
addressability, a particular width or a relationship to another integer.

A real cost remains. A single untyped get(any_register) cannot give Rust
a statically different result for each possible runtime name. Divide the
decoded cases by bank or width once, or use a dynamic integer with an
exact width established when an operation needs it. If the lifter needs
to manipulate i64 and i128 registers uniformly, splitting storage alone
does not solve dispatch. A typed helper can apply to each bank separately.

## Where a comparison key really falls short

* [GEPTracker.ipp](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/memory/GEPTracker.ipp)
  computePossibleValues looks up possible answers by value. A key
  suffices for the lookup itself. PathSolver.ipp clears the cache in
  solvePath. Identity alone says nothing about the validity of an answer
  under new assumptions.
* In the same file addValueReference uses getIntegerBitWidth and records
  a source value and byte offset. Reconstruction passes the value to
  extractBytes for a shift and width adjustment. The source must remain
  usable. Likewise the instruction cache in LifterClass.hpp returns a
  reusable result to OperandUtils.ipp getOrCreate. A comparison key
  cannot stand in for either payload.

Keep comparison-only keys optional for genuinely mixed lookups. Ordinary
homogeneous maps can hash their typed IDs directly. Mixed integer lookups
can stay within the integer family. The register experiment needs no
universal handle and no comparison-only key. It does not establish that
all memory or instruction caches have been ported.

## Evidence and limits

Run the [standard commands](README.md#reproduce) and additionally run
`LLVM_LLI=lli-22 python3 register_cases.py` with LLVM 22.1.4 in this
directory. The latter uses the stock LLVM interpreter. The call harness
is independent of the register helper.

* rust-analyzer 1.96.0 reported i32 for low and sum, i64 for word and
  chosen, and bool for zero, each an IntValueId with DynBrand.
* The [four negative controls](controls/registers.json) failed with E0308.
  Rust rejected a flag or a raw i32 sum in the full register, mismatched
  operands in add and a broad integer cache key in the full register.
* LLVM 22.1.4 assembled and verified both modules. The interpreter passed
  16 calls covering 32-bit wrap, 64-bit wrap, high bits, zero extension
  and both incoming flag settings. With inputs 0xffffffff and 1 the
  32-bit sum is zero and the move selects 1. The 64-bit sum is 0x100000000
  and the move keeps it.
* The current production builder still checks IDs. The second block has
  one predecessor. This demonstrates persistence, without promising
  arbitrary availability, removing admission or modelling a control-flow
  join. The [separate owner experiments](state.md) cover fresh visits.
  This is a Rust consumer test, not a differential test of Mergen.
