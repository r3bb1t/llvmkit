# Declared block arguments with automatic SSA

After `9247ef3b`. Approved inputs are [retained evidence](../positions/decision.md),
one internal exclusive publisher with short reborrows, and [observation
purity](../doctrine-drafts.md#observation-purity). Research only. The
return-type and publication investigation stays separate.

**Question.** Which identities must a caller keep when an automatic
read creates, changes or removes a PHI in a parameterized block? Compare
keeping the declared objects, privately simplifying their uses, and
maintaining a separate logical identity across physical retirement.
Require one LLVM graph and one structural registration path. Test mixed
loops, interleaved demand, late inputs, repeated destinations, argument
order, retained reads, sibling-source rejection and completion.

## Baseline

[Earlier execution](../positions/README.md#an-open-end-and-a-declared-parameter-schema-can-diverge)
already distinguishes append authority from schema validity. Run
`python3 -B navigation.py` against production at `9247ef3b` with
[the existing environment](../erasure/rules.md#reproduce-this-series).
The rust-analyzer 1.96.0 index reported 10 references to retire_parameters,
5 to block_parameter_phis, 10 to br_call, 5 to admit_target and 2 to
try_remove_trivial_phi. Hover shows a map of destination slots to
vectors of sources. Definitions locate make_phi in ir_builder.rs and
replace_and_erase_in in instruction.rs. Watcher and workspace cycle
warnings mean these counts are navigation aids, not a coverage claim.

* [basic_block.rs](../../../../../crates/llvmkit-ir/src/basic_block.rs)
  walks leading PHIs to discover parameters. Both insertion and removal
  near the boundary can retire the schema. Counting the whole run would
  ask the caller to supply a value for an internal PHI.
* [ir_builder.rs](../../../../../crates/llvmkit-ir/src/ir_builder.rs)
  admits a typed call against its target. Its parameter scan also has
  readers outside construction. Avoid changing its meaning globally.
* [ssa_builder.rs](../../../../../crates/llvmkit-ir/src/ssa_builder.rs)
  records successor occurrences when linking a terminator. Later reads
  and sealing use that history. Retirement recurses only through tracked
  automatic users. Declared parameters must never enter that set.

Plan to combine the typed constructor with the real automatic reader,
existing use registration and verifier in a disposable copy. Compare
snapshots, registered occurrences, emitted IR and executable answers
separately. [Provenance](UPSTREAM.md).
