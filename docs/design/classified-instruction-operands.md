# Classified instruction operands

**Migration under D3.** The classification boundary stands. The former
permission to erase after classification is withdrawn. The DCE and editor
examples below describe the prior API. See the [compiled replacement](ownership-implementation/m6c/erasure/graph.md)
for typed scheduling and comparison-only traversal.

**Historical implementation in M6.** This decision records the public API at
[`7c7a0da0`](https://github.com/r3bb1t/llvmkit/commit/7c7a0da05d3364f3bec4dc0103c4baba757e9c2b).
It applies to verified and unverified IR. The wider rollout of typed opcode
handles is tracked in the [M6 checkpoints](m6-in-progress.md).

## LLVM's abstraction and the Rust boundary

LLVM's `User` is a `Value` that references other values. Instructions and
operand-bearing constants use it to store and traverse `Use` edges. A `Use`
links an operand to its user and participates in the operand value's reverse
use list. `User` gives LLVM a uniform storage and traversal interface for
work such as replacement and serialization. Its `getOperand`, `setOperand`
and `getOperandUse` address slots by index, and its iterators expose the
operand list. Concrete instruction classes also have semantic accessors.
See LLVM 22.1.4's [`User.h`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/User.h)
and [`Use.h`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/Use.h).

An instruction's storage position cannot express the contract of a semantic
role. For example, a positional lookup returns the same erased `Value` type
for an addition's right operand, a load's address, and a call argument.
The caller has to recover the opcode, the role, and the mathematical shape.
Even narrowing both operands to `IntValue<IntDyn>` does not prove equal
widths. The admitted `add` does prove that its operands and result have the
same exact LLVM type. An unrestricted positional API discards that fact
and lets a downstream signature accept a broader set of inputs than it can
handle. See [D3, D4 and D6](../../README.md#type-safety-doctrine).

## Decision

Require classification before public instruction operand access. Use
`kind`, `terminator_kind` or `classify` to enter the closed instruction
hierarchy. A caller that already holds a concrete opcode handle can pass it
to a function with that opcode and shape in its signature. Sealed
capabilities express a shared contract when several opcodes qualify.
Downstream crates cannot invent a classified handle or implement one of
these capabilities for an unrelated opcode.

The following consumers use a classified addition with a known width, and
any classified integer binary operation with operands and result of the same
shape. `SameOperands` preserves exact type equality even for dynamic shapes.

```rust
use llvmkit_ir::{AddInst, Capability, IntValue, IntegerBinary, ModuleBrand, SameOperands};

fn left_i64<'ctx, B: ModuleBrand, C: Capability>(
    add: AddInst<'ctx, i64, B, C>,
) -> IntValue<'ctx, i64, B, C> {
    add.lhs()
}

fn integer_pair<I: IntegerBinary>(instruction: I) -> SameOperands<I::Operand> {
    instruction.operands()
}
```

The first signature rules out a subtraction and an unclassified view. The
second accepts the supported integer add and sub shapes, including vectors.
For dynamic input, `InstructionKind::Add` distinguishes scalar and vector
forms, and `try_shape::<i64>()` checks a known scalar width at the boundary.
A typed `AddId<i64, B>` retains the shape and opcode through owner and
liveness admission. A comparison can expose a different result shape, such
as an `i1` mask with the lane count and scalability of its operands.

These are Rust API guarantees. LLVM defines the legal operand and result
types, flags, use edges, and dominance rules. Classification does not verify
the whole function, prove placement, grant editing authority, or prove that
a rewrite preserves behavior.

## Generic traversal and editing

`Classified::operand_occurrences` snapshots data occurrences in registration
order. A downstream algorithm can traverse the snapshot without matching
every opcode. Each `Use` carries a role and an operand. For `%r = add i64
%x, %x`, the left and right roles remain distinct and the identity repeats.
A PHI occurrence records its predecessor and its ordinal within the incoming
list. Successors travel through terminator and CFG APIs. A reverse-use
snapshot lists instruction users with multiplicity and supplies no way to
index into their operands.

Specific roles can be read with `operand_occurrence`. The checked editor
takes a fresh target from `classified.operand_target(OperandRole::Right)`
for a supported binary edit, then applies `replace_operand_erased` through
an exclusive writer. The target carries the observed operand, placement and
revision premises. The editor checks those premises and the replacement's
type and availability. PHI edits use `PhiKind::incoming_target` to identify
the predecessor and account for parallel edges. A historical `Use` is an
observation and cannot stand in for a current edit target.

Local DCE records dependencies before erasing a dead instruction. This
helper uses the same traversal as DCE. It explicitly erases the operand for
global-reference resolution, deduplicates by identity, and keeps the order
of each operand's last occurrence. The actual worklist re-admits a queued
definition before checking its current deadness.

```rust
use std::collections::HashSet;
use llvmkit_ir::{Capability, InstructionView, IrResult, ModuleBrand, ValueId};

fn dce_dependencies<B: ModuleBrand, C: Capability>(
    instruction: InstructionView<'_, B, C>,
) -> IrResult<Vec<ValueId<B>>> {
    let mut seen = HashSet::new();
    let mut dependencies: Vec<_> = instruction
        .classify()
        .operand_occurrences()?
        .rev()
        .map(|edge| edge.erased_operand().resolve_global_reference().id())
        .filter(|id| seen.insert(*id))
        .collect();
    dependencies.reverse();
    Ok(dependencies)
}
```

See the [DCE implementation at `7c7a0da0`](https://github.com/r3bb1t/llvmkit/blob/7c7a0da0/crates/llvmkit-transforms/src/scalar/dce.rs).

## Structural enumeration stays internal

The private `InstructionKindData::visit_operand_cells` walk enumerates the
authoritative operand cells and their roles. Registration and replacement
share this walk, and verification and serialization can consume structural
projections without requiring a second instruction representation. Private
registration order and successor traversal also preserve LLVM use-list
ordering. The public occurrence snapshot releases internal list borrows
before consumers can act on its items. The inline path covers fixed-role
instructions. See [D5](../../README.md#type-safety-doctrine) and the
[instruction implementation at `7c7a0da0`](https://github.com/r3bb1t/llvmkit/blob/7c7a0da0/crates/llvmkit-ir/src/instruction.rs).

## Alternatives considered

| Alternative | Tradeoff |
| --- | --- |
| Mirror `User` | Useful for a quick translation of slot-based algorithms. It shifts semantic recovery and validation into every caller and allows any instruction to enter a positional consumer. |
| Rename, seal, or wrap the same positional interface | A seal controls who implements an abstraction. It cannot give an indexed `Value` an opcode, shape or role. A wrapper reachable from an erased handle would preserve the bypass. |
| Expose only per-opcode accessors | Gives opcode-specific consumers a precise contract. Generic passes would repeat opcode matches and reimplement occurrence order, including repeated uses and PHI edges. |
| Classified handles plus role-aware occurrences | Keeps precise operands in typed code and gives generic passes one traversal after classification. It requires the public role mapping and the internal visitor to stay aligned. |

## Constraint and evidence

New APIs must preserve the classification boundary. Public generic
wrappers, extension traits, conversions from erased values, re-exports,
and reverse-use traversal must never provide an unrestricted instruction
operand getter, index iterator, or positional editor. Lists within a
classified role, such as call arguments and PHI incomings, may expose
role-local ordinals. Expose named operands, bound relationships or
occurrence-specific observations. Preserve order, multiplicity, PHI
predecessor and ordinal, reverse uses and global-reference resolution.
No route grants a universal value or resolvable universal ID. A comparison
key has no inverse. Historical occurrences grant no edit authority.

- [`unclassified_instruction_has_no_operand_route`](https://github.com/r3bb1t/llvmkit/blob/7c7a0da0/crates/llvmkit-ir/tests/compile_fail/unclassified_instruction_has_no_operand_route.rs)
  checks the removed exports and the unclassified, erased, reverse-use,
  and positional editing routes.
- [`classified_integer_instruction_contract`](https://github.com/r3bb1t/llvmkit/blob/7c7a0da0/crates/llvmkit-ir/tests/compile_fail/classified_integer_instruction_contract.rs)
  checks opcode-specific consumers, the integer binary capability, and
  applicable properties.
- The [implementation evidence](m6-in-progress.md#mandatory-operand-classification)
  records the runtime and compiler suites and the LLVM 22.1.4 differential
  and use-list checks. The [type-safety guide](../type-safety-vs-llvm.md)
  describes the other Rust boundaries.
