# M6 implementation checkpoints

## Classified integer add and sub

The M6 branch includes the validated M5 baseline through `8ea00b23`.
The first implementation slice establishes typed `AddInst` and `SubInst`
views through the existing `InstructionKind`. Scalar, fixed-vector and
scalable-vector operands retain their exact shape. The sealed
`IntegerBinary` capability exposes the same-type pair without narrowing
individual operands. The persistent `AddId` and `SubId` resolve at the
owner's capability, checking owner and liveness and projecting the common
payload without a second opcode refinement.

The ordinary `int_add_outcome` and `int_sub_outcome` methods use unnamed
emission and the existing folder. An inserted instruction carries a typed
opcode ID. A reused value carries its integer value ID. Static vector
builders admit ownership and liveness before folding, then use the exact
type their markers already establish. The dynamic builder retains its exact
runtime type admission.

The shared operand walk serves registration, lookup and replacement in the
same order. Occurrence roles preserve repeated uses and PHI predecessors.
The remaining callers of `User` still use its transitional API. Removal
of that boundary, role-local availability, broader instruction families,
and the full [M6 exit gate](ownership-implementation.md#evidence-required-at-each-exit)
remain in scope. M7 requires separate authorization.

The dimensional API now exposes `BitSize` and `ByteSize`. Its compiler
fixtures check that a bit count cannot be passed as a memory extent and
that fixed and scalable quantities have no total ordering. Shape admission
also seals static vector elements and brands independently from array
element declarations. The downstream compiler fixtures pin these boundaries.

### Checkpoint verification

The focused runtime suite tested the `crates` tree
`dc01e62be49206a7720cec2c6a2d25972a328e2c` in this checkpoint.
The focused Rust 1.96.0 run covered 288 tests across 19 `llvmkit-ir` and
`llvmkit-asmparser` integration targets. The `typestate_compile_fail` harness
passed all four suites. Its fixtures reject other opcodes in an add-only
function, reject floating operations under `IntegerBinary`, and rule out
forged static layout and PHI projections. The generic runtime test resolves
an integer operand through its shape's ID in both scalar and vector cases.
Workspace Clippy with all targets, all features and `-D warnings`, the
`vec_len` compile-fail doctest, and formatting checks passed.

Run the new downstream examples with
`cargo +1.96.0 test --locked --all-features -p llvmkit-ir -p llvmkit-asmparser --test semantic_integer_instructions`.

LLVM 22.1.4 passed the original `llvm-as` to `llvm-dis` and FileCheck
checks for the add and sub flag fixtures. The scalable `i37` input passed
LLVM verification and use-list round trips. The ports keep the upstream
assertions and run the Rust-specific semantic checks separately.

The local 64-bit layout check measured `AddId<i32, DynBrand>` and the
corresponding integer value ID at 16 bytes each, the `AddInst` view at
32 bytes, and the same-type operand pair at 48 bytes. The fixed-role getter
reads the stored payload and uses the admitted result type without allocating
or refining the opcode. These checks cover projections. The paired M6
performance comparison, including the M5 MemorySSA workloads and open
metadata-only compilation slowdown, is still due at the M6 exit gate.

## Original archived snapshot

The first commit on this branch archived the unfinished work from stash
`725bc451c2b492c3ba714921559b4df8932886d4` on its original parent
`7e47f124f0c2a63b981ac4dcde1bda56cafb2196`. The 17 tracked paths and
one previously untracked compile-fail fixture are preserved verbatim.
The [validated baseline](https://github.com/r3bb1t/llvmkit/tree/8ea00b239e8919b1f6a466d09202e481748fab73)
contains the later quality repairs and approved design.

### Status at archival

- The role-aware operand walker in `instruction.rs` and `use.rs` still needs
  caller wiring, classified projections, typed opcode IDs, and removal of
  unrestricted public operand routes.
- The dimensional quantities draft changes layout, folding and memory
  extent callers. Downstream tests refer to root-level `BitSize` and
  `ByteSize` exports that are absent in the snapshot. The new
  `bit_size_is_not_a_byte_extent.rs` fixture also needs trybuild registration,
  an expected diagnostic and a provenance entry.
- The original parent recorded 11 inherited workspace test failures and
  11 unsupported strict optimizer runs. These are historical parent
  results. The [post-M5 handoff](https://github.com/r3bb1t/llvmkit/blob/8ea00b239e8919b1f6a466d09202e481748fab73/docs/design/ownership-implementation/handoff.md)
  records the separate repairs, measurements and remaining optimizer gaps.

Verification for this archival commit is limited to Git content and branch
identity. The M6 snapshot's build and test status is unverified. Separate
scratch follow-ups described in the handoff are outside this stash.
