# Ownership implementation checklist

Use the [D1–D18 specification](ownership-implementation/m6c/architecture.md)
for the proposed migration, authority boundaries and additional gates.
This checklist records completed work and existing exit requirements.
D18 is mandatory. New production work and M7 await separate approval.

Baseline `fa413c65000d61cd7a7601dcecb448fc6a7f94d2`, Rust 1.96.0,
LLVM 22.1.4. This continues the [Revision 3.3 handoff](ownership-feasibility/handoff.md).
M4's approval, known failures and comparison methodology remain unchanged.
A checked box records demonstrated behavior. Later milestones depend on closing
every preceding gate. See the [approved semantic instruction design](semantic-instructions.md)
and the [post-M5 handoff](ownership-implementation/handoff.md). M6 is
underway on its separate branch. M7 follows the verified M6 exit. Keep the
arena experiment independent and intrinsics out of this work.

## M5 — Exclusive mutation and checked publication

**Exit gate passed.** The source and verification evidence are recorded
below. M6 can use the exclusive writer and checked publication boundaries.
Existing evidence for M0–M4 applies to the scope in the handoff.

- [x] Reject foreign arguments and instruction definitions before dominance,
  including PHI uses. Preserve predecessor-edge dominance and ordinary
  incomplete construction. Check membership again on arbitrary ID admission.
- [x] Reject unresolved references at protected admission and verification,
  including reachable constant expressions, aggregates, splats and pointer
  authentication operands. Reject disguised argument and instruction
  operands when constructing constant expressions. Rewritten, unreachable
  placeholders are harmless.
- [x] Verify the value edges of debug records, DIArgList and attached
  metadata. Visit recursive metadata once per relevant owner and reject
  metadata round trips through values. Preserve duplicate use edges during
  replacement and handle a terminator result referenced by its own
  preceding debug record. Full checking of specialized debug nodes is separate.
- [x] Catch an unwind **inside** a protected writer after an earlier success
  and a partial publication. Refuse retry with an earlier proof, fresh
  admission, successful callback exit and verification. Restrict recovery to
  the interrupted owner. Exercise the same failure outside the writer.
- [x] Separate owner, liveness and placement at `ViewIn::resolve_checked`.
  Retire erased instructions and removed blocks. Retain detached identities.
  Check ordinary and erased IDs and pre-existing operand views. Admit
  metadata operands before replacing any old reverse edges. Keep the CFG
  snapshot query separate from current block admission.
- [x] Admit a saved typed branch target before looking up its lowered
  argument slots. For conditional calls, admit the owners and liveness
  of both edges before seeding either. Preserve per-occurrence publication
  for PHI conflicts. Pass the publication guard through head-PHI creation,
  operand insertion and reverse-use registration.
- [x] Finish migration of legacy lookup and mutation paths. Prevent stale
  identities from bypassing admission through raw slots, snapshots, metadata
  or indirect conversions. Retire identities on incompatible changes.
- [x] Require exclusive owner, layout or restricted editor authority at every
  mutation leaf, including use rewrites, CFG and SSA edits, names, flags,
  attributes, metadata, globals and interning. Remove writable storage escapes
  and retain verified starting evidence for an exclusive editor. Prove live
  observations and analysis borrows exclude incompatible writes downstream.
- [x] Test revision exhaustion and first-write sharing for checked positioned
  operations. Sampling an analysis key fences subsequent writes. Track
  constant users even when folding inserts no instruction.
- [x] Reject public aggregate constant construction through read-only
  views. Check the downstream diagnostics for a module and a function.
  See the `const_array`, `const_struct`, `const_splat` and `const_vector`
  bounds in `constants.rs`. The negative probe uses `const_array`.
- [x] Reserve checked revision successors before the first write per affected
  analysis domain in an exclusive scope. Coalesce only analysis invalidation.
  Arm and finish interruption tracking on **each** publication independently.
  Refusal before a write leaves the writer usable. Completed writes survive a
  later refusal. No verification or analysis acquisition across a partial write.
- [x] Re-admit owned computation matches before cloning. Check ABA operand
  changes, neighbouring instructions and unrelated edits within one scope.
  Capture after a first write. Restore the old operand or remove an inserted
  neighbour, then require fresh evidence. Replacing an attachment and
  restoring it must also expire the target. Test a flag-only change with
  `simplify_demanded_bits_pass`. The same ID gains `nneg` while its operands
  and neighbours remain unchanged.
- [x] Validate each captured edit-target premise when applying it. Cover
  operands, flags, metadata and placement after the first write, including
  ABA, unrelated edits and dependent edits. Predicates are immutable under
  current editors. Reject stale analysis premises independently.
- [x] Audit the M5 construction paths through actual publication and
  folding, including type/value slot limits, name suffixes, revision exhaustion,
  use registration and non-body effects of interning. Exercise exhaustion
  before mutation. Ordinary allocation in `UseList::push_front` has no
  recoverable allocation error. Direct return does not imply zero allocations.
- [x] Gate on the focused tests below, the workspace and LLVM differential
  checks and the performance protocol. Record new failures separately from
  the handoff's known baseline. Do not start M6 until this gate passes.

### M5 integration after the reviewed checkpoint

The comparison baseline remains `fa413c65000d61cd7a7601dcecb448fc6a7f94d2`.
The historical measurements below describe the reviewed checkpoint
`5b59273f49921d2fe0e16d2e1deb3b264efcc16c`. Do not apply those timings to
the new implementation. The entries below refer to source commit
`95d73178ee76cdb4b5bfd8e7c0ce333fb2a66a85`.

- [x] Replace the public panicking ID lookups on `Module`, `ModuleView`
  and `IrBuilder` with `resolve(id)?`. Use `try_view` for probes where
  the reason for absence is immaterial. A block's initial typestate
  survives a separate builder terminating that block by ID.
  `position_at_end` therefore admits live placement and termination
  even for a unique brand. The positioned builder keeps the layout loan.
  See `retained_open_blocks_cannot_reopen_after_termination_by_id`.
- [x] Require a layout or module editor loan to append a block. The parser
  can lend a `ForwardBlocks` grant for forward labels alongside
  `BlockEmission`. The latter lends a positioned builder. It cannot
  reorder a label or attach metadata through that loan until the builder
  releases it. Name selection precedes publication.
- [x] Check ordinary folding of unresolved references. Preserve the edge
  that resolution still needs, including a nested reference and a
  substitution supplied by a caller. The free folds that can materialize
  constant users take a writer. See `ordinary_forward_folding`.
- [x] Keep an open return projection for externally derived structures.
  `IntoReturnValue::Operand` must satisfy the sealed lift for the return
  marker. The receiving builder performs that lift. `Dyn`, `IntDyn` and
  `FloatDyn` still compare exact types, including width or format. See
  `downstream_return_conversion`, `derived_struct_schema` and
  `erased_return_categories_preserve_exact_signature`.
- [x] Use `layout.globals()` or `editor.globals()` for global declarations
  and `edit_global(id)?` for a scoped editor. Test publication refusal
  before adding reverse uses and interruption during initializer edits.
- [x] Preflight SSA local names and dynamic variable types. Block creation
  can return `NamedPublicationError`. Refusal during PHI completion
  preserves pending work. Reject abandoned declarations and blocks,
  and retired PHIs on resumption. See `ssa_publication` and
  `module::emission_tests`. This still uses the current SSA builder.
- [x] Require snapshot owner and recorded membership for dominance queries.
  Consult live identities when returning assumption or branch handles.
  See `snapshot_admission`. A historical snapshot cannot admit a new use.
- [x] Track reachable attachment contents and debug-record rewrites.
  `target.depending_on(other)` retains a flattened set of required
  computation matches. `target.with_analysis(read)?` adds the supplying
  verified read's analysis revision. This conservatively expires the
  analysis premise on a revision change. Ordinary matches retain their
  per-instruction checks. See `checked_instruction_clone`.

**Verification of the integration slice.** The workspace command under
[Rust and LLVM checks](#rust-and-llvm-checks) on source snapshot
`bfba73342f624211d5a84788e53e8c9d433570f1` reported 3,562 passes,
12 failures and 1 ignored test. The additional failure was
`loose_types_do_not_grow`. Replace the tuple with `BlockWriters` and
the string diagnostics with `ParseError::LayoutUnavailable` and
`ParseError::BlockConstruction`. The latter retains its source error
and location. The ratchet limits stayed unchanged.

At `95d73178ee76cdb4b5bfd8e7c0ce333fb2a66a85` the focused command
below reported 289 passes and 11 failures. The names and assertions
matched the pinned failures after normalizing thread IDs, source
coordinates and the backtrace hint. Formatting, strict workspace Clippy,
strict rustdoc and doctests passed using the commands under
[Rust and LLVM checks](#rust-and-llvm-checks). Doctests reported 58 passes
and 8 ignored. The Record output matched M4 and passed LLVM assembly,
verification and use-list checks. The final gate still needs the workspace,
optimizer and performance comparisons after the remaining migrations.
The workspace ran out of disk during earlier build attempts. The reruns
kept incremental compilation enabled and reclaimed space from duplicate
build outputs and superseded compiler sessions, retaining the current
successful sessions and measurement data.

```sh
export CARGO_PROFILE_TEST_DEBUG=0
RUSTC_WRAPPER="$CI_WRAPPER" cargo +1.96.0 test --offline --locked --all-features \
  --no-fail-fast -p llvmkit-asmparser --test assumptions --test checked_instruction_clone \
  --test parser_facade --test parser_forward_refs --test parser_metadata \
  --test parser_module_level --test parser_auto_upgrade --test parser_eh_funclet \
  --test parser_intrinsics --test parser_modifiers -p llvmkit-ir --test metadata_call \
  --test typed_error_coverage --test loose_type_ratchet --test upstream_registry_drift \
  --test ownership_boundaries > "$OUT/integration.log" 2>&1
awk '/^test result: (ok|FAILED)\./ {p+=$4; f+=$6; i+=$8} END {print p,f,i}' "$OUT/integration.log"
diff -u <(grep '\.\.\. FAILED' "$OUT/baseline.log" | sort) \
        <(grep '\.\.\. FAILED' "$OUT/integration.log" | sort)
```

### M5 publication and admission checkpoint

Source revision `48f4e3a54c906cc209080d4164fe270f5514e792`. The earlier M5 and M4 measurements remain
historical. This checkpoint does not close the M5 gate.

- Move function declarations, function edits and COMDAT writes to
  `layout.globals()` and its editor counterpart. Require the layout loan
  for module directives, numbered attribute groups and detached calls.
  Use `layout.set_source_filename("file.c")?` and `layout.set_data_layout(dl)?`.
  File names and data layouts now return shared snapshots. A layout read
  shares the existing struct cache. An old snapshot stays readable after
  replacing the directive. See `directive_snapshots_survive_replacement_and_refusal`.
- Guard function and call properties, attribute groups, named metadata
  and flags. `PublicationStorage::write` ties the mutable borrow to a pending
  edit. The call site must still select storage from that owner or admit it
  first. Cross-module typed and range attributes are tested in `attribute_ownership`.
- During assembly output refuse reentrant publication on that owner with
  `PublicationError::PrintingAssembly`. Release the observation fence on
  normal return, sink errors and unwinding. Formatting still stages fragments
  for metadata and identified types pending their full migration. Include
  this cost in performance work. See the assembly observation tests in
  `asm_writer_basic`.
- Keep the caller's type projection separate from the trusted lift.
  `IntoCallArg` projects to a sealed operand. An explicit `CheckedCallArg`
  needs exact argument admission. An open `IntoIrField` result needs
  owner, liveness and layout admission before interpreting a slot or
  publishing an insert or store. The shared admitted paths retain normal
  folding, including checking a custom substitution. No inference of
  nominal meaning follows from this layout check.
- Check an explicit call-site type against a typed signature. A dynamic
  invoke with an existing return marker still checks that marker. Use
  `as_dyn()` for an explicitly different result interpretation. See
  `explicit_call_site_type_respects_retained_evidence`.
- Separate whole-list edge admission from per-occurrence publication.
  Check the present PHIs, exact types and room for repeated destinations
  before publishing incoming values. A conflicting duplicate predecessor
  can still fail after earlier inputs were committed. Each incoming and
  the final terminator arm individual interruption guards under one
  unobserved writer revision. See
  `seeded_edges_share_the_last_revision_after_shape_admission`,
  `invoke_admission_precedes_edge_publication` and `block_args_terminators`.
- Check counts using LLVM's operand representation. The operand limit
  derives from `Value::NumUserOperandsBits`. `HungOffOperands` accounts for
  fixed slots, and `CallOperands` also counts indirect destinations and
  bundle inputs. Keep room for the return type in `FunctionType`.
  See `hung_off_operand_limits_include_the_fixed_operands`,
  `call_operand_limits_include_destinations_and_bundle_inputs` and
  `function_parameter_limit_leaves_room_for_return_type`.
- The new writer argument for user-producing folder hooks is a restricted
  `FoldWriter`. The open hook remains fallible. Its return still needs
  admission. This does not yet remove ordinary module-level constant
  construction through shared loans.

**Verification.** Use the [Rust and LLVM commands](#rust-and-llvm-checks)
on source tree `541fe8bd5c894edd6cbe9f12500148de681fc6bf`.
The workspace log summed to 3,600 passes, 11 failures and 1 ignored.
The failure names and normalized assertion bodies matched the M4 run.
Normalization removes the test thread number, Rust source coordinates and
backtrace hint. The workspace run includes the downstream compile-fail
fixtures without updating expected output. The strict release optimizer
logs compared byte for byte with M4, with 11 passes and 11 failures for
each. LLVM 22.1.4 passed 22 of 22. The Record text matched M4 and passed
assembly, verification and use-list checks. License copies matched.
No new performance conclusion follows from this checkpoint.

Formatting, binary checking, strict Clippy, strict rustdoc and doctests
used tree `c4470c08370d775f88813e2e99e28f542e5e9ef9`. Doctests reported
58 passes and 8 ignored. Compare those trees with `git diff --stat`.
Only the expected diagnostic for `verified_call_base_trait_is_read_only`
changed. The fixture now supplies the required layout token, leaving the
capability restriction as the reason for rejection.

### M5 constant users, definitions and metadata

Source revision `b117933dfcfc13a425a7dce8eb2f9e03504733bc`, tree
`4d9692893167a8634c70d49ea4a0f44588fb1d24`. This remains a checkpoint.

- Use `layout.constants()` when creating a constant with operands. Reverse
  edges change even if no instruction is emitted. Use `layout.types()` to
  define or rename an identified type, and `layout.metadata_declarations()`
  to append metadata. A schema-bearing signature now takes a mutable
  `SignatureTypes` loan. An open signature implementation cannot obtain
  that authority from a module read. See `read_cannot_declare_signature_types`,
  `type_edit_during_position` and `named_types_refuse_before_definition_or_rename`.
- Standalone parsing takes a mutable layout. Within a function
  `LayoutToken::into_function_body` splits block emission from append-only
  operand construction. Resolving a forward reference needs both halves
  or a complete layout. The downstream `constant_writer_exclusion` fixture
  rejects replacement from inside an operand iterator. The parser can
  still construct and then resolve incomplete IR.
- An independent review found a second problem with nested constants.
  After replacing `q` by `p` in `[p, add(q, 1)]`, resolving `p` to 2 left
  a placeholder in the first position. Rewriting the expression changed
  the aggregate while the traversal held an old list of users. Drain the
  current head, transfer live edges and retire the superseded constants.
  See `nested_rewrites_follow_the_current_constant_user` for the resulting
  `[2, 3]` and `resolving_a_sentinel_retires_nested_constants` for old IDs.
  The two findings were fixed. Independent review did not cover the
  entire migration.
- A saved lifecycle handle can outlast attachment. Its `parent` and
  `placed` queries return an option. A cursor skips removed or relocated
  instructions. SSA resumption checks predecessor multiplicity. Metadata,
  reverse uses and identified body updates participate in publication.
  See `interrupted_constant_use_publication_restricts_the_owner`,
  `interrupted_metadata_replacement_stops_cached_and_fresh_writes`
  and `older_predecessors_cannot_simplify_a_pending_phi`.
- `MemorySsaRead::redundant_loads` returns an owned plan for a restricted
  same-block case. `FnPatch::eliminate_redundant_loads` admits its function
  and analysis premise before applying the group. In the parser crate see
  `stale_load_replacements_are_refused_before_any_rewrite` and
  `load_replacements_require_the_original_function`. This is evidence for
  that rule. A generic computation target still needs the dependencies
  specific to its transformation.

**Checks.** With the [pinned commands](#rust-and-llvm-checks), summing
the workspace `test result:` lines gave 3,642 passes, 11 failures and
1 ignored. Failure names and normalized assertion bodies matched M4
using the normalization above. Downstream compiler fixtures ran without
overwriting diagnostics. Strict Clippy passed on
`71d1c543b5fc41506fb6b82602967b285aa1038a`. Compare that tree to the
source tree with `git diff --stat`. Only expected compiler output changed.
Formatting, binary checks, strict rustdoc and license comparisons passed.
Doctests gave 58 passes and 8 ignored. Record IR matched M4 byte for byte and
passed LLVM assembly, verification and use-list checks. The release
optimizer fixture logs matched M4 byte for byte (11 passed, 11 failed).
LLVM 22.1.4 passed all 22 from the same runner. These checks do not
replace the outstanding performance runs.

### M5 pass recovery and owned occurrences

Source `2e7046ef7d940a236d6537a7d588acacc3a22b05`. The current authority and performance gates remain open.

- [x] A fresh constant user changes reverse edges even if no instruction is
  emitted. Carry `ConstantPublication` through the folder and interner.
  The public lifting trait for constant inputs is sealed. Test cache hits
  with `a_new_constant_user_expires_preservation_once`. The
  `ordinary_forward_folding` suite covers unresolved inputs, nested
  aggregates and retired sentinels. An independently supplied substitution
  still needs admission.
- [x] Check pending named-type registrations before a typed block or
  function declaration. Exercise existing bodies, fresh definitions and
  an interrupted writer in `module::signature_publication_tests`.
- [x] Capture the observed user, block, prior value and revision for
  operand replacement. A PHI target groups all parallel occurrences from
  one predecessor. Use `depending_on` and `with_analysis` when a rule
  consulted another computation or an analysis. The editor checks those
  premises again. The targets also depend on reachable metadata and debug
  records. Only the computation match observes its neighbours. Erasing
  a neighbour must not depend on which other matches were previously
  captured. The optional marker pair lives out of line and adds an
  allocation on first capture. Measure that cost for retained edits.
  See `checked_instruction_clone`, `checked_operand_replacement` and
  `checked_phi_replacement` in the parser crate. M6 replaces the transitional
  index selector with classified semantic roles.
- [x] A live worklist exclusively borrows the patch. Edit through this
  scope. The `one_live_worklist` downstream case rejects a second loan.
- [x] Bind reports to the pass subject and revisions. Restrict dispatch
  to the driver. Empty edits preserve the verified owner. A caught unwind
  during publication blocks both a new phase and successful driver exit.
  Analysis repair must verify the changed body before running user code.
  An independent review identified cold and warm cache divergence and
  premature repair. Reproductions include
  `mid_reshape_verifies_dominance_before_invoking_repair`,
  `cfg_verification_is_independent_of_cached_analyses` and
  `interrupted_pass_edits_reject_reentry`. This was a partial review.

**Checks.** The full workspace run on tree
`c3ed64e086717cce3291687d47f1048a54ced7d3` yielded 3,667 passes, 13
failures and 1 ignored. It includes the downstream compiler fixtures.
Two failures were new. The four audited mask reads moved unchanged into
`decode_resolved_mask`. The lane audit now names that helper and retains
the existing storage warning. The second failure affected the strict
optimizer run as well. Constant narrowing in debug salvage ran while
the publication guard was active. Decide the debug rewrite once during
preflight, then publish the record changes and erasure under one guard.
No change to the LLVM fixture or its expected DWARF operations.

The corrected source ran the following subset with the same environment
as the [workspace checks](#rust-and-llvm-checks). This includes all previously
failing targets and the occurrence and recovery tests.

```sh
RUSTC_WRAPPER="$CI_WRAPPER" cargo +1.96.0 test --offline --locked \
  --workspace --lib --all-features --no-fail-fast \
  --test parser_auto_upgrade --test parser_eh_funclet \
  --test parser_intrinsics --test parser_modifiers \
  --test lane_read_drift --test metadata_call --test typed_error_coverage \
  --test dead_code_elimination --test upstream_registry_drift \
  --test loose_type_ratchet --test ssa_publication --test analysis_preservation \
  --test checked_instruction_clone --test checked_operand_replacement \
  --test checked_phi_replacement --test ordinary_forward_folding \
  --test ownership_feasibility
```

The rerun gave 666 passes and the same 11 normalized failures as M4.
It is a subset, so the two totals cannot be summed. The strict optimizer
logs matched M4 byte for byte with 11 passes and 11 failures. LLVM passed
all 22. The unnamed Record matched M4 and passed LLVM assembly, verification
and use-list checks. Strict Clippy, formatting and license checks passed.
Binary checks and strict rustdoc passed. Doctests gave 59 passes and
8 ignored. Performance comparisons remain pending.

### M5 exclusive CFG and SSA edits

Checkpoint `4b80a59530703c54f396465f6452d879946d24f7` requires a
mutable pass editor for mutations, including `FnPatch` folding, worklist
erasure and `FnReshape` terminator edits. The SSA insertion adapter borrows
its builder exclusively. A held terminator editor prevents a second loan.
The block adjacency log represents an edge only once even when several
terminator operands have the same destination. PHIs still need one
incoming per edge. Cloning a region shares analysis invalidation across
publications. Each publication stays armed through its bookkeeping.

Admission now covers function signature refinement across open callbacks,
worklists, named lookups and fresh instruction edit handles. The reviewer
found a separate gap in placement witnesses acquired through a retained
block. Check this path before relying on placement after interruption.

`MintPlan` accounts for a first permanent hold on an existing schema
name as well as definitions. Typed allocation, typed loads and typed
block parameters preflight relevant name and revision effects before
publishing the schema. See `module::signature_publication_tests` for the
last available revision, name refusal and held-name cases. In the
[Record example](ownership-implementation/record.rs), schema definition
and seven body instructions are separate publications. The two stores
include initialization before the first load. The ordinary builder
does not borrow a coalescing writer. The current GEP still requests
`inbounds nuw`. No flag change is part of this checkpoint.

**Focused checks.** Rust 1.96.0 tree
`7e00dba913f1a6fa17aae4165432c9503420a37e` passed 715 tests, strict
workspace Clippy with all targets and features, strict rustdoc and 61
doctests with eight ignored. The final tree
`56f8fccd390fca4ee39d290d5a5ec1cd7c7b4ff5` adds the reviewed diagnostics
and corrects the editor-loan fixture comment. All four typestate groups
passed without overwriting expectations. The compiler rejects overlapping
mutable editor loans with E0499. These are slice checks.

```sh
cargo +1.96.0 test --offline --locked --workspace --all-features --lib \
    --test checked_phi_edges --test analysis_preservation --test checked_region_clone \
    --test cfg_edit_plan --test typed_pass_handlers --test typed_edit_surface \
    --test ownership_feasibility --test ssa_publication --test checked_instruction_clone \
    --test checked_operand_replacement --test checked_phi_replacement --test ssa_builder \
    --test builder_typed_memory --test struct_schema --test ordinary_forward_folding \
    --test dead_code_elimination --test upstream_registry_drift --test loose_type_ratchet
cargo +1.96.0 test --locked --offline --workspace --all-features --test typestate_compile_fail
```

**Release comparison remains open.** See the [recipe and raw evidence](ownership-implementation/m5-cfg/README.md)
for M4 against `7e00dba9`. Equal IR, folding and use-list checks passed.
The main 24 pairs flagged lifting (median 1.1985, upper 1.2104), cloning
(1.3121, 1.3261) and invoke spilling (1.2632, 1.2709). Further 48-pair
runs gave 1.2148/1.2196, 1.3262/1.3315 and 1.2764/1.2868 respectively.
The main allocation counts rose by 14,408, 78,156 and 65,395. The
lifting driver alone measured 1.3481/1.3583. The pre-clone control
measured 1.0376/1.0548. Both verification-only controls improved.
Investigate repeated predecessor admission on resume and final verification
after CFG repair. The 64-pair warm MemorySSA run measured 1.0410/1.0466.
Acquisition alone still exceeded the threshold in both controls. Retain
the earlier 1.0515 warm repeat and flagged lifting evidence below.

The measured module, value, instruction view, stored ID, available ID
and positioned builder remained 32, 24, 24, 16, 16 and 48 bytes respectively.
The checked add probe contained 20 integer comparisons against M4's 11.
The protected probe retained six. These counts describe the emitted helper
bodies, not dynamic branch counts. Recheck the cost after migration.

### M5 placement, verification and SSA resume

At `176f03331f43e9993c9c834cd861232881b2b10c`,
`placed_instructions()?` checks a retained block once. Both the mutable
and read-only routes refuse a fresh snapshot on an interrupted owner.
An existing snapshot remains historical. `TermEdit::Uneditable` carries
`ReadOnly`. The verifier can reuse the current successful managed walk
on exit. Check coherence, semantic publication state and the newest
constant user first. Still advance the public verification generation.
Public `unverify` discards the witness and `verify_borrowed` always walks.
Resumed SSA loans check predecessor multiplicities in place when use
lists have their usual ordering. Reordering uses retains an exact
multiset comparison. The cache lasts only for the loan.

**Checks.** Tree `8263675e1c38438ec5eabd29491a7104efbbf827` passed 823
tests using the previous focused command plus `capability_typestate`,
`folder_availability`, `ownership_boundaries`, `forward_references`,
`mutation_basic`, `derived_struct_schema` and `view_iterator_capture`.
Following independent review, tree
`2957faab81f7b6faff0ed780a58d0773785cee87` passed the seven
`--workspace --all-features --lib identity_admission_tests` cases and
strict Clippy. Added cases check a fresh constant user immediately
before consuming verification and a real edit creating an unterminated
block. The final tree `4ea13d9021ef9b0d95186368f8e4a0cf188e5e5c`
updated one diagnostic source excerpt after formatting. The initial
trybuild session was interrupted. All four groups passed on a fresh
Rust 1.96.0 run without blessing.

**Matched release run.** [Raw pairs](ownership-implementation/m5-reuse/pairs.csv),
[summary](ownership-implementation/m5-reuse/summary.csv) and
[IR digests](ownership-implementation/m5-reuse/digests.csv) compare the
same M4 library against `8263675e`. Follow the
[CFG recipe](ownership-implementation/m5-cfg/README.md) through the six
main series. Reuse M4's exact artifact or rebuild it with the same
options. The only consumer change after `prepare.sh` is
`entry.placed_instructions()?.collect()` in the head side's `measure.rs`.
All 24 [input hashes](ownership-implementation/m5-reuse/inputs.sha256)
were checked again on a separate export. To recreate the measured Rust
library inputs from the published commit, omit the extra tests and
documentation described above. They make no release code changes.

| Workload | Pairs | Median | Upper | Difference in allocation calls |
| --- | ---: | ---: | ---: | ---: |
| Lifting repeat | 48 | 1.1513 | 1.1604 | −21,612 |
| Clone repeat | 48 | 1.0335 | 1.0382 | −6,012 |
| Invoke spilling | 24 | 0.9959 | 0.9995 | −19,393 |
| Warm MemorySSA repeat | 64 | 0.9532 | 0.9560 | −211 |

CFG repair verifies the modified module even with a cold analysis cache.
Consuming verification previously ran that traversal again. The walk
counter and reduced allocations support the explanation for the clone and
spill changes. They do not establish the exact timing cost of that walk.
Control bounds still exceed 1.05 for lift-drive (1.2583), clone-before
(1.0535), memory acquisition (1.1404 and 1.1324) and memory lookup
(1.2012 and 1.3295). Handle sizes and helper comparison counts matched
the previous run. No performance waiver.

**Attribution.** Separately, Callgrind 3.24.0 on the same two `phases`
binaries with `lift-drive 120` counted 19,582,215 and 24,452,340 executed
instructions for the whole process. Inspect callers with
`callgrind_annotate --tree=caller --auto=no --threshold=99.99`.
In the candidate, `KeyedList::contains` was called 1,940 times from
`require_block`, 1,815 from `admit_block` and 1,815 from
`local_parent_function_id`. Counting instructions also creates block
and instruction snapshots on each lifting step. Recheck repeated
membership and allocation costs without changing the consumer workload.
Instruction counts include warmup and teardown and are separate from
the paired wall times.

### M5 compound CFG publication and edit premises

At `59d8a3aaeb2184ca68c7edb602c2b8c82ced0e6c`, CFG plans and region
cloning stage adjacency changes privately until the dependent PHI and
retirement writes finish. Interruption preserves earlier completed edits.
`CfgEditPlan::depending_on` and `with_analysis` retain explicit premises.
Check freshness before applying even empty plans. A recursive metadata
operand change followed by restoration still expires a retained target.
Fresh name, named type, COMDAT and metadata lookups check coherence.
Ordinary folding declines pending inputs and reports retired identities.

Seven regressions failed on tree
`fac5e370d7456eae3ba8e20196494b62e2d53816`. Tree
`302c86e0a7eccab2220cc60ed4483f819ae83907` passed 559 tests and strict
Clippy. Run the workspace all-features test command with `--lib` and
one `--test` each for `ordinary_forward_folding`, `cfg_edit_plan`,
`checked_phi_edges`, `checked_region_clone`, `checked_phi_replacement`,
`checked_instruction_clone` and `upstream_registry_drift`. The commit
also updates the pass guide and checklist. Strict rustdoc and 61
doctests passed on its tree, with eight ignored.

### M5 aggregate projection and hot reads

At `1a166c946a6aa2bc07b68ebf35ac9388d48ab7f5`, aggregate projection
refuses interrupted owners and retired elements. A pending forward
reference remains observable. Folding uses the internal projection
after resolving the owner. Instruction counts read linked lengths
under a local borrow. Analysis prefetch probes the coherent current
cache before attempting registration. No analysis loan survives mutation.

Both aggregate regressions failed on tree
`fffa0069724a343ba0562b24c6d54b5a39ea900c`. Tree
`ea7632c6bd82c6aeb07b3cca253a0b1d30590f5d` passed 1,013 focused tests
(workspace libraries and 33 integration targets) and strict Clippy.

The [640 pairs](ownership-implementation/m5-counts/pairs.csv),
[summary](ownership-implementation/m5-counts/summary.csv),
[digests](ownership-implementation/m5-counts/digests.csv) and
[inputs](ownership-implementation/m5-counts/inputs.sha256) use the
preceding protocol with identical input hashes and the same M4 binaries.
LLVM checks and matched output comparisons passed. The checked and
protected helpers contain 13 and six integer comparisons in the
candidate, respectively, versus 11 and six at M4.

| Workload | Pairs | Median ratio | Upper 95% | Allocation delta |
| --- | ---: | ---: | ---: | ---: |
| Lifting repeat | 48 | 1.0748 | 1.0832 | −73,841 |
| Clone repeat | 48 | 1.0274 | 1.0327 | −5,511 |
| Warm MemorySSA repeat | 64 | 1.1668 | 1.1692 | −211 |

Lift-drive (upper 1.1755) and clone-before (1.0678) remain flagged.
The same Callgrind command counted 19,583,790 versus 22,932,548
instructions. The candidate eliminates repeated snapshot allocation
during counting. Membership and predecessor admission remain visible.
The original warm run (upper 1.1884) and repeat both regress despite
lookup controls below 1.05. Neither the controls nor a previous
favorable run resolve that result. Keep all runs and investigate the
complete workload again before exit.

### M5 declaration evidence and registration preflight

At `e596f6aa7be3190d76a57d482ccd44427c3ce3d6`, use
`view.functions()?`, `view.globals()?`, `view.aliases()?` and
`view.ifuncs()?` for a new declaration snapshot. Bare module views
no longer implement `IntoIterator`. A verified owner still returns
`functions()` and `globals()` directly. Module edit cursors acquire the
snapshot before lending editing authority. Reads through old handles
recheck the owner before returning initializers, alias targets, resolvers,
prefix and prologue data or a personality. Prior snapshots retain their
membership. The diagnostic printer has separate internal reads.
Unverified numbered attribute-group queries also report interruption.
A symbolic difference from `try_delta_from` or `try_delta_from_plus`
is a `SymbolDeltaValue`. Its `id()` retains `i64` and its payload
has no integer-literal digit accessors.

Registration checks the revision budget before holding a matching
child name. Failed extraction leaves an unheld field name renameable.
When a built-in folder must emit a typed GEP, resolve the name before
registering its source. An operation that can fold still gets a chance
to fold without using the name or spending an instruction revision.
A custom folder may observe a completed type registration before its
own failure. Indirect calls check the applicable built-in argument
types and name before new schema writes. A caller conversion can change
capacity, so final admission follows the callback. Open extensions
still need result validation.

The SSA diamond test captures the operand before inserting a PHI.
A plan depending on its neighbour fails with `StaleUse`. The original
occurrence remains admissible by itself. This tests a placement change
independently of analysis invalidation.

**Focused checks.** The Rust 1.96.0 workspace library suite plus the
integration targets for declaration admission, calls, GEP, constant
projection, CFG and SSA edits, use tracking, analysis and handlers
returned 1,169 successes and one inventory failure on tree
`bc8082c2efd367d2a90efe146b0777e7ccd83e74`. The two remaining
`Constant::from_parts` sites had moved into `stored_aliasee` and
`stored_resolver`. After updating their proof entries and compiler
diagnostics, tree `a07afccf2ac4e88d3596bd01eff4a760a9e2c6ba`
passed all 11 tests across `constant_handle_mint_drift`,
`lane_read_drift` and `upstream_registry_drift`, formatting and
strict Clippy. The four compiler-test groups ran in update mode.
Compared with the parent, the only new diagnostic messages were the
two expected missing digit methods. Recheck without updating the
fixtures in the workspace gate.

**Runtime repeat.** [640 pairs](ownership-implementation/m5-slots/pairs.csv),
[summary](ownership-implementation/m5-slots/summary.csv),
[digests](ownership-implementation/m5-slots/digests.csv) and
[inputs](ownership-implementation/m5-slots/inputs.sha256) use the same
protocol, pinned M4 binaries and identical input hashes. All 21 emitted
texts matched both sides and the previous run byte for byte. Each passed
LLVM assembly, verification, use-list and round-trip checks. Between
runs, 16 disassembly hashes differ. Replaying the saved bitcode showed
that only LLVM's inferred `source_filename` directory changed. No paired
comparison drops that field.

| Workload | Pairs | Median ratio | Upper 95% | Allocation delta |
| --- | ---: | ---: | ---: | ---: |
| Lifting repeat | 48 | 0.9744 | 0.9819 | −73,841 |
| Clone repeat | 48 | 0.9699 | 0.9725 | −10,020 |
| Invoke spilling | 24 | 0.9297 | 0.9451 | −30,668 |
| Warm MemorySSA repeat | 64 | 0.4021 | 0.4043 | −13,441 |

Every runtime upper bound was below 1.05 on this snapshot. The highest
was isolated acquisition at 1.0477. Lift-drive was 0.9766 with upper
0.9830. The isolated walk fell to 0.5371, isolated lookup to 0.3408.
This change reserves the linked length when copying a snapshot, hashes
native slot indices as words and uses the existing slot hasher for
SSA maps and MemorySSA's two private indices. Key equality still
includes owner identity. Callgrind with `lift-drive 120` counted
19,569,965 and 19,301,102 instructions, respectively. This combined
comparison does not isolate each optimization's contribution.
The handle sizes matched M4, including 16-byte IDs, 16-byte protected
integers and 24-byte instruction views. Checked and protected helpers
contained 13 and six integer comparisons. Release library archive
sizes were 57,373,444 and 62,269,812 bytes. Repeat timing and compiler
measurements on the final migration. Retain earlier regressions.

### M5 layout loans in pass dispatch and SSA cursors

Checkpoint `bde2177bcb27c62bd6541a83f3fbb50962f4472a` gives pass
dispatch a short reborrow of the exclusive layout token. The live
`SsaCursor` keeps that loan through repositioning. The builder checks
publication after open conversions and after consuming caller-controlled
iterators. Unit tests catch an unwind in those callbacks and then try
to continue through the same writer.

The all-targets command below on tree
`b61388ffda0682612e641ea09edc93267aadc8dc` counted 3,711 passes,
12 failures and one ignored using the `awk` aggregation below.
The only new failure was the compiler-test group for outdated diagnostics.
The updated downstream probes supply a layout loan at pass dispatch and
still require the separate driver grant. The full compiler-test driver and
the registry test passed on the checkpoint's tree
`28417b52b7851e27859cadf1fa885da0fa09f5d5`. Strict Clippy passed
on the production tree before the diagnostic edits. The checkpoint
also passed binary checks, strict rustdoc and the 61 active doctests.
The Record example compared byte for byte and passed LLVM assembly,
verification and use-list checks. The upstream optimizer fixture driver
matched the baseline logs, with 11 passes and 11 failures. LLVM passed 22.

### M5 private publication and function-pass scope

Checkpoint `90ddbd4790b0b97c8e6373c7df0e61666ededdc5` moves
publication admission behind crate-private `PublicationAuthority`. A
shared module read cannot issue the proof. A pending edit gates storage
writes and records interruption independently of the layout loan's analysis
accounting. `SignatureTypes<'loan, 'ctx, B>` carries the short loan in the
registration object while its returned types carry the module lifetime.
The actual owner is checked at the registration boundary. The SSA cursor
test catches a panicking folder's destructor and checks the published
terminator and PHI multiplicity before continuing.

A function-pass builder can emit local instructions using registered
types. A missing or opaque identified schema yields
`IrError::SchemaDefinitionRequiresLayout`. A read-only layout walk detects
the missing definition before a permanent name hold or type body write.
The two focused schema tests cover matching, opaque and absent layouts,
a nested name hold, and indirect-call signatures. The parser's PHI input
helper requires a full repositionable builder. The downstream fixture
uses arbitrary same-module IDs to exercise the scope boundary.

The focused library and integration suite counted 1,189 passes on tree
`6cf5539c065b0e041ff31d2ae00eaf9a0d03b476` before the function-pass
restrictions, using the test-result aggregation below. The
`builder_typed_memory` and `derived_struct_schema` targets then passed
34 tests on `2a03ac7805fdec38de24c5201a7d16a733351b03`, which
has the restrictions. The downstream PHI probe compiled on the
unrestricted API and failed at the `Repositionable` bound with the
restriction. On the checkpoint's tree
`c34f2ce0c10271923a1f85247384d50885fe516d`, the four compiler-test
groups passed without updating diagnostics and the registry target
passed seven checks. Formatting and strict all-targets Clippy passed.
The remaining lookup, folding and publication audits and the final
matched gate still apply.

### M5 formatting, module identities and fold admission

Checkpoint `b9aa737c` protects a standalone type render across sink
callbacks. The new regression permits a rename after a formatting error,
while a rename between repeated occurrences is refused. The
`asm_writer_basic` and provenance targets passed 19 and seven checks on
tree `bfd4daed6c7ce4e42a5252f7995ad7ff627d766b`.

Checkpoint `6f2464115f97e5b61ee9bd4c839f6f9f9bc51615` reserves each
runtime module tag once. A test with a local counter reaches the final tag
without modifying the process counter. The failing snapshot reissued tag
one after wraparound. Dynamic construction now returns
`Result<Module<DynBrand>, ModuleIdExhausted>`. Named construction also
checks brand conflicts, and exhaustion leaves a free registry entry
unclaimed. Dynamic parsing can report the same limit before lexing.
The Rust 1.96.0 library and focused ownership, parser and assembly
targets counted 683 passes on tree
`6c52bc6fa1c30168db4c0a66366b9106845c4f03`. Strict Clippy passed.
The compiler-test and registry targets passed on the checkpoint's tree
`464a3022ec19dc0f2c484e2a6cd88736a6d384c1` without fixture updates.
Strict rustdoc and the 61 active doctests passed.

Checkpoint `e2f98866d5b52f5717aeaa01a322139169189632` checks block
liveness and coherence before returning count or emptiness. The check is
constant time and uses the existing block payload. Live orphan blocks
can still report their count. A retired or interrupted block refuses a
fresh query. The assembler keeps its internal diagnostic reads.

The DataLayout-aware folder admits the full list of constants before
recursively folding them. This avoids publishing an earlier GEP
simplification when a later operand is pending. The libcall folder
checks stored bundle inputs even when the caller provides the formal
arguments. Both regressions build incomplete IR and demonstrate that
folding resumes after reference replacement. The two block regressions
extend their existing retirement and caught-unwind cases. The
`--lib` and `ordinary_forward_folding` targets reproduced the four
failures on tree `86ac5f51343661f0fd1f6492305c2b0ce49a9611`.
The corresponding green checkpoint tree
`ed1769954d0ee8cae6a6b7083c5063cc6e44490c` passed 753 focused tests
including both targets, analysis folding, pipeline, resource bounds
and provenance. Formatting and strict all-targets Clippy passed.
The unnamed Record example matched the pinned M4 output, including
LLVM 22.1.4 assembly, verification and use-list order.

### M5 block capture and parser PHI admission

Checkpoint `343c36b4772e19b2c7631905a122a6f701e8c3fc` checks block
membership and interruption once before a fresh instruction, tail or
successor capture. Scope-free instruction iteration uses
`block.instructions()?`. Existing snapshots retain their historical
order. Successors retain duplicate edges, and a live incomplete block
can report its last instruction. The internal verifier and diagnostic
printer keep their admitted and stored traversals.

The parser's PHI checker derives the module from the function. Its
admission can refuse interruption before looking at any block, and a
coherent function can report the first violation with the original
source anchor. The diagnostic renderer uses the same admitted owner.

The all-targets run on tree
`22a5082b6952da2fe93f72cd0063925a9076a984` counted 3,719 passes,
12 failures and one ignored with the aggregation below. The documented
11 failures matched the baseline assertions. The extra failure was the
summary-index scaffold source guard. During the constructor migration
its expected source string acquired the test-only `expect` adaptation.
The guard now expects the parser's actual `?` spelling and still pins
the scaffold name. All 25 facade tests passed on the checkpoint's tree
`0c23c6c73c1d6b4e0ac62dfb108fe5fd53d58c82`.

On the production snapshot, strict Clippy, binary checks, four
compiler-test groups, the seven registry checks, strict rustdoc and
61 active doctests passed. Record text, verification and use-list order
matched M4. The optimizer fixture logs matched the pinned baseline
at 11 passed and 11 failed. LLVM passed 22.

### M5 fresh analysis reads and retained scoped facts

Fresh dominance and assumption snapshots admit the function once.
A failed recomputation leaves a historical tree intact. Module-wide
counts distinguish unverified owners, which can report interruption,
from verified owners, which count directly. Both count the same
stored lists. The count used by the lifter checks coherence once per
query, without checking each block or allocating an iterator snapshot.

The block projection follows the existing scoped `MemorySsaRead`
pattern. A block from `Dominators::reachable_blocks` carries
`InFunction`. Its instruction, count, placement and anchor methods
use the handler's admitted read, and only the genuinely optional
anchor still returns `Option`. Scope-free views keep their checked
boundary. The two paths share the iterator and anchor projection.
The module ID allocator records the last issued tag. Its checked
successor refuses exhaustion without a special reserved counter state.

The Rust 1.96.0 focused library and integration targets passed 653
tests on tree `33f3d4c5eeffbf7dff511a78b7c4a5c564a2a1e2` with
strict all-targets Clippy. The caught-unwind regression verifies that
a fresh dominance or assumption request refuses while the historical
tree still answers its original query. The scoped construction test
checks the direct result types and their placement projections.

### M5 function membership and reverse-use observations

At `de8b1a93c6bd1d22be4e1117a18fe74c2a4083d7`, function entry and
block-list snapshots admit coherence before capturing membership. Function
selection in patch and reshape editors reports interruption before issuing
another editing loan. `FunctionCfg::new` takes the same checked boundary.
At `d1ae551f84f2a2ba7fc7f859295dd9bba2b6690a`, new module flag and
COMDAT snapshots refuse interruption. Typed and dynamic struct definition
share one body publication. A retained opaque declaration can report that
the body has already been defined.

At `aed3df5db19e2b3881e0073066334d15d51ddab2`, `Value::users`,
`num_uses`, `has_uses` and `has_one_use` admit current liveness. An old
iterator retains its captured order and duplicate edges. Global constant
wrappers and globals read the same list. A focused fault test sees an
instruction use in partial storage while a public snapshot refuses it.
Parser callers preserve the admission error and source location.

The focused run passed 711 tests on tree
`6f6765dd85f970b0c7de009f00b4ad1dd42cee08`. The first full run exhausted
disk during compilation. A retry used `--jobs 2` with the same Rust
1.96.0 configuration and incremental caching. The full retry passed 3,721
tests, ignored one and reproduced the 11 baseline failures with matching
assertions. Strict Clippy, formatting, binary checks, strict rustdoc and
61 active doctests passed. Record text and its LLVM verification and
use-list order matched M4. The optimizer fixtures matched the baseline's
11 passes and 11 failures. LLVM 22.1.4 passed all 22 fixtures.

### M5 checked block arguments and acquisition measurements

At `93d94c241c01191f4ec5c6de10078e0161fcfe0c`, body snapshots capture
the original instruction IDs from all blocks. A worklist refuses an
interrupted owner before consuming queued IDs. The one-live-worklist
compile-fail fixture still checks the exclusive borrow.

At `da5df19c8b3ead930522bc01e5210108ffd8b8a0`, an incompatible edit
to the declared PHI prefix retires typed block resolution and saved
block calls. The underlying block remains live. `BlockId::erase_params`
retains the return marker. Closed switches admit unique integer constant
cases before seeding PHIs. Distinct cases can share the same destination.
Seeded edges check known function membership before writing either arm.
Ordinary pending values can still be resolved before verification.
LLVM 22.1.4 independently rejected the duplicate and nonconstant
switch cases and verified the shared-destination control.

At `389b229442fbc49007a4bd0ca095c6b865deca1a`, a stored typed block
call carries its argument guarantees with the admitted destination.
An open argument projection retains the exact type check. The full
test run found a new constant-handle audit failure. Commit
`e648dd17f7a3cd0bf4fe7a7103af969c9637da7d` uses the existing checked
constant admission in place of the extra reconstruction. The original
audit remains in force.

On tree `d9acc637d62e97577de1d3a049c83bd33e2eed17`, 799 focused
tests and strict Clippy passed. The full workspace retry passed 3,730
tests and ignored one. Its 11 failures matched the baseline assertions.
Strict rustdoc and 61 active doctests passed. The Record text and its
LLVM verification and use-list order matched M4. The strict optimizer
drivers both reported 11 passes and 11 failures. LLVM passed all 22.
The seven package license comparisons passed. Cargo Audit 0.23.0 found
no advisories for the unchanged lockfile against RustSec snapshot
`9af89d8dc6de67777f9d58b78106c8add835ea2b`. The disk-limited retry
used two build jobs and staged 71 generated test executables in tmpfs
after checking their bytes. Incremental compilation remained enabled.

The [runtime comparison](ownership-implementation/m5-e648dd17/summary.csv)
contains 640 paired samples on CPU 4. Every output digest and use-list
round trip matched. The warm MemorySSA repeat measured a median ratio
of 0.4035 with an upper bound of 0.4050. Lift drive measured 0.9576
with an upper bound of 0.9648. Original MemorySSA acquisition measured
1.1212 with an upper bound of 1.1338. The isolated acquisition control
reached 1.0270 and stays separate. Handle sizes were unchanged in the
shared probe. `Value` and `InstructionView` occupy 24 bytes, IDs and
`Available` occupy 16, and the positioned builder occupies 48. A new
`ComputationTarget` occupies 80 bytes. The generated scoped emission
helper retains six integer comparisons. Ordinary checked emission has
13, compared with 11 in M4.

The [compiler comparison](ownership-implementation/m5-e648dd17/compiler-summary.csv)
contains 20 pairs each for metadata and linking. The metadata median
ratio was 1.0920 with an upper bound of 1.1037. Linking measured 1.1077
with an upper bound of 1.1731. An instrumented Rust 1.96.0 comparison
spent 4.680 and 5.163 seconds in LLVM passes and 3.626 and 3.852 seconds
in the code generation phase. The system linker took 0.084 and 0.102
seconds. These phase timings are diagnostic. The original paired runs
are the performance evidence.

Callgrind 3.24.0 counted 185,937,340 and 190,915,496 instructions for
the original acquisition process with 50,000 iterations. The candidate
has 200,006 calls to `verify_for_pass`, including untimed setup. Its
simulated indirect branch misses were 256,433 in the original binary
and 156,402 in the isolated-control binary. This supports investigating
code generation and redundant admission in the real acquire path. M5
remains open on acquisition and downstream compilation costs.

At `75b43e5155b9cd52ecde01243e558dd74f25a455`, the verifier has one
non-generic entry into the core traversal. It does not expose a handle
or change the module's runtime tag. The inspection adapter uses the
driver's verification after before-pass callbacks, and AA keeps the
admitted function view. The checked public AA constructors still
admit external IDs. The 908 focused tests, strict Clippy and formatting
passed. The release Record, LLVM verification and use-list order matched.

In the [640-pair repeat](ownership-implementation/m5-75b43e51/summary.csv)
the warm MemorySSA repeat reached an upper bound of 0.3768 and lift
drive reached 1.0025. The original acquisition median was 1.0031 with
an upper bound of 1.0178. The isolated control reached 1.0383 with an
upper bound of 1.0727. The result in the original workload and the
flagged control are separate evidence. Callgrind counted 185,935,309
and 178,822,297 instructions across 50,000 original acquisitions. It
simulated 155,262 indirect misses in the candidate's original program
and 254,332 in its isolated control. The isolated change moves the
lookup into a function the acquire case does not call. The simulation
shows code layout sensitivity. It does not measure the host predictor.

The [20-pair compiler comparison](ownership-implementation/m5-75b43e51/compiler-summary.csv)
measured a median link-build ratio of 0.8785 and an upper bound of
0.9051. The downstream LLVM IR had 138,680 instruction and continuation
lines, compared with 165,083 in M4 and 186,282 in the previous
candidate. Metadata compilation still measured 1.0956 with an upper
bound of 1.1145. Six instrumented metadata pairs used Rust 1.96.0's
self-profiler and measureme 12.0.3. Median self times grew from 16.11
to 20.38 ms in `mir_borrowck` and 7.36 to 10.66 ms in
`metadata_decode_entry_module_children`. The median count of
`type_op_prove_predicate` queries grew from 1,164 to 1,315. The profiler
adds its own costs. These query diagnostics supplement the paired run.
M5 remains open while the flagged results and remaining observation
boundaries are addressed.

The next cache change reuses `FunctionAnalysisList::collect` for the
three MemorySSA dependencies. One revision sample and coherence check
cover the tuple while the function and manager are borrowed for reading.
Each entry must still match that revision. The passive single-entry lookup
still avoids fencing a miss. Read handlers retain their driver's check
before prefetch and the AA query's check after provider invocations.
848 focused cases, strict workspace Clippy and formatting passed on the
source in tree `dc8f1b999d51c8b85ba9071469b731e5a003fd5e`.

### M5 placement and metadata observations

Fresh parent queries on ordinary block and instruction views check
coherence and liveness. `None` represents a live orphan or detached
instruction. The direct block query inside `InFunction` uses the handler's
existing admission. Fresh attachment and debug-record snapshots reject
interrupted publication and retired instructions. Earlier snapshots retain
their attachment IDs and record order. The printer, verifier and admitted
editors keep their stored projections.

Both metadata regressions failed on tree
`ddb8b59e26c0b4501810689aa8be67c74628a880`. On source tree
`dbb95f2f09b7a43eac4bcee07c71f65b64bd856d`, 1,021 focused tests passed,
including retirement and caught unwind during publication. All four
compiler-test groups, strict workspace Clippy and formatting passed.
The two changed diagnostics retain the read-only capability errors
after the checked projections.

Erasure and detachment transfer debug records to the next instruction
under the unlink publication. LLVM also supports a trailing block marker.
llvmkit has no trailing marker storage, so removal of a tail with records
returns `TrailingDebugRecords` before changing the IR. The same check
precedes trivial-PHI replacement and pass-editor erasure. Compound
terminator replacement supplies its successor before removing the old
one. A retained attached handle's parent query distinguishes detachment
from retirement and reports the current block directly on success.

The erasure and SSA retry cases failed at their refusal assertions on
tree `25e77ff509fe358592ba4716836d41287d392916`. On tree
`185c8dec8d59fb2e22d89549cd19e9d6c2fae2c5`, 884 focused tests passed.
The regressions exercise refusal without mutation, record order and
reverse uses after retry, and a live detached instruction whose records
remain at their original program position.

The eight typed edge split methods now return the branch that the split
just linked as a read-only `PlacedInstruction`. This preserves ownership,
block identity and original placement. `builder_before` still admits the
current placement after a separate edit. The spill example takes this
anchor directly and resolves the declared caller once. The existing
verified invoke regression compares the returned branch identity to the
terminator after publication. The 884 focused tests and both checked
transform output examples passed on tree
`8a66a650b72784a7340b59a7ff006a7bf6296518`. Strict Clippy and the 62
mutation and SSA tests passed after two test-only assertion changes on
tree `60e2e471dfb9aed6f88cc529e1a0424834bbee2d`.

### Paired comparison after the forwarding anchor change

The [640 runtime pairs](ownership-implementation/m5-4ca31ee2/summary.csv)
compare tree `8a66a650b72784a7340b59a7ff006a7bf6296518` with M4 on CPU 4.
Tree `60e2e471dfb9aed6f88cc529e1a0424834bbee2d` changes two test assertions
only. Commit `4ca31ee2482c588e902702a5e80d8b5485ad3d91` also records the
verification notes. All LLVM output and use-list digests matched. Every
runtime upper bound was below 1.05. Warm MemorySSA repeat reached 0.4121,
original acquisition 0.9118, isolated acquisition 0.9405 and lift drive
1.0171. The highest upper bound was 1.0338 for the original clone loop.
Callgrind counted 185,935,408 instructions in 50,000 original baseline
acquisitions and 168,276,950 in the candidate. The original and isolated
candidate binaries simulated 104,727 and 104,513 indirect misses.

The [paired compiler runs](ownership-implementation/m5-4ca31ee2/compiler-summary.csv)
give a median of 0.8635 and upper bound of 0.8870 for the complete linking
build. Metadata-only compilation measured 1.1063 with an upper bound of
1.1410. Median times were 116.9 ms and 126.1 ms. The two compiler modes
measure different work and retain their own results.

Six query profiles measured `typeck_root` at 28.49 and 33.29 ms of median
self time, `type_op_prove_predicate` at 4.50 and 7.68 ms, and `mir_borrowck`
at 15.91 and 18.47 ms. Predicate queries grew from 1,164 to 1,301. These
are instrumented query times. An expensive new query normalizes
`Try::Output` for checked entry-block observation. Another involves the
owned module projection in `PassExecution::OutModule`. The entry-block
check remains necessary for an ordinary retained function view.

The [metadata controls](ownership-implementation/m5-4ca31ee2/compiler-component-summary.csv)
use 24 pairs each and the same release libraries and compiler flags. The
minimal consumer's upper bound was 1.0020. Consumers of the existing
Record, spill, clone and lift examples reached 1.0580, 1.0848, 1.0821 and
1.0558. These controls localize the additional work across typed examples.
Retain the full-harness metadata flag alongside them.

### What the current writer proves

1. `ViewIn::resolve_checked` checks the owner before reading storage and
   distinguishes a retired identity from a foreign module. A detached
   instruction still resolves. `available_value` must additionally establish
   placement and function membership. The verifier uses the current
   function's block index and instruction positions, including unreachable
   blocks, and handles PHI inputs on their incoming edges. Debug operands
   require membership without an ordinary instruction dominance check.
   `ModuleRef::live_value_data` supplies the payload for both liveness and
   type recovery. No lookup result is retained across resolutions.
   `MetadataVisits` tracks the first 64 global slots inline. Larger slots
   and all function-local visits use the full slot and owner as a key.
   `cyclic_metadata_reaches_nested_constant` checks cycles on both sides
   of that boundary.
2. `PublicationAuthority::begin_publication` checks coherence, reserves a cache
   revision when necessary, then arms interruption. A positioned writer
   or a checked patch can reuse only its own current, unobserved revision.
   Reading `analysis_revision` fences the next write. Publishing a different
   revision also prevents reuse. An exhausted counter can still support an
   additional publication in the same unfenced loan. It cannot issue a fresh
   analysis identity. This optimization coalesces analysis invalidation only.
3. Each checked publication arms interruption even on a reused revision.
   The private completion step runs after use registration, linkage and
   naming are coherent. A caught unwind between registration and linkage
   leaves the owner restricted. `caught_unwind_cannot_resume_position`
   tests old proofs, folded and emitted retries, fresh admission, resolution,
   callback exit and verification. A refused write before publication
   preserves the preceding results. A caller may abandon the rest of a
   sequence. Successful operations remain published.
4. `ComputationInstruction::edit_target` captures a live identity,
   function, block, immediate neighbours and a weak match marker.
   The first capture for an unchanged instruction allocates the marker.
   A relevant write drops its strong owner. Editing back to the same data
   cannot reinstate the old marker. Placement updates invalidate adjacent
   matches in observed blocks. `clone_target_before` checks this state again
   under editing authority. It still admits the destination and its uses.
   Reachable metadata markers also expire on content edits. A rule must
   explicitly record any other computation or analysis premises. The target
   confers no guarantee about equivalence, speculation or availability elsewhere.
5. The erase guard covers the new debug expression, record replacement,
   reverse-use migration and retirement. `salvage_debug_info` borrows the
   existing `PendingSemanticEdit` for that expression. The block splitter
   borrows its own guard to store an atom-free source location. A second
   admission during that publication would mistake an active guard for
   an interrupted owner. External metadata operands still need their normal admission.
6. `BlockCall::admit` resolves the target before reading any argument
   slot. Previously a saved edge from another dynamic module could index
   past the end of the receiver's arena. The conditional case could also
   seed the first arm before discovering an erased operand on the other.
   Both regressions have downstream tests. The current leading PHIs can
   differ from those present when the edge was lowered. Scan them once
   for payloads and exact types, then check arity and types before recording
   inputs. `PendingSemanticEdit::append_checked_phi_incoming` publishes
   each admitted input with its reverse use. This leaves the existing
   per-occurrence refusal for conflicting predecessor inputs in place.

The comparison payloads `CmpInstData` and `FcmpInstData` hold plain
predicates. The current computation editor cannot update those fields
in place. A future predicate edit must retire the old identity or invalidate
the match before writing. Audit the existing mutable cast flags and their
write sites against this rule. For the pinned tree and this change use
`rg -n 'struct (CmpInstData|FcmpInstData|CastOpData)' -A12 crates/llvmkit-ir/src/instr_types.rs`
and `rg -n '\.(nneg|nuw|nsw)\.set' crates/llvmkit-ir/src`. The
`nneg` writes on existing values in `analysis/demanded_bits.rs` invalidate
the marker before the store. Fresh payload initialization has no previous
target.

### M5 exit evidence

The final workspace run used tree
`bf11fc2d92a859a27b4d7c3e098f708f76a7a968`. Its Rust source matches
`4ca31ee2482c588e902702a5e80d8b5485ad3d91`. Rust 1.96.0 passed
3,732 tests, including the compiler-test groups, and ignored one.
The 11 remaining failures matched the M4 assertions as described in
the [baseline comparison](#rust-and-llvm-checks). Strict Clippy,
formatting, binary checking and strict rustdoc passed. Doctests passed
61 and ignored eight. The unnamed Record output matched M4 and passed
LLVM 22.1.4 assembly, verification and use-list comparisons. The strict
optimizer comparison reproduced the baseline log exactly with 11 passes
and 11 failures. LLVM passed all 22. The license and RustSec evidence
above covers the unchanged license files and lockfile.

The compiled ownership cases cover live analysis loans, incompatible
builders, availability escape and capability projection. Writer faults
cover per-publication interruption inside a caught unwind, earlier successful
emissions and exhausted revisions. The CFG, SSA and retirement regressions
cover repeated edges, pending PHIs and retained targets. Named operations
keep their name errors. Immediate publication and ordinary folding retain
the effects listed in the [Record audit](#publication-and-folding-audit-for-the-unnamed-record-path).
Each M6 emitter still needs its own signature check before it can return
directly from an admitted construction scope.

The [paired protocol](ownership-feasibility.md#acceptance) sets the 1.05
threshold for core runtime ratios. All final runtime series meet it.
The compiler investigation retains the metadata-only flag and identifies
extra type-checking, predicate and borrow-checking work in the migrated
consumers. A scratch variant replaces the owned pass-result GAT with an
ordinary output-state member while preserving recovery. Tree
`57cfab5307d5c2ea58254e3d19b7130d3a70b603` reached a metadata upper bound
of 0.9967 against the migrated source and 1.1521 against M4. The first
comparison uses the identical migrated consumer. The second uses the
original M4 consumer and the migrated consumer. The variant stays in
the [retained experiment](ownership-implementation/m5-4ca31ee2/pass-output-state.patch).
It does not close the full-harness metadata difference. Carry the
measured compiler cost into the M6 comparisons.

### Historical caller inventory at `5b59273f`

The following rust-analyzer inventory separates the main legacy lookups
from two representative writer routes. Counts are unique source locations
excluding the declaration. The source column includes in-tree unit tests.
Generated uses and paths outside the indexed workspace need separate
checks. These counts measure migration scope, not the number of defects.

| Method | Source | Examples | Integration tests |
| --- | ---: | ---: | ---: |
| `ModuleView::view` | 3 | 13 | 27 |
| `Module::view` | 317 | 64 | 2,503 |
| `IrBuilder::view` | 96 | 1 | 217 |
| `FunctionValue::append_basic_block` | 153 | 12 | 746 |
| `GlobalVariable::set_initializer` | 0 | 0 | 4 |

```sh
I=crates/llvmkit-ir/src
for path in "$I"/{module,ir_builder,function,global_variable}.rs; do
  awk '/^    pub fn (view|append_basic_block|set_initializer)</ {print NR,$3}' "$path" |
  while read -r line method; do
    echo "$path" "$method"
    ra refs "$path" "$line" 12 --all | sort -u |
        awk '/\/tests\//{t++;next} /\/examples\//{e++;next} /\/src\//{s++}
             END{print s-1, e+0, t+0}'
  done
done
```

For the remaining migration, start with callers that cross an ownership
boundary. A retained ID from an arbitrary caller needs `resolve`. A missing
value is legitimate on a probing path and uses `try_view`. A just-admitted
ID or projection under a protected loan should use the payload that
established its facts. Replacing each old lookup with an unchecked
assumption would preserve the panic. Repeating the full admission in a
loop would discard the benefit of the loan.

At the reviewed checkpoint, block creation raised a separate problem. `LayoutToken::module` lends the
shared reference for the module lifetime. Passing it as a capability
argument to `FunctionValue::append_basic_block` does not exclude a second
editor. The integration slice moved block creation to a layout loan and
threaded publication through creation and naming. A verified read must exclude this
write at compile time even if an old function handle remains in scope.

### Publication and folding audit for the unnamed Record path

The reference is the checkout above plus the M5 working changes. Follow
`IrBuilder` through `append_checked_value`, `link_instruction` and
`push_instruction`. A successful insertion registers uses and links the
instruction immediately. A later refusal preserves earlier insertions.
A partially executed publication leaves the owner restricted even when the
callback catches the unwind and returns success.

| Operation | Excluded by the intended typed inputs | Establish once | Remaining effects and restrictions |
| --- | --- | --- | --- |
| Register Record | The declaration supplies field types and order | `schema_ir_type` and `mint_layout` must resolve named bodies, conflicts, recursion and operation eligibility in this owner | Registration can change the type table. Reject incompatible existing definitions before issuing the schema witness. Do not retry registration at each use. |
| Allocate | The admitted schema fixes the allocated type | `alloca_inner` needs a valid sized stack type, address space and preferred alignment from a stable layout | Publish a fresh definition with the admitted layout. Carry its space, schema and availability. No folder hook. |
| Select OFFSET | The generated selector proves owner, field, index and i64 projection | Check the declaration's index encoding and actual body when registering. The existing `struct_gep` converts u32 to i32 at use time. | Selecting the field alone is total. No GEP, flags, name, revision or allocation follows from selecting it. |
| Emit field GEP | The two scalar indices and projected type follow from the admitted field path | Check GEP source eligibility separately from size. Preserve the address space. A raw path still needs `gep_indexed_type`. | `gep_inner` calls `fold_gep_dyn`. An alloca base declines the ordinary fold. Constant bases can return an existing pointer or intern an expression. Retain errors on unsupported paths and unchecked substitutions. Current `struct_gep` requests inbounds and NUW. The selector proves neither promise. |
| Load | The admitted scalar address supplies i64 | Check access eligibility and ABI alignment under the protected layout | `load_sized` publishes an instruction. Its result has this type and is available for the next operation. No folder hook. |
| Add | i64 plus an i64 literal requires no width comparison | `int_binop_values` checks equality only for dynamic width. Admit unrelated dynamic values once and retain the relationship. | `fold_int_bin_op_no_wrap` declines the load operand. For literal pairs it can materialize a constant. General substitutions still pass `accept_folded_int`. A successful fold consumes no instruction name. |
| Store | The local add result matches the field | `store_payload_lifted` needs the admitted memory type and ABI alignment | Publish the use edges and void instruction. No folder hook. Initializing the field before reading it in the example avoids relying on uninitialized memory. |

Naming is opt-in. `ValueSymbolTable::insert_local_name` rejects embedded
NUL and a full suffix cycle before inserting the binding. Keep those errors
on named emission. A checked body write can also refuse an exhausted
revision or interrupted owner. `begin_publication` coalesces invalidation
only while the same scope holds an unobserved revision. It arms interruption
on each store. A cache observation, another writer or scope exit ends reuse.
An owned match has its own invalidation marker and placement expectations.

`ConstantFolder` can take `fold_get_element_ptr` or
`fold_binary_constants` into the constant-expression interner. Type and
scalar literal caches append immutable data. Creating a constant **user**
also changes the reverse edges of existing operands. The latest such fresh
slot participates in the analysis key. Cache hits reuse it. This conservative
domain can invalidate otherwise independent results. Measurement is required.
`TypeSlot` and `TypedPointerSlot` now retain native indices to avoid a
post-insertion u32 conversion failure. Check the footprint of type tables
and payloads on 64-bit targets. Ordinary arena, vector, name and use-list
allocation still has the allocator's usual behavior.

**Signatures in this working change.** Typed void return,
`unreachable` and `fence` retain `PublicationError` for interruption,
reentrant assembly output and revision exhaustion. The named catch-switch constructor also admits
`NamedPublicationError` cases for NUL and suffix exhaustion. Generated
aggregate construction and field read/write with `UniqueBrand` and
`TrustedFolder` retain `FieldEmissionError` because a held operand may
have been retired and an emitted insert or extract can require naming and
publication. Their dynamic counterparts retain the appropriate admission
checks. These operations can emit real instructions. The generated field
selector by itself requires no publication. A direct-return projection of
an admitted schema and a direct-return *emission* have distinct proof
obligations.

**Signature gate.** Keep the checked publication interfaces until the
writer excludes intervening observers and incompatible edits, has admitted
the revision successor and layout, and either prevents resumption after
interruption or returns a narrow interruption error. Merely catching an
unwind on scope exit is insufficient. A direct folder must constrain both
failure and substitution provenance, exact type and availability.
`checked_folded_value` and `accept_folded_int` remain required for untrusted
extensions. A direct method must neither consume a placeholder nor assume
a bound on how often a callback calls it.

### Post-M5 quality baseline

The workspace gate uses Rust 1.96.0 with the CI standard library and
without optional `rust-src`. Sources can add excerpts to E0080 and E0308
with the same compiler and libraries. The [controlled handoff comparison](ownership-feasibility/handoff.md#compiler-evidence)
isolates this difference. Keep the existing snapshots and the navigation
installation. A separate Rustup home gives local tests the CI configuration.

```sh
LLVMKIT_CI_RUSTUP_HOME="${XDG_CACHE_HOME:-$HOME/.cache}/llvmkit-rustup-ci"
RUSTUP_HOME="$LLVMKIT_CI_RUSTUP_HOME" rustup toolchain install 1.96.0 --profile minimal --no-self-update
RUSTUP_HOME="$LLVMKIT_CI_RUSTUP_HOME" cargo +1.96.0 test --locked --workspace --all-targets --all-features --no-fail-fast
```

The 11 inherited workspace failures had three causes.

| Failures | Cause and correction |
| --- | --- |
| 9 attribute output tests | Grouped AsmWriter output had replaced inline function attributes. Assert the exact group contents and its reference from the declaration or definition. Count actual memory attributes in the IR. NVVM runs the entire original fixture with its original captured group IDs and `CHECK-NEXT` directives. |
| 1 invalid EH test | LLVM 22.1.4 reports the T2 entry-block predecessor before visiting the funclet. The first-error check now matches LLVM. Separate controls exercise the missing-personality rule and the original wrong-pad diagnostics for T2 and T4. The original fixture and its native `RUN` directives are unchanged. |
| 1 typed error coverage test | Four new `CfgEditError` variants lacked downstream assertions. Public checked-edit tests assert the exact refusals and verify the IR and edit log are unchanged. The coverage guard is unchanged. |

The strict optimizer runner and fixtures remain intact. The original
`noalias-param.ll` run requires default bitcode output. A diagnostic-only
comparison with output disabled satisfies the original FileCheck assertions
on both implementations. Keep the original run in the strict ledger.

| Strict fixture | Open runs | Missing behavior |
| --- | ---: | --- |
| `BasicAA/gep-modulo.ll` | 1 | Affine index, no-wrap and range reasoning |
| `BasicAA/noalias-inttoptr.ll` | 1 | Capture and provenance precision for unescaped addresses |
| `BasicAA/noalias-param.ll` | 1 | Bitcode output in the test driver |
| `BasicAA/phi-aa.ll` | 1 | Recursive PHI/select alias and call-to-call ModRef reasoning |
| `BasicAA/vscale.ll` | 1 | Scalable offset and extent proofs |
| `DCE/basic-preservation.ll` | 1 | Knowledge salvage and its driver option |
| `DCE/calls-errno.ll` | 1 | TLI-backed `isMathLibCallNoop` for DCE |
| `EarlyCSE/memoryssa.ll` | 4 | EarlyCSE and its debug-hash option |

The math call investigation reproduced incorrect folding outside the
strict DCE run. Both folding entry points now require the exact called
function type, honor `nobuiltin` with its call-site `builtin` override and
`strictfp`, and check the `sqrt` or `sqrtf` library prototype. An explicitly
supplied callee participates in the fold. Negative and non-finite inputs
decline the fold as in LLVM 22.1.4. The existing deterministic sqrt policy
remains covered. The DCE optimization capability remains open.

Carry the matched M5 performance evidence into M6. The warm MemorySSA
repeat and original workloads are retained above. The metadata-only
downstream compile ratio was 1.1063 at the paired median with an upper
confidence bound of 1.1410. Workspace baseline repairs leave that
compiler cost open.

## M6 — Semantic API and analysis guarantees

**In progress.** The [M6 checkpoints](m6-in-progress.md) record the
operand boundary, classified add/sub and comparisons, dimensional quantities,
and scalar access schemas. The checks below describe the full milestone.

- [x] Require classification in the existing exhaustive hierarchy before
  accessing data operands or capturing an operand edit target. Remove
  public `User` and unclassified positional lookup. Provide role-aware
  occurrences with multiplicity and PHI predecessors, retain the separate
  successor relationships and use one internal visitor. See the downstream
  `unclassified_instruction_has_no_operand_route` compiler fixture.
- [ ] Complete named typed projections and opcode-specific capabilities
  across instruction families. Resolve typed IDs to the corresponding
  classified view directly.
- [x] Apply the exact shape and ID projections to the full integer binary
  family. Cover eligible property domains, typed scalar emission receipts
  and fixed or scalable vector observations.
- [x] Preserve exact floating binary and negation shapes through typed
  observations and IDs. Keep fast-math flags and typed scalar emission
  receipts, with compiler coverage for incompatible capabilities and IDs.
- [ ] Test generic shape, ID and capability equality via the authoritative
  ViewIn projection. Project precise arithmetic, comparison, cast and memory
  results. Preserve exact dynamic pair evidence through derived operations.
- [x] Make static field selection total independently of emission. Generate
  selectors in external derives and reject mismatched schemas or ordinals.
  Preserve static and exact dynamic scalar address schemas through IDs and
  fresh views, with separate physical, nominal and address-space erasure.
- [x] Preserve a static load's declared schema through its value ID and
  capability-preserving observation. Admit explicit interpretations of
  independently supplied values and seal the compatible store operand
  relation. Retain the nominal key on widening to an exact dynamic value.
- [x] Materialize trusted primitive literals under external field schemas.
  Preserve the selected schema through protected stores, typed IDs and
  explicit dynamic widening and nominal erasure. Cover interruption and
  independent owner admission.
- [ ] Complete operation eligibility and shared GEP admission. Preserve
  schema effects through scalar and vector indexing.
- [x] Share struct field-index admission across instructions and constants.
  Reject invalid constant field types before folding or use registration.
  Preserve the parser's LLVM diagnostics without walking the path twice.
- [x] Retain the selected physical type through fixed and scalable vector
  GEP emission, folding and address ID resolution. Reject mismatched lane
  counts and keep scalar memory operations unavailable on these addresses.
- [x] Retain successful indexed-type evidence in classified GEP
  observations. Admit new structural paths at checked index edits and
  invalidate the cached projection before mutation.
- [x] Retain physical access schemas from linked verified classified loads
  and stores. Derive byte extents from verified access types without
  rechecking sizedness. Refuse foreign and detached instructions.
- [x] Admit scalar load/store addresses at a protected point. Retain
  schema and availability through immediate unnamed loads and compatible
  stores. Check exhaustion and interruption on the shared publication
  path. Compiler coverage rejects proof escape, and the caught-unwind test
  rejects another load or store through the same writer.
- [x] Admit a stack layout once at the protected point. Reuse it for
  immediate unnamed allocations with separate ABI and preferred alignment.
  Preserve the output's address schema and availability. Test coherent
  refusal after the writer's last revision becomes observable.
- [x] Project a protected stack address through a static field selector.
  Preserve the selected field's schema and ABI alignment, and retain the
  base's address space. Cover per-write exhaustion, caught interruption,
  point-proof escape and load/store through the resulting address.
- [x] Route protected loads through checked static integer arithmetic and
  compatible stores with the original point evidence. Admit built-in
  literals without conversion callbacks. Run the
  [protected Record loop](ownership-implementation/record-protected.rs)
  with normal folding and immediate publication.
- [x] Use the unnamed protected addition path for admitted exact static
  widths. Preserve constant-user publication separately from body
  revisions and keep a narrow `PublicationError` on addition.
- [x] Admit and reuse the exact type relationship of independent protected
  scalar integer operands. Propagate it through unnamed additions, reject
  width mismatch before emission and exercise folded constant-user
  publication and caught interruption.
- [x] Lend precise integer binary operands at the matched instruction's
  protected insertion point. Revalidate owned targets and linked verified
  membership. Cover cross-block use, stale matches and proof escape.
- [ ] Use ordinary admitted methods first. Finalize each signature from the
  M5 audit. Keep narrow errors for any remaining effect, including opt-in
  naming and fallible folders. Defer `emit_sequence!`. The Record slice
  uses normal folding and immediate publication with these signatures.

  ```rust,ignore
  #[derive(IrStruct)]
  struct Record { count: i32, offset: i64 }
  let result = builder.with_position(|emit| {
      let schema = emit.admit_alloca::<Record>()?;
      let record = emit.alloca(schema)?;
      let offset = emit.field_gep(record, RecordFields::OFFSET)?;
      emit.store(0i64, offset)?;
      let old = emit.load(offset)?;
      let next = emit.int_add(old, 4i64)?;
      emit.store(next, offset)?;
      Ok(next.id())
  })?;
  ```

  Check fresh owner, membership, liveness and availability for external IDs.
  Project ordinary verified uses only at compatible points. An emitted result
  or a permitted folded substitution must preserve all these facts. A fold
  consumes no instruction name or body revision. Account separately for new
  constants, types and use edges. Never defer, skip, or synthesize success.
- [x] Encode fence and compare-exchange ordering domains in construction,
  storage and observation. Retain the independent LLVM success and failure
  constraints and the parser's diagnostics.
- [x] Preserve compare-exchange comparison and replacement roles at their
  shared exact LLVM type. Keep result extraction explicit, with `i1` success
  and the exact physical old-value type.
- [x] Encode load, store and RMW ordering domains through construction,
  parsing, storage and observation. Preserve LLVM diagnostic precedence
  and MemorySSA ordering behavior.
- [x] Project the RMW word and old-value result at their shared exact type.
  Share operation-specific value categories with the verifier and expose
  ineligible unverified combinations explicitly.
- [x] Admit explicit memory instruction alignments at LLVM's inclusive
  bound before publication or implicit load-schema registration.
- [x] Use site-specific payload-free function builder flags. Admit occupied
  parameter slots before publication, including general attribute lists.
- [ ] Cover semantic attributes, remaining atomic domains and result shapes, bit and
  byte quantities, callable ABI and musttail protocol, tuple limits, precise
  analysis preservation and recoverable pipelines.

## M7 — Persistent SSA and integration

**Pending.** Implementation follows the verified M6 exit.

- [ ] Store owned identities, relationships and dependencies. Re-admit live
  observations, edge facts and availability under the current authority.
  Test edits between sessions and ordered partial failure.
- [ ] Re-run downstream pass and compile-fail cases, text and use-list
  comparisons, upstream fixtures and the full release comparison.

## Evidence required at each exit

Run the [handoff commands](ownership-feasibility/handoff.md#follow-up-verification)
plus `--test ownership_boundaries --test forward_references` in llvmkit-ir.
Keep compiler evidence for negative cases. Follow the [paired release protocol](ownership-feasibility.md#acceptance)
with at least 20 matching verified pairs per workload. Investigate a paired
95 percent upper bound above 1.05. Report distributions, allocations,
handle sizes, compilation costs, redundant checks and emitted LLVM behavior.
Require allocation-free fixed-role projections and relationship extraction.

## Historical measurements at `5b59273f`

Unless stated otherwise, the following results describe the reviewed M5 checkpoint over
`fa413c65000d61cd7a7601dcecb448fc6a7f94d2` on x86-64 Linux. The
comparison is the unchanged commit. Reproduce with Rust 1.96.0 and the
LLVM 22.1.4 tools in the [handoff](ownership-feasibility/handoff.md#benchmark-reproduction).
`BASE` and `HEAD_TARGET` below are Cargo target directories. `OUT` is a
scratch directory. `LLVM_BIN` contains the suffixed LLVM programs,
`GNU_TIME` is the GNU time binary and `CPU` selects one logical CPU.

### The unnamed Record case at this gate

[Run the checked example](ownership-implementation/record.rs) as an
external consumer. This is the executable M5 control for the M6 example.
The existing API uses an empty requested name, a const field index,
`typed_load` and `typed_store`. The checked ID lookups use `resolve`.
The earlier implementation used `view` at these two known-local sites.
The static field index does not by itself make the legacy GEP path
infallible. The existing load/store helpers still depend on ordinary
type construction. The address projection here carries the existing
`TypedPointerValue` interpretation. It does not establish new
opaque-pointer evidence.

```sh
review=docs/design/ownership-implementation
compile_probe() {
    target=$1
    shift
    rustc +1.96.0 --edition=2024 -L "dependency=$target/release/deps" \
      --extern "llvmkit_ir=$target/release/libllvmkit_ir.rlib" "$@"
}
compile_probe "$HEAD_TARGET" "$review/record.rs" -o "$OUT/record"
"$OUT/record" > "$OUT/record.ll"
sed -e 's/let function = key$/let function = ir/' \
    -e '/^        \.globals()$/d' \
    -e 's/ir.resolve(function)?/ir.view(function)/' \
    -e 's/append_basic_block(\&mut key, "entry")?/append_basic_block(ir, "entry")/' \
    -e 's/position_at_end(entry)?/position_at_end(entry)/' \
    -e 's/builder.resolve(next)?/builder.view(next)/' "$review/record.rs" > "$OUT/base.rs"
compile_probe "$BASE" "$OUT/base.rs" -o "$OUT/old-record"
"$OUT/old-record" > "$OUT/old-record.ll"
cmp "$OUT/old-record.ll" "$OUT/record.ll"
"$LLVM_BIN/llvm-as-22" -preserve-bc-uselistorder "$OUT/record.ll" -o "$OUT/record.bc"
"$LLVM_BIN/opt-22" -passes=verify -disable-output "$OUT/record.bc"
"$LLVM_BIN/verify-uselistorder-22" "$OUT/record.ll"
```

The two printed modules compared equal. The target accepted the bitcode
and use-list order. The emitted field address remains an
`inbounds nuw` GEP. Its `i32 0, i32 1` indices select the i64 field.
The load, add and both stores are present. The default layout here gives
the alloca alignment 8 and the accesses alignment 4. Inspect the emitted
module with `cat "$OUT/record.ll"`. These are observations about the current
helper and layout, without inferring those flags from a schema.

### Rust and LLVM checks

Use the handoff's CI-compatible sysroot for diagnostic snapshots and its
offline test profile with debug assertions. Some earlier builds used
non-incremental compilation when the scratch disk filled. This departed
from the repository cache policy.
The final workspace run, Clippy and documentation checks used the
default incremental policy. Separate scratch build products were removed
with Cargo before the final run.

```sh
export CARGO_PROFILE_TEST_DEBUG=0
cargo +1.96.0 fmt --all -- --check
cargo +1.96.0 clippy --offline --locked --all-features --workspace --all-targets -- -D warnings
RUSTDOCFLAGS='-D warnings' cargo +1.96.0 doc --offline --locked --all-features --workspace --no-deps
cargo +1.96.0 test --offline --locked --workspace --all-features --doc > "$OUT/doc.log" 2>&1
RUSTC_WRAPPER="$CI_WRAPPER" cargo +1.96.0 test --offline --locked --workspace \
  --all-targets --all-features --no-fail-fast > "$OUT/workspace.log" 2>&1
for log in "$OUT/workspace.log" "$OUT/doc.log"; do
    awk '/^test result: (ok|FAILED)\./ {p+=$4; f+=$6; i+=$8} END {print p,f,i}' "$log"
done
grep -E '^test .*\.\.\. FAILED|^error:' "$OUT/workspace.log"
```

The workspace run reported 3,516 passed, 11 failed and 1 ignored.
This includes the flag-only target, both saved-edge tests, the in-writer
interruption test and the compile-fail checks. The focused publication
and edge run passed all 332 tests. These runs overlap. Doctests reported
57 passed, 0 failed and 8 ignored. Formatting, binary checking, strict
Clippy and rustdoc passed. The failing tests matched the pinned run of
the affected targets. The assertion messages also matched after stripping
the per-test thread ID and backtrace hint. See the [baseline descriptions](ownership-feasibility/handoff.md#workspace-quality-gates).

```sh
cargo +1.96.0 check --offline --locked --workspace --bins
cargo +1.96.0 test --offline --locked --no-fail-fast -p llvmkit-ir --lib \
    --test ownership_boundaries --test block_args --test block_args_terminators \
    --test block_call_typed --test upstream_registry_drift --test ownership_feasibility \
    > "$OUT/focused.log" 2>&1
awk '/^test result: (ok|FAILED)\./ {p+=$4; f+=$6} END {print p,f}' "$OUT/focused.log"
# Run from the pinned source export with its own target directory.
(cd "$PIN" && cargo +1.96.0 test --offline --locked --all-features --no-fail-fast \
    -p llvmkit-asmparser --test parser_auto_upgrade --test parser_eh_funclet \
        --test parser_intrinsics --test parser_modifiers \
    -p llvmkit-ir --test metadata_call --test typed_error_coverage) > "$OUT/baseline.log" 2>&1
diff -u <(grep '\.\.\. FAILED' "$OUT/baseline.log" | sort) \
        <(grep '\.\.\. FAILED' "$OUT/workspace.log" | sort)
```

The [strict optimizer comparison](ownership-feasibility/handoff.md#strict-upstream-optimizer-gate)
uses the handoff fixture runner and the same LLVM 22.1.4 FileCheck binary
for both drivers and the reference run. Set the LLVM library search path
for the downloaded tools before running these comparisons. Build
`upstream-pass-driver` at both revisions and use the pinned LLVM opt as a
control.

```sh
runner=crates/llvmkit-transforms/tests/upstream_pass_parity.py
for target in "$BASE" "$HEAD_TARGET"; do
    python3 "$runner" --optimizer "$target/release/upstream-pass-driver" \
        --filecheck "$FILECHECK" > "$target/strict.log" 2>&1
    tail -1 "$target/strict.log"
done
cmp "$BASE/strict.log" "$HEAD_TARGET/strict.log"
python3 "$runner" --optimizer "$LLVM_BIN/opt-22" --filecheck "$FILECHECK" > "$OUT/llvm.log" 2>&1
tail -1 "$OUT/llvm.log"
```

### Release comparison

The pinned driver and the working driver each passed 11 of 22 strict
fixtures. Their logs compared byte for byte. The reference opt passed
22 of 22. The commands immediately above are the derivation. This leaves
the baseline optimizer failures open.

Compile the handoff harness from each respective source tree, both with
`--cfg scoped`. Build the libraries in release mode with the pinned
lockfile. Here `PIN` is a read-only export of the baseline for measurement.
The [M5 driver](ownership-implementation/measure.py) reuses the original
verification, sampling, bootstrap, fold and memory probes. It changes the
baseline workload names in the scoped comparisons so the operation
sequences match. It leaves the handoff and its original driver untouched.

```sh
harness=docs/design/ownership-feasibility/measure.rs
compile_probe "$BASE" --cfg scoped -C opt-level=1 --crate-name ownership_base \
    "$PIN/$harness" --emit=link,llvm-ir,asm --out-dir "$BASE"
compile_probe "$HEAD_TARGET" --cfg scoped -C opt-level=1 --crate-name ownership_head \
    "$harness" --emit=link,llvm-ir,asm --out-dir "$HEAD_TARGET"
python3 -B "$review/measure.py" "$BASE/ownership_base" "$HEAD_TARGET/ownership_head" \
    "$LLVM_BIN" "$OUT/perf" --cpu "$CPU" --pairs 24 --time "$GNU_TIME" | tee "$OUT/results"
grep 'base/head ms' "$OUT/results"
grep 'allocation calls' "$OUT/results"
```

[Raw paired samples](ownership-implementation/pairs.csv) use nanoseconds.
Times below are medians with inclusive p5–p95 in milliseconds. The last
columns show the median of within-pair ratios and the one-sided 95%
bootstrap upper bound. Lower ratios are faster. These are shared-host
measurements with CPU affinity. The reported series ran after the Cargo
jobs finished. Some individual samples were noisy. Repeat on a dedicated
host before using a small difference to claim a speedup.

| Case | Pinned | Working | Ratio | Upper |
| --- | ---: | ---: | ---: | ---: |
| lifting | 31.01 [30.48–34.01] | 31.69 [31.31–39.51] | 1.0316 | 1.0437 |
| arithmetic | 121.85 [107.26–191.41] | 63.76 [62.83–66.13] | 0.5206 | 0.5777 |
| scoped | 130.89 [110.39–141.88] | 67.17 [65.02–72.72] | 0.5178 | 0.5297 |
| instrument | 99.08 [94.69–107.50] | 84.18 [82.39–89.53] | 0.8579 | 0.8689 |
| scoped-instrument | 104.90 [101.17–112.47] | 90.71 [86.54–136.44] | 0.8637 | 0.8739 |
| clone-loop | 19.71 [19.09–20.65] | 20.19 [19.49–24.78] | 1.0362 | 1.0488 |
| spill-invoke | 18.73 [17.98–22.93] | 18.56 [17.73–24.08] | 1.0098 | 1.0233 |
| warm | 20.89 [20.08–23.35] | 22.31 [21.14–31.54] | 1.0735 | 1.1025 |

| Case | Allocation calls | Peak heap bytes | Peak RSS KiB |
| --- | ---: | ---: | ---: |
| lifting | 453,866 → 444,861 | 27,277 → 28,469 | 6,336 → 6,272 |
| arithmetic | 921,662 → 781,704 | 1,174,358 → 1,239,022 | 7,632 → 8,008 |
| scoped | 921,662 → 781,704 | 1,174,354 → 1,239,018 | 7,720 → 7,828 |
| instrument | 1,060,034 → 923,495 | 291,470 → 306,974 | 6,868 → 6,840 |
| scoped-instrument | 1,060,034 → 923,495 | 291,477 → 306,981 | 6,868 → 7,084 |
| clone-loop | 308,630 → 304,121 | 34,017 → 35,225 | 6,348 → 6,572 |
| spill-invoke | 292,262 → 282,340 | 51,818 → 55,114 | 6,312 → 6,536 |
| warm | 19,212 → 19,015 | 167,785 → 175,153 | 6,460 → 6,680 |

The harness compared emitted text before timing. The assembly, verifier,
use-list and fold probes passed. In particular, a folded constant did
not take the next emitted instruction's name. The lower allocation counts
are compatible with sharing the operand collection in verification. The
wider internal type indices, placement and match state add storage to
arena payloads even in programs without retained targets. Peak heap
increased. A breakdown of the individual costs requires controlled builds.

### Layout and generated code

```sh
compile_probe "$BASE" "$review/sizes.rs" -o "$BASE/sizes"
compile_probe "$HEAD_TARGET" --cfg m5 "$review/sizes.rs" -o "$HEAD_TARGET/sizes"
"$BASE/sizes"
"$HEAD_TARGET/sizes"
for ll in "$BASE/ownership_base.ll" "$HEAD_TARGET/ownership_head.ll"; do
    awk '/^define .*emit_(checked|available)/ {body=1; count=0}
         body && /icmp / {count++}
         body && /^}/ {print count; body=0}' "$ll"
done
stat -c '%s %n' "$BASE/ownership_base" "$HEAD_TARGET/ownership_head" \
    "$BASE/release/libllvmkit_ir.rlib" "$HEAD_TARGET/release/libllvmkit_ir.rlib"
```

The size probe reported unchanged byte sizes for the module (32),
type (16), value, instruction view and static i32 view (24 each),
value ID, static i32 ID and its availability evidence (16 each), and the
ordinary positioned NoFolder builder (48). The new computation target
occupies 56 bytes. These figures describe this compiler and target only.
The harness executables measured 15,357,248 and 15,491,656 bytes. The
release IR libraries measured 57,367,444 and 57,736,060 bytes.

The LLVM IR for `emit_checked` grew from 11 to 24 integer comparisons.
`emit_available` stayed at 6. These counts include control flow beyond
admission and are sensitive to inlining. The first M5 version emitted
two calls to `Context::value_data` for one typed ID. After merging payload
recovery and liveness, the out-of-line integer resolver contains one such
call. The coherence and retirement checks are inlined. Inspect the
resolver body with the command below.

```sh
awk '/^define .*value_id..IntValueId.*15resolve_checked/ {body=1}
     body && /^; call / {print}
     body && /^}/ {body=0}' "$HEAD_TARGET/ownership_head.ll"
```

The sealed lift in `position.rs` uses
`IntValueId::resolve_available` to reconstruct a view from the proven
slot and its type without another owner or dominance check. Residual
placement and interruption checks must remain until the writer itself
excludes their failure. This inspection covers the existing M5 integer
path. Allocation-free classified projection and relationship extraction
still require the M6 tests.

### Investigating the timing outliers

Early M5 runs flagged lifting and loop cloning. The subsequent changes
shared the slot lookup between liveness and ID resolution, reused the
leading PHI scan for argument admission and kept a global metadata visit
word inline. On the final working code, the core lifting and loop cloning
upper bounds were 1.0437 and 1.0488. Warm MemorySSA queries crossed the
threshold at 1.1025. Keep all of these samples, including the slow runs.

Use the [phase controls](ownership-implementation/phases.rs) to separate
construction from repeated verification. Compile each against its own
revision's example sources. The outputs still have to agree and pass the
LLVM checks.

```sh
sed "s|../../../crates/|$PIN/crates/|g" "$review/phases.rs" > "$BASE/phases.rs"
compile_probe "$BASE" -C opt-level=1 "$BASE/phases.rs" -o "$BASE/phases"
compile_probe "$HEAD_TARGET" -C opt-level=1 "$review/phases.rs" -o "$HEAD_TARGET/phases"
python3 -B "$review/measure.py" --phases "$BASE/phases" "$HEAD_TARGET/phases" \
    "$LLVM_BIN" "$OUT/phases" --cpu "$CPU" --pairs 24 --time "$GNU_TIME" | tee "$OUT/controls"
grep 'base/head ms' "$OUT/controls"
```

[Phase samples](ownership-implementation/phase-pairs.csv) follow the same
units, summary and order as the main comparison.

| Timed region | Pinned | Working | Ratio | Upper |
| --- | ---: | ---: | ---: | ---: |
| Lifter through drive, excluding finish | 24.64 [23.61–28.40] | 25.25 [24.87–28.14] | 1.0451 | 1.0547 |
| Reverify the lifted module | 42.27 [40.70–50.60] | 39.87 [38.55–47.52] | 0.9453 | 0.9569 |
| Prepare and verify the loop before cloning | 19.76 [19.21–25.39] | 19.95 [19.38–22.91] | 0.9988 | 1.0184 |
| Reverify the cloned module | 36.66 [35.74–47.72] | 35.06 [34.63–38.18] | 0.9581 | 0.9739 |

A [repeat of the two originally flagged cases](ownership-implementation/repeat.csv)
using the main driver with `--pairs 48 --case lifting --case clone-loop`
gave lifting 1.0282 (upper 1.0416) and cloning 1.0228 (upper 1.0294).
Lifting through drive alone is still close to the threshold and crosses
it on the one-sided bound. The repeated verification controls and the
pre-clone workload remained below it. Multiple changes intervened.
Attributing these timing differences to a single check would require
separate builds.

### Warm MemorySSA investigation

The handoff driver populates the cache once and then times 2,200
`inspect_function` runs. Each walks the same function's blocks and
instructions and calls `MemorySsaRead::access`. The latter delegates to
`MemorySsa::access`, which looks up a position and then a block and an
index. It does not resolve the ID against the arena. A slowdown in this
workload cannot be assigned to a repeated owner check on that lookup.

Repeat the core workload with `--pairs 64 --case warm`. To distinguish
the driver and acquisition cost from traversal and lookup costs, use the
[control program](ownership-implementation/warm.rs). It has one handler
for each cumulative amount of work. The control uses a function pointer
and a smaller binary, so compare each control against its own baseline.
The acquisition row uses 50,000 repetitions to give a measurable interval.
The other controls use 2,200 repetitions each. Ratios are comparable.
Do not subtract the first interval from the other two.

```sh
for target in "$BASE" "$HEAD_TARGET"; do
    compile_probe "$target" -C opt-level=1 "$review/warm.rs" -o "$target/memory-control"
done
python3 -B "$review/measure.py" --memory "$BASE/memory-control" "$HEAD_TARGET/memory-control" \
    "$LLVM_BIN" "$OUT/memory" --cpu "$CPU" --pairs 32 --time "$GNU_TIME" | tee "$OUT/memory-log"
grep 'base/head ms' "$OUT/memory-log"
```

[Core repeat](ownership-implementation/warm.csv) and
[control samples](ownership-implementation/memory.csv) follow the same
units and summary as the release comparison.

| Case | Pinned | Working | Ratio | Upper |
| --- | ---: | ---: | ---: | ---: |
| Core repeat | 20.38 [19.77–22.43] | 21.53 [20.95–23.31] | 1.0515 | 1.0556 |
| Acquire | 11.94 [11.35–12.67] | 12.02 [11.65–12.65] | 1.0176 | 1.0237 |
| Acquire and walk | 7.88 [7.74–9.29] | 8.08 [7.84–9.82] | 1.0125 | 1.0334 |
| Acquire, walk and look up | 18.29 [17.95–21.69] | 22.34 [21.73–25.44] | 1.2165 | 1.2290 |

The 64-pair repeat still crossed 1.05. Acquisition and walking stayed
below the threshold. The difference appeared when adding lookups. The
lookup source in `analysis/memory_ssa.rs` is unchanged. The working
control inlined `MemorySsaRead::access` into `warm::read_memory`, whereas
the pinned control emitted an out-of-line call. The function sizes were
1,054 and 507 bytes respectively.

Check code generation sensitivity with a second control. Introduce one
non-inlined wrapper in the **external probe only**. The measured library
and main workload remain unchanged. Keep the file stem `warm` so that the
symbol filter still applies.

```sh
python3 - "$OUT" <<'PY'
from pathlib import Path
import sys
d = Path(sys.argv[1])
s=Path("docs/design/ownership-implementation/warm.rs").read_text()
s=s.replace('black_box(memory.access(instruction.to_erased().id()));','black_box(lookup(&memory, instruction.to_erased().id()));')
s=s.replace("fn read_memory(", """#[inline(never)]
fn lookup<'r>(
    memory: &'r MemorySsaRead<'_, DynBrand>,
    id: llvmkit_ir::ValueId<DynBrand>,
) -> Option<&'r llvmkit_ir::MemoryAccess<DynBrand>> {
    memory.access(id)
}

fn read_memory(""")
(d/'warm.rs').write_text(s)
PY
for target in "$BASE" "$HEAD_TARGET"; do
    compile_probe "$target" -C opt-level=1 "$OUT/warm.rs" -o "$target/isolated-control"
    for program in "$target"/{memory,isolated}-control; do
        nm -CS "$program" | grep -E 'warm::(lookup|read_memory)|MemorySsaRead.*::access'
        objdump -Cd "$program" | awk '/^[0-9a-f]+ <warm::read_memory>:/ {body=1}
            body && /call/ {print} body && /^$/ {body=0}'
    done
done
python3 -B "$review/measure.py" --memory "$BASE/isolated-control" "$HEAD_TARGET/isolated-control" \
    "$LLVM_BIN" "$OUT/isolated" --cpu "$CPU" --pairs 32 --time "$GNU_TIME" | tee "$OUT/isolated-log"
```

[Wrapper control](ownership-implementation/isolated.csv) with the same
repetitions and matched LLVM output.

| Case | Pinned | Working | Ratio | Upper |
| --- | ---: | ---: | ---: | ---: |
| Acquire | 11.94 [11.52–12.93] | 12.09 [11.70–13.10] | 1.0187 | 1.0445 |
| Acquire and walk | 8.03 [7.86–9.21] | 8.15 [7.92–10.55] | 1.0151 | 1.0265 |
| Acquire, walk and look up | 23.33 [22.90–24.20] | 18.61 [18.22–19.32] | 0.7943 | 0.8010 |

The lookup ratio reversed with this change. Both `read_memory` bodies
were 507 bytes. The pinned wrapper still jumped to a separate access
function and the working wrapper contained the lookup. This is evidence
of sensitivity to generated code. It does not establish a general
performance gain or excuse the regression in the original driver.
The original driver already uses the workspace release setting
`opt-level = 1`. In **both** original binaries the LLVM IR contains
inlined lookup exits and no direct call to `MemorySsaRead::access`.
The control's inlining difference cannot by itself explain the original
slowdown. Keep the original finding open. Recheck after the full migration
on an idle host before selecting a library change.

```sh
for ll in "$BASE/ownership_base.ll" "$HEAD_TARGET/ownership_head.ll"; do
    grep -c 'MemorySsaRead.*6access.*exit' "$ll"
    grep -cE '(call|invoke) .*@.*MemorySsaRead.*6access' "$ll" || true
done
```

### Downstream compilation

[Compiler samples](ownership-implementation/compiler.csv) compare the
handoff harness with the same dependency paths, scoped configuration
and optimization level used above. Compile both with `--crate-name timed`
using the matching example sources. For each of `--emit=metadata` and
`--emit=link` in that order, run six alternating pairs, beginning with the
baseline. Measure the wall time of the pinned rustc binary on one CPU,
including process startup and excluding library builds.

```sh
compiler=$(rustup which --toolchain 1.96.0 rustc)
# Set source to the matching measure.rs and target to its Cargo target directory.
taskset -c "$CPU" "$compiler" --edition=2024 --cfg scoped -C opt-level=1 \
    --crate-name timed -L "dependency=$target/release/deps" \
    --extern "llvmkit_ir=$target/release/libllvmkit_ir.rlib" \
    "$source" --emit="$kind" --out-dir "$target"
python3 - "$review/compiler.csv" <<'PY'
import csv, statistics, sys
with open(sys.argv[1]) as stream:
    rows = list(csv.DictReader(stream))
for kind in ("metadata", "link"):
    print(kind, [round(statistics.median(int(r[k]) for r in rows
        if r["case"] == kind) / 1e6, 2) for k in ("base_ns", "head_ns")])
PY
```

Median metadata-only compilation changed from 115.05 to 118.16 ms and
compile-through-link from 11,349.84 to 11,009.12 ms. These samples followed
the workspace checks on a shared host. They measure a downstream harness
and do not isolate library build time or establish a compiler regression.
