# Where publication starts

[Index](README.md) · [Interpretation and limitations](publication.md)

At LLVMKit source `e9b0f0af` run `python3 gates.py` in this directory.
The table and counts are its stdout. Function labels use the latest
lexical function header. Follow each link to inspect the actual call.
The dispatch row is a delegation. The constant user route has a separate
interruption marker.

| Family | Start | Enclosing source location |
| --- | --- | --- |
| Edits | begin_semantic_edit | [`analysis/demanded_bits.rs → simplify_demanded_bits_iteration`](../../../../../../crates/llvmkit-ir/src/analysis/demanded_bits.rs) |
| Edits | begin_semantic_edit | [`analysis/demanded_bits.rs → simplify_demanded_bits_iteration`](../../../../../../crates/llvmkit-ir/src/analysis/demanded_bits.rs) |
| Edits | begin_semantic_edit | [`analysis/demanded_bits.rs → mark_non_negative_zext`](../../../../../../crates/llvmkit-ir/src/analysis/demanded_bits.rs) |
| Edits | begin_semantic_edit | [`analysis/demanded_bits.rs → replace_instruction_operand`](../../../../../../crates/llvmkit-ir/src/analysis/demanded_bits.rs) |
| References | begin_semantic_edit | [`auto_upgrade.rs → upgrade_tbaa`](../../../../../../crates/llvmkit-ir/src/auto_upgrade.rs) |
| Structure | begin_publication | [`basic_block.rs → create_orphan`](../../../../../../crates/llvmkit-ir/src/basic_block.rs) |
| Structure | begin_semantic_edit | [`basic_block.rs → splice_into`](../../../../../../crates/llvmkit-ir/src/basic_block.rs) |
| Structure | begin_publication | [`basic_block.rs → split_at_in`](../../../../../../crates/llvmkit-ir/src/basic_block.rs) |
| Structure | begin_semantic_edit | [`basic_block.rs → split_before`](../../../../../../crates/llvmkit-ir/src/basic_block.rs) |
| Structure | begin_publication | [`cfg_edit_plan.rs → apply`](../../../../../../crates/llvmkit-ir/src/cfg_edit_plan.rs) |
| References | begin_semantic_edit | [`constants.rs → forward_ref_value_placeholder`](../../../../../../crates/llvmkit-ir/src/constants.rs) |
| References | begin_semantic_edit | [`constants.rs → replace_placeholder_uses_with`](../../../../../../crates/llvmkit-ir/src/constants.rs) |
| Declarations | begin_publication | [`function.rs → publish`](../../../../../../crates/llvmkit-ir/src/function.rs) |
| Declarations | begin_semantic_edit | [`function.rs → move_basic_block_to_end`](../../../../../../crates/llvmkit-ir/src/function.rs) |
| Declarations | begin_publication | [`global_value.rs → publish`](../../../../../../crates/llvmkit-ir/src/global_value.rs) |
| Declarations | begin_semantic_edit | [`inline_asm.rs → inline_asm`](../../../../../../crates/llvmkit-ir/src/inline_asm.rs) |
| Edits | begin_semantic_edit | [`instruction.rs → push_instruction_debug_record`](../../../../../../crates/llvmkit-ir/src/instruction.rs) |
| Edits | begin_semantic_edit | [`instruction.rs → set_instruction_metadata`](../../../../../../crates/llvmkit-ir/src/instruction.rs) |
| Edits | begin_semantic_edit | [`instruction.rs → publish_call_property`](../../../../../../crates/llvmkit-ir/src/instruction.rs) |
| Edits | begin_publication | [`instruction.rs → replace_all_uses_in`](../../../../../../crates/llvmkit-ir/src/instruction.rs) |
| Edits | begin_semantic_edit | [`instruction.rs → erase_from_parent`](../../../../../../crates/llvmkit-ir/src/instruction.rs) |
| Edits | begin_semantic_edit | [`instruction.rs → detach_from_parent`](../../../../../../crates/llvmkit-ir/src/instruction.rs) |
| Edits | begin_semantic_edit | [`instruction.rs → move_before`](../../../../../../crates/llvmkit-ir/src/instruction.rs) |
| Edits | begin_semantic_edit | [`instruction.rs → move_after`](../../../../../../crates/llvmkit-ir/src/instruction.rs) |
| Edits | begin_semantic_edit | [`instruction.rs → insert_before`](../../../../../../crates/llvmkit-ir/src/instruction.rs) |
| Edits | begin_semantic_edit | [`instruction.rs → insert_after`](../../../../../../crates/llvmkit-ir/src/instruction.rs) |
| Edits | begin_semantic_edit | [`instruction.rs → append_to`](../../../../../../crates/llvmkit-ir/src/instruction.rs) |
| Edits | begin_semantic_edit | [`instruction.rs → drop_detached`](../../../../../../crates/llvmkit-ir/src/instruction.rs) |
| Edits | begin_semantic_edit | [`instruction.rs → create_detached_instruction`](../../../../../../crates/llvmkit-ir/src/instruction.rs) |
| Edits | begin_semantic_edit | [`instructions.rs → phi_remove_incoming`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Edits | begin_semantic_edit | [`instructions.rs → set_fast_math_flags`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Edits | begin_semantic_edit | [`instructions.rs → add_incoming`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Edits | begin_semantic_edit | [`instructions.rs → set_fast_math_flags`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Edits | begin_semantic_edit | [`instructions.rs → add_incoming`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Edits | begin_semantic_edit | [`instructions.rs → add_incoming`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Edits | begin_semantic_edit | [`instructions.rs → set_fast_math_flags`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Edits | begin_semantic_edit | [`instructions.rs → set_value_operand`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Edits | begin_semantic_edit | [`instructions.rs → record_case`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Edits | begin_semantic_edit | [`instructions.rs → add_destination`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Edits | begin_publication | [`instructions.rs → set_cleanup`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Edits | begin_semantic_edit | [`instructions.rs → add_catch_clause`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Edits | begin_semantic_edit | [`instructions.rs → add_filter_clause`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Edits | begin_semantic_edit | [`instructions.rs → add_handler`](../../../../../../crates/llvmkit-ir/src/instructions.rs) |
| Builder | begin_publication | [`ir_builder.rs → add_admitted_phi_input`](../../../../../../crates/llvmkit-ir/src/ir_builder.rs) |
| Builder | begin_semantic_edit | [`ir_builder.rs → append_block_with_parameter_state`](../../../../../../crates/llvmkit-ir/src/ir_builder.rs) |
| Builder | begin_semantic_edit | [`ir_builder.rs → append_block_with_named_params`](../../../../../../crates/llvmkit-ir/src/ir_builder.rs) |
| Builder | begin_publication | [`ir_builder.rs → begin_seeded_terminator`](../../../../../../crates/llvmkit-ir/src/ir_builder.rs) |
| Builder | begin_publication | [`ir_builder.rs → append_unnamed_value_with`](../../../../../../crates/llvmkit-ir/src/ir_builder.rs) |
| Builder | begin_semantic_edit | [`layout_token.rs → append`](../../../../../../crates/llvmkit-ir/src/layout_token.rs) |
| Constant users | publishing_constant.replace | [`llvm_context.rs → publish_constant_user`](../../../../../../crates/llvmkit-ir/src/llvm_context.rs) |
| Declarations | begin_semantic_edit | [`module/identified_types.rs → create_identified_struct`](../../../../../../crates/llvmkit-ir/src/module/identified_types.rs) |
| Declarations | begin_publication | [`module/identified_types.rs → anonymous_identified_struct`](../../../../../../crates/llvmkit-ir/src/module/identified_types.rs) |
| Declarations | begin_publication | [`module/identified_types.rs → get_or_insert_named_struct`](../../../../../../crates/llvmkit-ir/src/module/identified_types.rs) |
| Declarations | begin_semantic_edit | [`module/identified_types.rs → define_body`](../../../../../../crates/llvmkit-ir/src/module/identified_types.rs) |
| Declarations | begin_semantic_edit | [`module/identified_types.rs → set_struct_name`](../../../../../../crates/llvmkit-ir/src/module/identified_types.rs) |
| References | begin_semantic_edit | [`module/metadata_edit.rs → metadata_node`](../../../../../../crates/llvmkit-ir/src/module/metadata_edit.rs) |
| References | begin_semantic_edit | [`module/metadata_edit.rs → metadata_as_value`](../../../../../../crates/llvmkit-ir/src/module/metadata_edit.rs) |
| References | begin_semantic_edit | [`module/metadata_edit.rs → metadata_tuple_with_distinct`](../../../../../../crates/llvmkit-ir/src/module/metadata_edit.rs) |
| References | begin_semantic_edit | [`module/metadata_edit.rs → metadata_set`](../../../../../../crates/llvmkit-ir/src/module/metadata_edit.rs) |
| References | begin_semantic_edit | [`module/named_metadata.rs → get_or_insert_named_metadata`](../../../../../../crates/llvmkit-ir/src/module/named_metadata.rs) |
| References | begin_semantic_edit | [`module/named_metadata.rs → named_metadata_add_operand`](../../../../../../crates/llvmkit-ir/src/module/named_metadata.rs) |
| References | begin_semantic_edit | [`module/named_metadata.rs → named_metadata_clear_operands`](../../../../../../crates/llvmkit-ir/src/module/named_metadata.rs) |
| References | begin_semantic_edit | [`module/named_metadata.rs → replace_named_metadata_tuples`](../../../../../../crates/llvmkit-ir/src/module/named_metadata.rs) |
| References | begin_semantic_edit | [`module/named_metadata.rs → write_flag`](../../../../../../crates/llvmkit-ir/src/module/named_metadata.rs) |
| References | begin_semantic_edit | [`module/named_metadata.rs → upgrade_flags`](../../../../../../crates/llvmkit-ir/src/module/named_metadata.rs) |
| Dispatch | begin_publication | [`module/publication_authority.rs → begin_semantic_edit`](../../../../../../crates/llvmkit-ir/src/module/publication_authority.rs) |
| Declarations | begin_publication | [`module.rs → publish_directive`](../../../../../../crates/llvmkit-ir/src/module.rs) |
| Declarations | begin_semantic_edit | [`module.rs → set_attribute_group`](../../../../../../crates/llvmkit-ir/src/module.rs) |
| Declarations | begin_semantic_edit | [`module.rs → resolve_attribute_groups`](../../../../../../crates/llvmkit-ir/src/module.rs) |
| Declarations | begin_semantic_edit | [`module.rs → add_function_checked`](../../../../../../crates/llvmkit-ir/src/module.rs) |
| Declarations | begin_semantic_edit | [`module.rs → intrinsic_declaration_in`](../../../../../../crates/llvmkit-ir/src/module.rs) |
| Declarations | begin_semantic_edit | [`module.rs → intrinsic_declaration_in`](../../../../../../crates/llvmkit-ir/src/module.rs) |
| Declarations | begin_semantic_edit | [`module.rs → comdat_entry`](../../../../../../crates/llvmkit-ir/src/module.rs) |
| Declarations | begin_semantic_edit | [`module.rs → set_comdat_selection_kind`](../../../../../../crates/llvmkit-ir/src/module.rs) |
| Declarations | begin_semantic_edit | [`module.rs → install`](../../../../../../crates/llvmkit-ir/src/module.rs) |
| Edits | begin_publication | [`pass_context.rs → eliminate_redundant_loads`](../../../../../../crates/llvmkit-ir/src/pass_context.rs) |
| Edits | begin_publication | [`pass_context.rs → clone_computation_before`](../../../../../../crates/llvmkit-ir/src/pass_context.rs) |
| Edits | begin_publication | [`pass_context.rs → replace_operand_erased`](../../../../../../crates/llvmkit-ir/src/pass_context.rs) |
| Edits | begin_publication | [`pass_context.rs → replace_phi_incoming_erased`](../../../../../../crates/llvmkit-ir/src/pass_context.rs) |
| Edits | begin_publication | [`pass_context.rs → erase`](../../../../../../crates/llvmkit-ir/src/pass_context.rs) |
| Edits | begin_publication | [`pass_context.rs → erase_trivially_dead`](../../../../../../crates/llvmkit-ir/src/pass_context.rs) |
| Edits | begin_publication | [`pass_context.rs → begin_terminator_edit`](../../../../../../crates/llvmkit-ir/src/pass_context.rs) |
| Edits | begin_publication | [`pass_context.rs → replace_with_branch`](../../../../../../crates/llvmkit-ir/src/pass_context.rs) |
| Edits | begin_publication | [`pass_context.rs → insert_phi_value`](../../../../../../crates/llvmkit-ir/src/pass_context.rs) |
| Structure | begin_publication | [`phi_insertion.rs → insert_phi_batch`](../../../../../../crates/llvmkit-ir/src/phi_insertion.rs) |
| Structure | begin_publication | [`region_clone.rs → clone_region`](../../../../../../crates/llvmkit-ir/src/region_clone.rs) |
| Builder | begin_publication | [`ssa_builder.rs → create_block`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs) |
| Builder | begin_publication | [`ssa_builder.rs → terminate`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs) |
| Builder | begin_publication | [`ssa_builder.rs → try_remove_trivial_phi`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs) |
| Builder | begin_publication | [`ssa_builder.rs → try_remove_trivial_phi`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs) |
| Builder | begin_publication | [`ssa_builder.rs → emit_operandless_phi`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs) |
| Declarations | begin_semantic_edit | [`struct_schema.rs → writing`](../../../../../../crates/llvmkit-ir/src/struct_schema.rs) |
| Edits | begin_semantic_edit | [`value.rs → rename`](../../../../../../crates/llvmkit-ir/src/value.rs) |
| Edits | begin_publication | [`value.rs → publish_use_order`](../../../../../../crates/llvmkit-ir/src/value.rs) |
| Declarations | begin_publication | [`value_symbol_table.rs → insert_local_name`](../../../../../../crates/llvmkit-ir/src/value_symbol_table.rs) |

95 locations. 31 test locations excluded.

* Builder 11
* Constant users 1
* Declarations 20
* Dispatch 1
* Edits 42
* References 13
* Structure 7
