# Which answers must an LLVM-compatible builder accept?

[Current D13 investigation](rules.md) · [Production Rust example](examples/replacements.rs)
· [Inventory and upstream replay](rules_folding.py)

**A closed menu of direct operands and scalar literals is insufficient.**
Preserve operation-relative conveniences. Also support an admitted existing
result, a typed constant including constant expressions, and decline.
Keep the two pointer creation hooks distinct. Only the writer publishes.
This expands the [byte experiment](issuer.md#fourth-checkpoint--what-authority-should-a-folder-have)
without granting a general authority to manufacture identities.

## Three real counterexamples

```text
x: i1 → zext to i32 → trunc to i1 → x
                              direct input is i32

a: i32 → insert field 0 → insert field 1 → extract field 0 → a
                                direct input is an aggregate

v: i32 → insert lane → splat → extract at runtime index → v
                   direct inputs are a vector and an index
```

LLVM 22.1.4 returned the original arguments in the indicated
InstSimplify regressions. Adding another fixed lookup depth is insufficient.
InstructionSimplify.cpp simplifyExtractValueInst can walk an arbitrary
number of intervening insertions on disjoint paths. The index in the vector
case has its own LLVM poison rules. Tests compare the upstream result
without generalizing a source-language identity.

The Rust caller emits a real zext, retains the exact link to its argument,
branches and asks for two truncations of the **same source type**.
The eligible inverse returns the original i1 ID. The other request still
inserts an instruction. The existing erased callback is confined to a
compatibility adapter for this experiment. The proposed contract would
supply a typed cast observation. The adapter caches a known pair to test
expressiveness, not general graph matching.

## Contract by upstream entry

Run `python3 rules_folding.py /path/to/llvm-project/llvm` in this lab.
The driver inventories all 17 LLVM 22.1.4 IRBuilderFolder methods and the
overrides in ConstantFolder, NoFolder, TargetFolder and InstSimplifyFolder.
It checks references in both IRBuilder.h and IRBuilder.cpp. These are
source checks. Seven assertions on upstream .ll regressions exercise
InstSimplify via opt, not a C++ builder or every override.

| Hook (Fold prefix omitted) | Request must preserve | Possible result and constraint |
| --- | --- | --- |
| BinOp | Actual opcode and both inputs, including generic entry | Exact same result type, an existing expression or constant |
| ExactBinOp | Division or shift opcode and exact bit | Same shape, including vector forms |
| NoWrapBinOp | Add, sub, mul or shl and both wrap bits | Same shape, even when flags are clear |
| BinOpFMF, UnOpFMF | Opcode, operands and effective fast math flags | Exact FP kind and shape |
| Cmp | Predicate and operands | Scalar or vector of i1, including poison and prior predicates |
| GEP | Source element type, pointer, full typed indices and no-wrap flags | Derived pointer shape and address space, including relocation-bearing expressions |
| Select | Condition and both alternatives | Arm type, including existing values outside the arms |
| ExtractValue, InsertValue | Aggregate, whole path and inserted value when present | Selected field or original aggregate type |
| ExtractElement, InsertElement | Vector, typed index and inserted lane when present | Exact scalar element or full vector |
| ShuffleVector | Both vectors and mask, including poison mask elements | Derived result count and vector form, possibly unlike either input |
| Cast | Opcode, source and destination | Destination, including a value behind an earlier cast |
| BinaryIntrinsic | ID, operands, return type and optional FMF source | Declared result. Coverage only, intrinsic API deferred |
| CreatePointerCast, CreatePointerBitCastOrAddrSpaceCast | Constant and destination in the corresponding creation mode | Constant result or the corresponding fresh instruction for insertion |

**Two different interfaces.** The 15 Fold hooks promise an existing
value or constant, or null for decline. The two Create hooks do not have
that null contract. NoFolder returns a detached instruction there.
IRBuilder inserts it. In Rust represent that case by an operation-specific
instruction recipe, including the correct cast selection. The writer owns
the actual insertion and naming. A null return must not become a generic
error-recovery path. Same-type early returns in upstream conveniences
happen before the hook. Preserve the separate strict instruction rules.

**A hook is not necessarily a function of the final opcode.**
IRBuilder.h CreateAdd calls FoldNoWrapBinOp even with clear flags.
CreateBinOpFMF calls FoldBinOp for the generic opcode before applying FP
attributes on insertion. CreateFCmpHelper in IRBuilder.cpp routes
constrained FP differently and passes just the predicate and operands to
FoldCmp otherwise. Some flags are applied only after a decline. Model
these differences in the constructor path. Do not quietly upgrade a hook's
inputs or assume all accepted properties are passed to it. If LLVMKit only
exposes one entry, specify which entry it follows.

## Smallest useful answer surface

For a particular operation O and use site, the internal choice is among

* decline and lower the already admitted operation,
* reuse a value proved available at that site with the exact O::Out, or
* materialize a typed constant using the authoritative interner.

The last case includes APInt and FP semantics, aggregates, scalable-vector
constants where legal, null, undef, poison, global references and legal
constant expressions. Retain use registration where constants are users.
Use an already interned constant as an existing value. Special pointer
creation uses its separate contract above. An all-purpose Value, raw ID,
generic expression language for callers or an arbitrary instruction emitter
inside a folder is unnecessary for this answer space.

This is exhaustive **at the return-contract level**. ConstantFolder's
target-independent calculations, TargetFolder's DataLayout, NoFolder's
policy and InstSimplifyFolder's access to previous definitions are distinct
input and algorithm requirements. Returning the correct shape cannot prove
LLVM refinement, especially with poison, undef, flags, FP or side effects.
A callback looking only at opaque operands or scalar bits cannot implement
all four policies. Supply typed read access to prior definitions, paths,
constants and required target information. Constrain new constant creation
to the relevant role. Missing evidence must be obtained *before* a proposed
substitution becomes an accepted answer. A rejected answer cannot silently
turn into an ordinary decline.

For availability, follow the actual use site. An operand of a PHI can
be legal on one incoming edge and unavailable at the PHI's use site.
The old ir_builder/position.rs admit_fold_availability can accept Unknown
for ordinary construction. This historical behaviour is insufficient proof
under D17. Do not generalize the straight-line example. Check independent
candidates where a relation is missing. Keep known eligible operands direct.

## Tracking upstream

[Release interface](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilderFolder.h)
and the [previously pinned main interface](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/include/llvm/IR/IRBuilderFolder.h)
already differ. That main snapshot replaces FoldBinaryIntrinsic with
FoldIntrinsic and adds FoldBitInsert and FoldBitExtract. Pin inventories
per revision, including signature and payload review. Do not generate
unreviewed new policy from an opcode list. The runtime tests use 22.1.4.
