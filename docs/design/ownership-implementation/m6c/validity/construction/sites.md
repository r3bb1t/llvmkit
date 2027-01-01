# Where publication starts

[Index](README.md) · [Interpretation and limitations](publication.md)

At LLVMKit source `e9b0f0af` run `python3 gates.py` in this directory.
The table and counts are its stdout. Function labels use the latest
lexical function header. Follow each link to inspect the actual call.
The dispatch row is a delegation. The constant user route has a separate
interruption marker.

| Family | Start | Enclosing source location |
| --- | --- | --- |
| Edits | begin_semantic_edit | [`analysis/demanded_bits.rs:1077 simplify_demanded_bits_iteration`](../../../../../../crates/llvmkit-ir/src/analysis/demanded_bits.rs#L1077) |
| Edits | begin_semantic_edit | [`analysis/demanded_bits.rs:1097 simplify_demanded_bits_iteration`](../../../../../../crates/llvmkit-ir/src/analysis/demanded_bits.rs#L1097) |
| Edits | begin_semantic_edit | [`analysis/demanded_bits.rs:1263 mark_non_negative_zext`](../../../../../../crates/llvmkit-ir/src/analysis/demanded_bits.rs#L1263) |
| Edits | begin_semantic_edit | [`analysis/demanded_bits.rs:1351 replace_instruction_operand`](../../../../../../crates/llvmkit-ir/src/analysis/demanded_bits.rs#L1351) |
| References | begin_semantic_edit | [`auto_upgrade.rs:715 upgrade_tbaa`](../../../../../../crates/llvmkit-ir/src/auto_upgrade.rs#L715) |
| Structure | begin_publication | [`basic_block.rs:802 create_orphan`](../../../../../../crates/llvmkit-ir/src/basic_block.rs#L802) |
| Structure | begin_semantic_edit | [`basic_block.rs:1711 splice_into`](../../../../../../crates/llvmkit-ir/src/basic_block.rs#L1711) |
| Structure | begin_publication | [`basic_block.rs:1938 split_at_in`](../../../../../../crates/llvmkit-ir/src/basic_block.rs#L1938) |
| Structure | begin_semantic_edit | [`basic_block.rs:2064 split_before`](../../../../../../crates/llvmkit-ir/src/basic_block.rs#L2064) |
| Structure | begin_publication | [`cfg_edit_plan.rs:1047 apply`](../../../../../../crates/llvmkit-ir/src/cfg_edit_plan.rs#L1047) |
| References | begin_semantic_edit | [`constants.rs:1866 forward_ref_value_placeholder`](../../../../../../crates/llvmkit-ir/src/constants.rs#L1866) |
| References | begin_semantic_edit | [`constants.rs:2383 replace_placeholder_uses_with`](../../../../../../crates/llvmkit-ir/src/constants.rs#L2383) |
| Declarations | begin_publication | [`function.rs:206 publish`](../../../../../../crates/llvmkit-ir/src/function.rs#L206) |
| Declarations | begin_semantic_edit | [`function.rs:1264 move_basic_block_to_end`](../../../../../../crates/llvmkit-ir/src/function.rs#L1264) |
| Declarations | begin_publication | [`global_value.rs:85 publish`](../../../../../../crates/llvmkit-ir/src/global_value.rs#L85) |
| Declarations | begin_semantic_edit | [`inline_asm.rs:168 inline_asm`](../../../../../../crates/llvmkit-ir/src/inline_asm.rs#L168) |
| Edits | begin_semantic_edit | [`instruction.rs:269 push_instruction_debug_record`](../../../../../../crates/llvmkit-ir/src/instruction.rs#L269) |
| Edits | begin_semantic_edit | [`instruction.rs:290 set_instruction_metadata`](../../../../../../crates/llvmkit-ir/src/instruction.rs#L290) |
| Edits | begin_semantic_edit | [`instruction.rs:1660 publish_call_property`](../../../../../../crates/llvmkit-ir/src/instruction.rs#L1660) |
| Edits | begin_publication | [`instruction.rs:2243 replace_all_uses_in`](../../../../../../crates/llvmkit-ir/src/instruction.rs#L2243) |
| Edits | begin_semantic_edit | [`instruction.rs:2321 erase_from_parent`](../../../../../../crates/llvmkit-ir/src/instruction.rs#L2321) |
| Edits | begin_semantic_edit | [`instruction.rs:2378 detach_from_parent`](../../../../../../crates/llvmkit-ir/src/instruction.rs#L2378) |
| Edits | begin_semantic_edit | [`instruction.rs:2449 move_before`](../../../../../../crates/llvmkit-ir/src/instruction.rs#L2449) |
| Edits | begin_semantic_edit | [`instruction.rs:2515 move_after`](../../../../../../crates/llvmkit-ir/src/instruction.rs#L2515) |
| Edits | begin_semantic_edit | [`instruction.rs:2578 insert_before`](../../../../../../crates/llvmkit-ir/src/instruction.rs#L2578) |
| Edits | begin_semantic_edit | [`instruction.rs:2622 insert_after`](../../../../../../crates/llvmkit-ir/src/instruction.rs#L2622) |
| Edits | begin_semantic_edit | [`instruction.rs:2653 append_to`](../../../../../../crates/llvmkit-ir/src/instruction.rs#L2653) |
| Edits | begin_semantic_edit | [`instruction.rs:2674 drop_detached`](../../../../../../crates/llvmkit-ir/src/instruction.rs#L2674) |
| Edits | begin_semantic_edit | [`instruction.rs:3862 create_detached_instruction`](../../../../../../crates/llvmkit-ir/src/instruction.rs#L3862) |
| Edits | begin_semantic_edit | [`instructions.rs:1572 phi_remove_incoming`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L1572) |
| Edits | begin_semantic_edit | [`instructions.rs:1653 set_fast_math_flags`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L1653) |
| Edits | begin_semantic_edit | [`instructions.rs:1820 add_incoming`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L1820) |
| Edits | begin_semantic_edit | [`instructions.rs:1923 set_fast_math_flags`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L1923) |
| Edits | begin_semantic_edit | [`instructions.rs:2070 add_incoming`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L2070) |
| Edits | begin_semantic_edit | [`instructions.rs:2282 add_incoming`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L2282) |
| Edits | begin_semantic_edit | [`instructions.rs:2370 set_fast_math_flags`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L2370) |
| Edits | begin_semantic_edit | [`instructions.rs:3379 set_value_operand`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L3379) |
| Edits | begin_semantic_edit | [`instructions.rs:3629 record_case`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L3629) |
| Edits | begin_semantic_edit | [`instructions.rs:3817 add_destination`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L3817) |
| Edits | begin_publication | [`instructions.rs:4554 set_cleanup`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L4554) |
| Edits | begin_semantic_edit | [`instructions.rs:4570 add_catch_clause`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L4570) |
| Edits | begin_semantic_edit | [`instructions.rs:4588 add_filter_clause`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L4588) |
| Edits | begin_semantic_edit | [`instructions.rs:4908 add_handler`](../../../../../../crates/llvmkit-ir/src/instructions.rs#L4908) |
| Builder | begin_publication | [`ir_builder.rs:1843 add_admitted_phi_input`](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L1843) |
| Builder | begin_semantic_edit | [`ir_builder.rs:1980 append_block_with_parameter_state`](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L1980) |
| Builder | begin_semantic_edit | [`ir_builder.rs:2048 append_block_with_named_params`](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L2048) |
| Builder | begin_publication | [`ir_builder.rs:10407 begin_seeded_terminator`](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L10407) |
| Builder | begin_publication | [`ir_builder.rs:12247 append_unnamed_value_with`](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L12247) |
| Builder | begin_semantic_edit | [`layout_token.rs:415 append`](../../../../../../crates/llvmkit-ir/src/layout_token.rs#L415) |
| Constant users | publishing_constant.replace | [`llvm_context.rs:1035 publish_constant_user`](../../../../../../crates/llvmkit-ir/src/llvm_context.rs#L1035) |
| Declarations | begin_semantic_edit | [`module/identified_types.rs:49 create_identified_struct`](../../../../../../crates/llvmkit-ir/src/module/identified_types.rs#L49) |
| Declarations | begin_publication | [`module/identified_types.rs:60 anonymous_identified_struct`](../../../../../../crates/llvmkit-ir/src/module/identified_types.rs#L60) |
| Declarations | begin_publication | [`module/identified_types.rs:78 get_or_insert_named_struct`](../../../../../../crates/llvmkit-ir/src/module/identified_types.rs#L78) |
| Declarations | begin_semantic_edit | [`module/identified_types.rs:164 define_body`](../../../../../../crates/llvmkit-ir/src/module/identified_types.rs#L164) |
| Declarations | begin_semantic_edit | [`module/identified_types.rs:213 set_struct_name`](../../../../../../crates/llvmkit-ir/src/module/identified_types.rs#L213) |
| References | begin_semantic_edit | [`module/metadata_edit.rs:51 metadata_node`](../../../../../../crates/llvmkit-ir/src/module/metadata_edit.rs#L51) |
| References | begin_semantic_edit | [`module/metadata_edit.rs:79 metadata_as_value`](../../../../../../crates/llvmkit-ir/src/module/metadata_edit.rs#L79) |
| References | begin_semantic_edit | [`module/metadata_edit.rs:129 metadata_tuple_with_distinct`](../../../../../../crates/llvmkit-ir/src/module/metadata_edit.rs#L129) |
| References | begin_semantic_edit | [`module/metadata_edit.rs:175 metadata_set`](../../../../../../crates/llvmkit-ir/src/module/metadata_edit.rs#L175) |
| References | begin_semantic_edit | [`module/named_metadata.rs:25 get_or_insert_named_metadata`](../../../../../../crates/llvmkit-ir/src/module/named_metadata.rs#L25) |
| References | begin_semantic_edit | [`module/named_metadata.rs:41 named_metadata_add_operand`](../../../../../../crates/llvmkit-ir/src/module/named_metadata.rs#L41) |
| References | begin_semantic_edit | [`module/named_metadata.rs:55 named_metadata_clear_operands`](../../../../../../crates/llvmkit-ir/src/module/named_metadata.rs#L55) |
| References | begin_semantic_edit | [`module/named_metadata.rs:82 replace_named_metadata_tuples`](../../../../../../crates/llvmkit-ir/src/module/named_metadata.rs#L82) |
| References | begin_semantic_edit | [`module/named_metadata.rs:135 write_flag`](../../../../../../crates/llvmkit-ir/src/module/named_metadata.rs#L135) |
| References | begin_semantic_edit | [`module/named_metadata.rs:157 upgrade_flags`](../../../../../../crates/llvmkit-ir/src/module/named_metadata.rs#L157) |
| Dispatch | begin_publication | [`module/publication_authority.rs:57 begin_semantic_edit`](../../../../../../crates/llvmkit-ir/src/module/publication_authority.rs#L57) |
| Declarations | begin_publication | [`module.rs:4522 publish_directive`](../../../../../../crates/llvmkit-ir/src/module.rs#L4522) |
| Declarations | begin_semantic_edit | [`module.rs:4599 set_attribute_group`](../../../../../../crates/llvmkit-ir/src/module.rs#L4599) |
| Declarations | begin_semantic_edit | [`module.rs:4656 resolve_attribute_groups`](../../../../../../crates/llvmkit-ir/src/module.rs#L4656) |
| Declarations | begin_semantic_edit | [`module.rs:5405 add_function_checked`](../../../../../../crates/llvmkit-ir/src/module.rs#L5405) |
| Declarations | begin_semantic_edit | [`module.rs:5453 intrinsic_declaration_in`](../../../../../../crates/llvmkit-ir/src/module.rs#L5453) |
| Declarations | begin_semantic_edit | [`module.rs:5488 intrinsic_declaration_in`](../../../../../../crates/llvmkit-ir/src/module.rs#L5488) |
| Declarations | begin_semantic_edit | [`module.rs:5797 comdat_entry`](../../../../../../crates/llvmkit-ir/src/module.rs#L5797) |
| Declarations | begin_semantic_edit | [`module.rs:5815 set_comdat_selection_kind`](../../../../../../crates/llvmkit-ir/src/module.rs#L5815) |
| Declarations | begin_semantic_edit | [`module.rs:6058 install`](../../../../../../crates/llvmkit-ir/src/module.rs#L6058) |
| Edits | begin_publication | [`pass_context.rs:1003 eliminate_redundant_loads`](../../../../../../crates/llvmkit-ir/src/pass_context.rs#L1003) |
| Edits | begin_publication | [`pass_context.rs:1113 clone_computation_before`](../../../../../../crates/llvmkit-ir/src/pass_context.rs#L1113) |
| Edits | begin_publication | [`pass_context.rs:1213 replace_operand_erased`](../../../../../../crates/llvmkit-ir/src/pass_context.rs#L1213) |
| Edits | begin_publication | [`pass_context.rs:1300 replace_phi_incoming_erased`](../../../../../../crates/llvmkit-ir/src/pass_context.rs#L1300) |
| Edits | begin_publication | [`pass_context.rs:1486 erase`](../../../../../../crates/llvmkit-ir/src/pass_context.rs#L1486) |
| Edits | begin_publication | [`pass_context.rs:1534 erase_trivially_dead`](../../../../../../crates/llvmkit-ir/src/pass_context.rs#L1534) |
| Edits | begin_publication | [`pass_context.rs:2196 begin_terminator_edit`](../../../../../../crates/llvmkit-ir/src/pass_context.rs#L2196) |
| Edits | begin_publication | [`pass_context.rs:2326 replace_with_branch`](../../../../../../crates/llvmkit-ir/src/pass_context.rs#L2326) |
| Edits | begin_publication | [`pass_context.rs:3546 insert_phi_value`](../../../../../../crates/llvmkit-ir/src/pass_context.rs#L3546) |
| Structure | begin_publication | [`phi_insertion.rs:267 insert_phi_batch`](../../../../../../crates/llvmkit-ir/src/phi_insertion.rs#L267) |
| Structure | begin_publication | [`region_clone.rs:349 clone_region`](../../../../../../crates/llvmkit-ir/src/region_clone.rs#L349) |
| Builder | begin_publication | [`ssa_builder.rs:760 create_block`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs#L760) |
| Builder | begin_publication | [`ssa_builder.rs:1413 terminate`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs#L1413) |
| Builder | begin_publication | [`ssa_builder.rs:1819 try_remove_trivial_phi`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs#L1819) |
| Builder | begin_publication | [`ssa_builder.rs:1848 try_remove_trivial_phi`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs#L1848) |
| Builder | begin_publication | [`ssa_builder.rs:1896 emit_operandless_phi`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs#L1896) |
| Declarations | begin_semantic_edit | [`struct_schema.rs:132 writing`](../../../../../../crates/llvmkit-ir/src/struct_schema.rs#L132) |
| Edits | begin_semantic_edit | [`value.rs:605 rename`](../../../../../../crates/llvmkit-ir/src/value.rs#L605) |
| Edits | begin_publication | [`value.rs:1105 publish_use_order`](../../../../../../crates/llvmkit-ir/src/value.rs#L1105) |
| Declarations | begin_publication | [`value_symbol_table.rs:271 insert_local_name`](../../../../../../crates/llvmkit-ir/src/value_symbol_table.rs#L271) |

95 locations. 31 test locations excluded.

* Builder 11
* Constant users 1
* Declarations 20
* Dispatch 1
* Edits 42
* References 13
* Structure 7
