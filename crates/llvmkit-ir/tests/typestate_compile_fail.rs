//! Compile-fail tests for the construction-lifecycle typestates
//! introduced in session T2 (Doctrine D1 -- make invalid states
//! unrepresentable). Each fixture in `tests/compile_fail/` documents
//! the runtime LLVM check it pulls forward to compile time.

/// Mirrors verifier/runtime lifecycle checks by pulling invalid construction
/// lifecycles forward into compile-fail fixtures listed below.
///
/// `t.pass(...)` is registered alongside the `compile_fail` cases so that
/// `trybuild::cargo`'s `if project.has_pass { "build" } else { "check" }`
/// switch runs the whole harness under `cargo build` instead of `cargo
/// check`. This is load-bearing for
/// `extract_value_empty_indices.rs`: its `const { assert!(N > 0) }`
/// (Doctrine D3) is a monomorphisation/codegen-time `E0080` diagnostic
/// that a `cargo check` never reaches (verified empirically: the same
/// fixture reports "succeeded" under `check` and fails correctly under
/// `build`), so without a `pass` case that fixture would silently never
/// fail to compile.
#[test]
fn typestate_compile_fail() {
    let t = trybuild::TestCases::new();
    // Relies on the unblessed `has_pass` workaround (dtolnay/trybuild#258); re-verify this still forces `cargo build` mode after any trybuild version bump.
    t.pass("tests/compile_fail/extract_value_dyn_empty_slice_compiles.rs");
    // Cycle B (no-silent-erasure) strict cut: the erased-signature +
    // typed-return `add_function::<R>` constructor is deleted from the
    // public surface; this lock pins its absence (E0599).
    t.compile_fail("tests/compile_fail/add_function_removed.rs");
    t.compile_fail("tests/compile_fail/downstream_return_conversion.rs");
    t.compile_fail("tests/compile_fail/call_edit_during_position.rs");
    t.compile_fail("tests/compile_fail/metadata_replacement_requires_layout.rs");
    t.compile_fail("tests/compile_fail/position_at_end_terminated_block.rs");
    // Cycle E: the *linearity* half of "one terminator per block", which the
    // fixture above does not cover. `position_at_end_terminated_block` proves a
    // `Terminated` BLOCK cannot be re-positioned into; this proves the BUILDER
    // is gone, because every terminator-emitting build takes `self` by value.
    // Primary error is rustc's stable `E0382`.
    t.compile_fail("tests/compile_fail/builder_cannot_terminate_twice.rs");
    // A builder holds the module's `LayoutToken` `&mut` while it lives, so a
    // second builder over the same module cannot be minted beside it. Primary
    // error is rustc's stable `E0499`.
    t.compile_fail("tests/compile_fail/second_builder_while_first_lives.rs");
    // Erasing an instruction takes the `LayoutToken` `&mut` a live builder
    // holds, so a builder's anchor cannot be erased under it. Primary error is
    // rustc's stable `E0499`.
    t.compile_fail("tests/compile_fail/erase_anchor_while_builder_lives.rs");
    t.compile_fail("tests/compile_fail/rewrite_during_position.rs");
    t.compile_fail("tests/compile_fail/global_edit_during_position.rs");
    t.compile_fail("tests/compile_fail/fold_during_position.rs");
    t.compile_fail("tests/compile_fail/pass_builder_cannot_declare_global_string.rs");
    t.compile_fail("tests/compile_fail/pass_builder_cannot_append_phi_input.rs");
    t.compile_fail("tests/compile_fail/block_snapshot_requires_admission.rs");
    t.compile_fail("tests/compile_fail/function_snapshot_requires_admission.rs");
    t.compile_fail("tests/compile_fail/pass_builder_cannot_declare_intrinsic.rs");
    t.compile_fail("tests/compile_fail/function_declaration_during_position.rs");
    t.compile_fail("tests/compile_fail/pass_global_edit_during_patch.rs");
    t.compile_fail("tests/compile_fail/rename_during_position.rs");
    t.compile_fail("tests/compile_fail/readonly_constant_users.rs");
    t.compile_fail("tests/compile_fail/type_edit_during_position.rs");
    t.compile_fail("tests/compile_fail/read_cannot_declare_signature_types.rs");
    t.compile_fail("tests/compile_fail/constant_writer_exclusion.rs");
    t.compile_fail("tests/compile_fail/symbol_delta_is_not_a_literal.rs");
    t.compile_fail("tests/compile_fail/constant_lift_is_sealed.rs");
    // A module pass's function cursor lends one mutator at a time, so it
    // cannot hold two (each could hand out a builder). Primary error is
    // rustc's stable `E0499`.
    t.compile_fail("tests/compile_fail/module_pass_holds_one_function_mutator.rs");
    // `position_at_end` is unchecked only on a `UniqueBrand` module, so a
    // `Module::dynamic` builder cannot take a block unchecked. Primary error
    // is `E0277` with `UniqueBrand`'s own `on_unimplemented` message.
    t.compile_fail("tests/compile_fail/position_at_end_needs_a_unique_brand.rs");
    // The reshape cursor lends one mutator at a time too. Primary error is
    // rustc's stable `E0499`.
    t.compile_fail("tests/compile_fail/module_pass_holds_one_reshape_mutator.rs");
    // A pass's lent builder is not `Terminating`, at any rung, so the
    // terminator builds are absent. Primary error is rustc's stable `E0599`.
    t.compile_fail("tests/compile_fail/pass_builder_cannot_terminate.rs");
    // Where code names the bound itself, a lent builder fails it with
    // `Terminating`'s own `on_unimplemented` message (`E0277`).
    t.compile_fail("tests/compile_fail/terminating_bound_names_its_rule.rs");
    // A pass's lent builder is not `Repositionable`, at any rung. Primary
    // error is `E0277` with `Repositionable`'s own `on_unimplemented` message.
    t.compile_fail("tests/compile_fail/pass_builder_cannot_reposition.rs");
    // A pass's lent builder borrows its context `&mut`, so the context
    // cannot erase its anchor under it. Primary error is rustc's stable
    // `E0502`.
    t.compile_fail("tests/compile_fail/pass_builder_holds_its_context.rs");
    t.compile_fail("tests/compile_fail/availability_requires_its_position.rs");
    t.compile_fail("tests/compile_fail/available_cannot_escape.rs");
    t.compile_fail("tests/compile_fail/protected_stack_field_evidence.rs");
    t.compile_fail("tests/compile_fail/available_proof_cannot_be_forged.rs");
    t.compile_fail("tests/compile_fail/available_width_cannot_change.rs");
    t.compile_fail("tests/compile_fail/protected_position_refuses_erased_emission.rs");
    t.compile_fail("tests/compile_fail/protected_position_refuses_derived_fields.rs");
    t.compile_fail("tests/compile_fail/instruction_metadata_requires_releasing_analysis.rs");
    t.compile_fail("tests/compile_fail/protected_position_views_are_read_only.rs");
    t.compile_fail("tests/compile_fail/protected_availability_requires_typed_value.rs");
    t.compile_fail("tests/compile_fail/memory_ssa_rejects_another_function_scope.rs");
    // An unpositioned builder has no insert point to save, so a snapshot
    // always names a block. Primary error is rustc's stable `E0277`, the
    // unmet `S::Place: InsertionPlace` bound.
    t.compile_fail("tests/compile_fail/save_insert_point_unpositioned.rs");
    t.compile_fail("tests/compile_fail/retained_unterminated_block_cannot_reposition.rs");
    t.compile_fail("tests/compile_fail/terminated_block_cannot_start_cursor.rs");
    // Slice 7 "the break": the raw typed-phi builders and the open-phi
    // `add_incoming`/`finish` mutators are `pub(crate)`, so block arguments
    // (`append_block_with_params` + `*_with_args`) are the ONLY public
    // phi-authoring surface. This replaces the three former phi-typestate
    // fixtures (add-after-finish / retained-open / reopen-through-kind): once
    // the raw builders are unnameable, an external caller cannot even construct
    // the Open phi those fixtures needed, so the load-bearing guarantee is now
    // that the builder itself cannot be named.
    t.compile_fail("tests/compile_fail/raw_phi_builder_is_unnameable.rs");
    t.compile_fail("tests/compile_fail/global_id_cannot_be_a_phi_result.rs");
    t.compile_fail("tests/compile_fail/cfg_block_reserved_for_one_terminator.rs");
    t.compile_fail("tests/compile_fail/cfg_replacement_requires_a_terminator_witness.rs");
    t.compile_fail("tests/compile_fail/cfg_split_requires_the_right_terminator_and_constant.rs");
    t.compile_fail("tests/compile_fail/clone_requires_a_computation_witness.rs");
    t.compile_fail("tests/compile_fail/retained_open_switch_cannot_add_after_finish.rs");
    t.compile_fail("tests/compile_fail/open_switch_borrows_layout.rs");
    t.compile_fail("tests/compile_fail/retained_open_indirectbr_cannot_add_after_finish.rs");
    t.compile_fail("tests/compile_fail/retained_open_landingpad_cannot_add_after_finish.rs");
    t.compile_fail("tests/compile_fail/retained_open_catchswitch_cannot_add_after_finish.rs");
    t.compile_fail("tests/compile_fail/finished_switch_cannot_reopen_through_terminator_kind.rs");
    t.compile_fail(
        "tests/compile_fail/finished_landingpad_cannot_reopen_through_instruction_kind.rs",
    );
    t.compile_fail("tests/compile_fail/per_opcode_handle_cannot_mint_instruction.rs");
    t.compile_fail("tests/compile_fail/classified_integer_instruction_contract.rs");
    t.compile_fail("tests/compile_fail/unclassified_instruction_has_no_operand_route.rs");
    t.compile_fail("tests/compile_fail/dynamic_vector_element_cannot_forge_static_layout.rs");
    t.compile_fail("tests/compile_fail/value_cannot_mint_instruction_lifecycle.rs");
    t.compile_fail("tests/compile_fail/block_terminator_view_cannot_erase.rs");
    t.compile_fail("tests/compile_fail/reshape_stale_cfg_analysis_across_edit.rs");
    t.compile_fail("tests/compile_fail/atomicrmw_set_value_requires_token.rs");
    t.compile_fail("tests/compile_fail/patchbody_cannot_erase_terminator.rs");
    t.compile_fail("tests/compile_fail/call_void_no_return_accessor.rs");
    t.compile_fail("tests/compile_fail/typed_function_params_reject_wrong_binding.rs");
    t.compile_fail("tests/compile_fail/typed_function_params_require_facade.rs");
    t.compile_fail("tests/compile_fail/typed_function_params_token_cannot_escape.rs");
    t.compile_fail("tests/compile_fail/typed_witness_cannot_change_schema.rs");
    t.compile_fail("tests/compile_fail/set_struct_body_twice.rs");
    t.compile_fail("tests/compile_fail/ir_struct_tuple_shape.rs");
    t.compile_fail("tests/compile_fail/ir_struct_generics.rs");
    t.compile_fail("tests/compile_fail/ir_struct_unknown_attribute.rs");
    t.compile_fail("tests/compile_fail/ir_struct_accessor_type_mismatch.rs");
    t.compile_fail("tests/compile_fail/ir_struct_cross_module_brand.rs");
    t.compile_fail("tests/compile_fail/ir_struct_try_from_cross_module_brand.rs");
    // A derived schema names its struct: an empty `name` is the derive's error.
    t.compile_fail("tests/compile_fail/ir_struct_empty_name.rs");
    // A field kind's `Layout` is a sealed `FieldLayout`, or it does not compile.
    t.compile_fail("tests/compile_fail/field_layout_not_a_layout.rs");
    // A hand-written schema's empty `NAME` is a const-evaluation error when its
    // type is minted (needs this harness's build mode).
    t.compile_fail("tests/compile_fail/schema_name_empty.rs");
    // A derived field reads without `?` on a `UniqueBrand` module only, and
    // through llvmkit's own folders only.
    t.compile_fail("tests/compile_fail/field_read_on_dyn_brand.rs");
    t.compile_fail("tests/compile_fail/field_read_with_custom_folder.rs");
    // A build without `?` takes view handles of the field's own type only:
    // no `SpaceDyn` pointer for a `Ptr` field, no storable id.
    t.compile_fail("tests/compile_fail/build_with_dyn_pointer.rs");
    t.compile_fail("tests/compile_fail/try_build_with_dyn_pointer.rs");
    t.compile_fail("tests/compile_fail/type_size_has_no_order.rs");
    t.compile_fail("tests/compile_fail/bit_size_is_not_a_byte_extent.rs");
    t.compile_fail("tests/compile_fail/data_layout_takes_an_address_space.rs");
    t.compile_fail("tests/compile_fail/build_with_id.rs");
    t.compile_fail("tests/compile_fail/typed_pointer_is_not_an_ir_type.rs");
    t.compile_fail("tests/compile_fail/cross_module_value_brand.rs");
    t.compile_fail("tests/compile_fail/cross_module_global_initializer_brand.rs");
    t.compile_fail("tests/compile_fail/cross_module_branch_target.rs");
    t.compile_fail("tests/compile_fail/cross_module_select_arm.rs");
    t.compile_fail("tests/compile_fail/custom_folder_wrong_brand.rs");
    t.compile_fail("tests/compile_fail/function_analysis_wrong_brand.rs");
    t.compile_fail("tests/compile_fail/module_analysis_readonly_globals.rs");
    t.compile_fail("tests/compile_fail/verified_module_core_escape.rs");
    t.compile_fail("tests/compile_fail/unverified_module_no_deref_core.rs");
    t.compile_fail("tests/compile_fail/saved_function_handle_requires_unverified_token.rs");
    t.compile_fail("tests/compile_fail/saved_global_handle_requires_unverified_token.rs");
    t.compile_fail("tests/compile_fail/intrinsic_id_raw_constructor_private.rs");
    // Error-surface cleanup Task 24 (D7): a handle's bare arena slot has no
    // public route out — the removed accessors (`E0599`), the crate-private
    // `TypeSlot`, and the sealed dominator-block method, which a bound on the
    // public trait would otherwise reach (`E0061`).
    t.compile_fail("tests/compile_fail/handle_slot_accessors_removed.rs");
    t.compile_fail("tests/compile_fail/dominator_block_slot_is_crate_only.rs");
    // Task 24 fix round 1 (D7): `ValueSlot` is crate-private too, and the
    // hidden `CallArgs::lower` hands its slots back opaque.
    t.compile_fail("tests/compile_fail/value_slot_is_crate_private.rs");
    // Task 24 (D1): the insert and move entries take a `PlacedInstruction`,
    // so an instruction that was never in a block cannot reach them.
    t.compile_fail("tests/compile_fail/position_before_needs_a_placed_instruction.rs");
    // Task 24 fix round 2 (D7): a function pass's report keeps its brand.
    t.compile_fail("tests/compile_fail/fn_report_keeps_its_brand.rs");
    t.compile_fail("tests/compile_fail/binary_folder_rejects_non_binary_intrinsic.rs");
    t.compile_fail("tests/compile_fail/default_pipeline_o2_not_supported.rs");
    t.compile_fail("tests/compile_fail/module_pipeline_step_rejects_raw_string.rs");
    t.compile_fail("tests/compile_fail/select_arm_forge.rs");
    t.compile_fail("tests/compile_fail/folder_typed_wrong_width.rs");
    // Slice 5: typed vector ops make element/length mismatches compile errors.
    t.compile_fail("tests/compile_fail/vec_binop_length_mismatch.rs");
    t.compile_fail("tests/compile_fail/vec_binop_element_mismatch.rs");
    t.compile_fail("tests/compile_fail/vec_insert_wrong_element.rs");
    // `VectorType::of` takes only a `VectorElement`: a `void` element is E0277.
    t.compile_fail("tests/compile_fail/vector_of_void_element.rs");
    // `lanes::<0>()` is a const-evaluation error (needs this harness's build mode).
    t.compile_fail("tests/compile_fail/lanes_zero.rs");
    // `Len<0>`'s `STATIC_LEN` goes through `lanes`, so it fails the same way.
    t.compile_fail("tests/compile_fail/len_zero_static_len.rs");
    // `ArrayType::of` takes only an `ArrayElement`: a `label` element is E0277.
    t.compile_fail("tests/compile_fail/array_of_label_element.rs");
    // A `select` takes one arm type: address spaces 0 and 1 cannot be its arms.
    t.compile_fail("tests/compile_fail/pointer_select_mixed_spaces.rs");
    // A pointer comparison takes one address space for both operands.
    t.compile_fail("tests/compile_fail/pointer_cmp_mixed_spaces.rs");
    // A pointer variable takes values in its own address space only.
    t.compile_fail("tests/compile_fail/pointer_var_def_wrong_space.rs");
    // `DynBrand` names many live modules, so it is no `UniqueBrand`.
    t.compile_fail("tests/compile_fail/dyn_brand_is_not_unique.rs");
    // `ptr_type(n)` is `SpaceDyn`, never silently a `Space<0>` type.
    t.compile_fail("tests/compile_fail/dyn_pointer_where_static_required.rs");
    // Slice 6: typed array ops make wrong-element inserts compile errors.
    t.compile_fail("tests/compile_fail/array_insert_wrong_element.rs");
    t.compile_fail("tests/compile_fail/typed_gep_bad_index.rs");
    t.compile_fail("tests/compile_fail/gep_vector_result_is_not_address.rs");
    t.compile_fail("tests/compile_fail/field_selector_wrong_schema_or_index.rs");
    t.compile_fail("tests/compile_fail/access_schema_boundary.rs");
    t.compile_fail("tests/compile_fail/field_literal_boundary.rs");
    t.compile_fail("tests/compile_fail/fp_ext_equal_width.rs");
    t.compile_fail("tests/compile_fail/extract_value_empty_indices.rs");
    t.compile_fail("tests/compile_fail/typed_call_wrong_arity.rs");
    t.compile_fail("tests/compile_fail/typed_call_wrong_arg_type.rs");
    t.compile_fail("tests/compile_fail/typed_call_wrong_arg_type_lifted.rs");
    t.compile_fail("tests/compile_fail/typed_call_void_result_use.rs");
    t.compile_fail("tests/compile_fail/typed_call_cross_module_arg.rs");
    // 0.0.4 cycle D1 (`SsaBuilder` converges on the cursor model):
    // three former fixtures here — `ssa_def_unpositioned`,
    // `ssa_finish_positioned`, `ssa_use_after_terminator` — proved the SSA
    // layer's `Unpositioned`/`Positioned` type-state, which cycle D
    // *deliberately retired* in favour of a cursor held as data. Blessing their
    // `.stderr` was not an option (the code they contain now compiles), and
    // migrating their sources would have left them proving nothing, so they
    // were deleted and replaced by runtime locks on the errors that took over:
    // `unpositioned_def_is_a_typed_runtime_error`,
    // `second_terminator_on_a_finished_block_is_unpositioned` and
    // `finish_while_positioned_names_the_open_block` in `tests/ssa_builder.rs`.
    // The two fixtures below survive untouched in doctrine: neither concerns
    // positioning, and both still fail for exactly the same reason (an
    // unsatisfied `IntoIntValue<i32>` / `IntoReturnValue<()>` bound) — only the
    // `note: required by a bound in ...` line moved, since the methods now live
    // in an impl block without the `Positioned` parameter.
    t.compile_fail("tests/compile_fail/ssa_def_wrong_width.rs");
    t.compile_fail("tests/compile_fail/ssa_ret_value_in_void_fn.rs");
    // capability-graded pass API capability-rung locks (Task 9). Each proves a rung guarantee
    // whose primary error is one of OUR OWN stable messages (an `E0599`
    // absent-method, a `#[diagnostic::on_unimplemented]`, or a `syn::Error`),
    // which do not drift across rustc versions.
    t.compile_fail("tests/compile_fail/inspect_pass_cannot_mutate.rs");
    t.compile_fail("tests/compile_fail/undeclared_analysis_in_pass_body.rs");
    t.compile_fail("tests/compile_fail/mutating_pass_cannot_enter_readonly_dyn.rs");
    t.compile_fail("tests/compile_fail/function_pass_wrong_level_access.rs");
    t.compile_fail("tests/compile_fail/claim_preserved_after_mutate.rs");
    // Only the driver may combine a shared module, subject and analysis managers.
    t.compile_fail("tests/compile_fail/pass_editors_require_context.rs");
    t.compile_fail("tests/compile_fail/one_live_worklist.rs");
    t.compile_fail("tests/compile_fail/function_dispatch_requires_driver.rs");
    t.compile_fail("tests/compile_fail/module_dispatch_requires_driver.rs");
    // Cycle D slice D.2 (rung honesty, module surface): the module's
    // *declaration* capability (`&Module<Unverified>`, carrying `add_global` /
    // `add_function_dyn` / `set_struct_body`) is `pub(crate)` on the function
    // rungs, so a `PatchBody` pass cannot mutate the module structurally and
    // still report the body-level preservation floor. Type construction — which
    // only interns into the context and invalidates nothing — stays reachable
    // through the read-only `FnPatch::module` view, so the fixture proves a
    // *boundary*, not a blanket ban: its first statement compiles and its second
    // does not. Primary error is rustc's stable `E0624` privacy diagnostic.
    t.compile_fail("tests/compile_fail/function_rung_cannot_declare_globals.rs");
    // Slice 2 (typed terminator edit handles): the handle *type* fixes which
    // edge ops exist, so a structurally-invalid CFG edge edit is a compile
    // error. Each fixture's primary error is one of OUR OWN stable messages —
    // an `E0599` absent-method (no `remove_*` where an edge is not removable)
    // or an `E0382` use-after-move (a `cond_br` collapse consumes the handle) —
    // which do not drift across rustc versions.
    t.compile_fail("tests/compile_fail/invoke_edit_has_no_remove.rs");
    t.compile_fail("tests/compile_fail/callbr_edit_has_no_remove.rs");
    t.compile_fail("tests/compile_fail/uncond_br_edit_has_no_remove.rs");
    t.compile_fail("tests/compile_fail/switch_edit_has_no_remove_default.rs");
    t.compile_fail("tests/compile_fail/cond_br_edit_remove_consumes.rs");
    t.compile_fail("tests/compile_fail/one_live_terminator_edit.rs");
    // BP Slice 3 (typed `BlockCall` edge): `BasicBlockLabel::call` carries a
    // `CallArgs<Params>` bound, so seeding a typed block's head-phis with the
    // wrong arity or a wrong-typed argument is a compile error. Each fixture's
    // primary error is one of OUR OWN stable messages — `CallArgs`'s
    // `#[diagnostic::on_unimplemented]` (wrong arity) or the root
    // `IntoIntValue<i32>` trait bound (wrong lifted type) — which do not drift
    // across rustc versions.
    t.compile_fail("tests/compile_fail/block_call_wrong_arity.rs");
    t.compile_fail("tests/compile_fail/block_call_wrong_arg_type.rs");
    // OP Slice 1 (typed `SwitchInst<W>`): `switch` pins the
    // condition width `W`, so `SwitchInst::add_case` carries an
    // `IntoIntValue<'ctx, W, B>` bound and a wrong-width case value is a
    // compile error. The primary error is our own `IntoIntValue<'_, i32, _>`
    // trait bound, stable across rustc versions. The `_value_handle` companion
    // passes an already-materialised `IntValue<i64>` handle (which IS `IsValue`
    // but is NOT `IntoIntValue<'_, i32, _>`) to prove the width bound
    // *specifically* — it would compile under a hypothetical `IsValue` bound.
    t.compile_fail("tests/compile_fail/switch_case_wrong_width.rs");
    t.compile_fail("tests/compile_fail/switch_case_wrong_width_value_handle.rs");
    // OP Slice 2 (typed `indirectbr` address): `indirectbr` binds the
    // address by `IntoPointerValue<'ctx, B>`, so a typed non-pointer value
    // handle (an `IntValue<i32>`) is a compile error — the pointer-ness check
    // moves from `verify()` to build/compile time. The primary error is our
    // own `IntoPointerValue` trait bound, stable across rustc versions.
    t.compile_fail("tests/compile_fail/indirectbr_non_pointer_address.rs");
    // 0.0.4 cycle A slice A4 (no-silent-erasure at operand positions):
    // the three typed value ids lift into their handle via `IntoIntValue` &c,
    // but the *erased* `ValueId` deliberately does not — erased -> typed must
    // be spelled with `try_view`, never lifted implicitly. The primary error
    // is our own unsatisfied `IntoIntValue` trait bound, stable across rustc
    // versions (`B` is pinned by the argument brand, so no incidental
    // inference failure masks it).
    t.compile_fail("tests/compile_fail/erased_id_not_int_operand.rs");
    // 0.0.4 cycle C4 (owned modules, branded by type): two *named* brands
    // separate two modules statically, so a storable id minted by one is not
    // even the right type to hand to the other's resolver. The compile-time
    // twin of `module_ownership.rs`'s stale-generation test, which locks the
    // runtime half for two generations of the *same* brand.
    t.compile_fail("tests/compile_fail/block_declaration_during_position.rs");
    t.compile_fail("tests/compile_fail/cross_named_brand_id_view.rs");
    // 0.0.4 polish freeze: the same law, now reaching the *metadata* currency.
    // A metadata handle used to be a bare arena index with neither a brand nor
    // a `ModuleId` tag, so one module's node could be attached to another and
    // silently mis-resolve. `MetadataId<B>` carries both; two named brands make
    // the mix-up a type error, and `module_ownership.rs` locks the runtime tag
    // for the same-brand / `DynBrand` case.
    t.compile_fail("tests/compile_fail/cross_module_metadata_attachment.rs");
    // W6: the same law for the *named*-metadata currency. A named-metadata
    // handle used to be a bare `usize` list index carrying neither a brand nor
    // a `ModuleId` tag; `NamedMetadataId<B>` carries both, so two named brands
    // make the mix-up a type error, and `module_ownership.rs` locks the
    // runtime tag for the same-brand / `DynBrand` case.
    t.compile_fail("tests/compile_fail/cross_module_named_metadata_id.rs");
    // Pins the premise of the `Send` compile-assert in `module_ownership.rs`:
    // the brand type used there really is `!Send`, so asserting that
    // `Module<NotSendBrand, S>: Send` is not vacuous.
    t.compile_fail("tests/compile_fail/not_send_brand_is_really_not_send.rs");
    // Bare brands (0.0.4 freeze): `#[derive(Branded)]` emits `impl Copy`
    // without inferred bounds, but the compiler still checks the fields —
    // a non-`Copy` field under the default full-six request is `E0204`,
    // never a silently wrong `Copy`.
    t.compile_fail("tests/compile_fail/branded_copy_needs_copy_fields.rs");
    // W11a: the ordering pair is opt-in, and `Ord: Eq + PartialOrd` is a
    // supertrait chain the derive checks in the attribute rather than leaving
    // for the first `a < b` to discover somewhere else entirely.
    t.compile_fail("tests/compile_fail/branded_ord_needs_eq_and_partial_ord.rs");
    // Cycle E: a module is an owned value that can be dropped, so a borrowing
    // handle minted from it cannot outlive it (`E0597`). The compile-time law
    // that makes the storable id family necessary rather than merely
    // convenient — the `.id()` form of the same program compiles, which is why
    // a stale *id* is a run-time rejection (`module_ownership.rs`) while a
    // stale *view* cannot be constructed at all.
    t.compile_fail("tests/compile_fail/view_cannot_outlive_its_module.rs");
    // Cycle E: instruction metadata was the one mutator that took no
    // `&Module<B, Unverified>` token, so a `Verified` module's printed IR could
    // be changed through a read-only `InstructionView` — and an `Inspect`-rung
    // pass, which holds only views, could rewrite `!dbg` while the driver
    // reported everything preserved. The token is now required, matching the
    // metadata setters on `FunctionValue`/`GlobalVariable` and `set_name`.
    t.compile_fail("tests/compile_fail/verified_module_metadata_is_immutable.rs");
    t.compile_fail("tests/compile_fail/verified_module_cannot_mint_a_schema_struct.rs");
    t.compile_fail("tests/compile_fail/verified_module_cannot_create_an_identified_struct.rs");
    t.compile_fail("tests/compile_fail/address_space_past_24_bits.rs");
    // Capability typestate (D1, D8): a verified module's value is `ReadOnly`,
    // and a `ReadOnly` handle has no setter — even beside a second module's
    // mutation token of the same brand, which the run-time id check alone
    // used to stand between.
    t.compile_fail("tests/compile_fail/verified_value_cannot_be_renamed.rs");
    // `sort_use_list` takes no token at all, so the capability bound is its
    // only guard: without it a verified module's use-list order could be
    // rewritten after `verify()`.
    t.compile_fail("tests/compile_fail/verified_value_use_list_is_immutable.rs");
    // The same law on a global (Task 25's stop condition): a second
    // unverified module's token of the shared `DynBrand` used to unlock a
    // verified module's global; a verified module's global is `ReadOnly`.
    t.compile_fail("tests/compile_fail/verified_global_cannot_be_mutated.rs");
    // Blocks and instructions carry the capability too: an instruction view a
    // verified module mints is `ReadOnly`, so `set_metadata` is refused by the
    // view's own capability, not by which module's token is offered.
    t.compile_fail("tests/compile_fail/verified_instruction_metadata_is_read_only.rs");
    // A layout token cannot upgrade the capability of a verified PHI.
    t.compile_fail("tests/compile_fail/verified_phi_fast_math_flags_are_immutable.rs");
    // A `ReadOnly` route never reaches a mutator, not even through a function:
    // a verified call's callee, its entry block and an instruction there must
    // not come back `Mutable`.
    t.compile_fail("tests/compile_fail/return_narrowing_preserves_read_only.rs");
    t.compile_fail("tests/compile_fail/verified_call_callee_is_not_a_mutable_route.rs");
    // The same through an argument: `Argument::parent_function` keeps the
    // argument's capability, so an operand that is an argument does not lead
    // back to `Mutable` blocks.
    t.compile_fail(
        "tests/compile_fail/verified_argument_parent_function_is_not_a_mutable_route.rs",
    );
    // A verified module's blocks are `ReadOnly`: every block mutator, inherent
    // or through `SetName`, and a setter on the block's parent function.
    t.compile_fail("tests/compile_fail/verified_block_is_read_only.rs");
    // The instruction mutators whose bodies need no `Mutable` reference have
    // only their `C: CanMutate` bound between a `ReadOnly` handle and the
    // module; this fixture is what fails if one of those bounds goes.
    t.compile_fail("tests/compile_fail/verified_instruction_mutators_are_read_only.rs");
    // The mutators whose bodies do need the `Mutable` reference their bound
    // licenses: dropping such a bound alone breaks the build, so each of these
    // fixtures is what fails if the bound goes and the body is routed around it.
    t.compile_fail("tests/compile_fail/verified_block_label_call_is_read_only.rs");
    t.compile_fail("tests/compile_fail/verified_instruction_name_is_read_only.rs");
    t.compile_fail("tests/compile_fail/verified_phi_incoming_removal_is_read_only.rs");
    t.compile_fail("tests/compile_fail/verified_call_operand_bundles_are_read_only.rs");
    // The trait forms of those mutators, `SetName` and `CallBase`, are
    // implemented only where `C: CanMutate`. Their bodies call the bounded
    // inherent methods, so widening an impl alone breaks the build; these
    // fixtures call the trait methods themselves, so each is what fails if an
    // impl is widened and its bodies are routed around the inherent methods.
    t.compile_fail("tests/compile_fail/verified_instruction_set_name_trait_is_read_only.rs");
    t.compile_fail("tests/compile_fail/verified_call_base_trait_is_read_only.rs");
    // The same law for the value handles' `SetName` impls: one handle per
    // impl, a macro's handle standing for every handle the macro declares.
    t.compile_fail("tests/compile_fail/verified_value_set_name_trait_is_read_only.rs");
}

/// llvmkit-specific ownership and lifetime checks for
/// `llvm/lib/Analysis/MemoryLocation.cpp::MemoryLocation::getOrNone`.
#[test]
fn memory_read_compile_fail() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/compile_fail/memory_instruction_wrong_brand.rs");
    t.compile_fail("tests/compile_fail/memory_instruction_unverified.rs");
    t.compile_fail("tests/compile_fail/memory_location_across_unverify.rs");
    t.compile_fail("tests/compile_fail/alias_results_across_unverify.rs");
}

/// llvmkit-specific pass input scope and lifetime checks anchored at
/// `llvm/include/llvm/IR/PassManager.h::AnalysisManager::getResult`.
#[test]
fn handler_compile_fail() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/compile_fail/handler_read_cannot_return_analysis.rs");
    t.compile_fail("tests/compile_fail/handler_read_cannot_return_alias_results.rs");
    t.compile_fail("tests/compile_fail/alias_results_cannot_outlive_globals_mod_ref.rs");
    t.compile_fail("tests/compile_fail/handler_read_cannot_return_memory_ssa.rs");
    t.compile_fail("tests/compile_fail/handler_read_cannot_return_forward_idf.rs");
    t.compile_fail("tests/compile_fail/handler_read_cannot_return_verified_read.rs");
    t.compile_fail("tests/compile_fail/manager_result_cannot_cross_unverify.rs");
    t.compile_fail("tests/compile_fail/handler_inspect_cannot_request_editor.rs");
    t.compile_fail("tests/compile_fail/handler_function_cannot_request_module_input.rs");
    t.compile_fail("tests/compile_fail/handler_read_only_module_cannot_edit.rs");
    t.compile_fail("tests/compile_fail/module_analysis_wrong_brand.rs");
}

/// llvmkit-specific separation of provider queries and registration. The
/// closest LLVM APIs are `AnalysisManager::registerPass` and `getResult`
/// in `llvm/include/llvm/IR/PassManager.h`.
#[test]
fn analysis_provider_compile_fail() {
    let tests = trybuild::TestCases::new();
    tests.compile_fail("tests/compile_fail/function_provider_cannot_register.rs");
    tests.compile_fail("tests/compile_fail/module_provider_cannot_register.rs");
    tests.compile_fail("tests/compile_fail/bundle_registration_requires_owner.rs");
    tests.compile_fail("tests/compile_fail/prefetch_cannot_replace_provider.rs");
}
