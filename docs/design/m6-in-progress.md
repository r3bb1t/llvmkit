# M6 paused snapshot

This branch archives the unfinished work from stash
`725bc451c2b492c3ba714921559b4df8932886d4` on its original parent
`7e47f124f0c2a63b981ac4dcde1bda56cafb2196`. The 17 tracked paths and
one previously untracked compile-fail fixture are preserved verbatim.
The [validated baseline](https://github.com/r3bb1t/llvmkit/tree/8ea00b239e8919b1f6a466d09202e481748fab73)
contains the later quality repairs and approved design. Implementation of
M6 and M7 remains paused pending authorization.

## Unfinished work and known failures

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
