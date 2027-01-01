# Expanded value inventory by source file

Production d16a033b. [Derivation, limitations and LSP evidence](inventory.md).
Run the rustdoc and surface.py commands there. Each row groups resolved
mentions by file, target and signature position. Member names are
deduplicated across impls. A star marks an additional hidden-mode
occurrence within llvmkit-ir. See the TSV for parent impls and repeats.
Other crates are inspected in hidden mode only. The secondary Type
inventory stays in the TSV. An input may be a narrowing conversion.
An output may be nested several layers deep.

## [crates/llvmkit-asmparser/src/asm_parser_context.rs](../../../../../crates/llvmkit-asmparser/src/asm_parser_context.rs)

* Value out — `instruction_at`, `instruction_at_range`

## [crates/llvmkit-ir/src/access_schema.rs](../../../../../crates/llvmkit-ir/src/access_schema.rs)

* Value out — `admit`, `admit_store*`, `as_erased`, `intern`
* ValueId out — `as_erased`

## [crates/llvmkit-ir/src/analysis/assumption_cache.rs](../../../../../crates/llvmkit-ir/src/analysis/assumption_cache.rs)

* Value bounds — `find_values_affected_by_condition`
* Value in — `assumptions_for`, `conditions_for`, `find_values_affected_by_condition`, `register_branch`
* Value out — `conditions_for`

## [crates/llvmkit-ir/src/analysis/call_graph.rs](../../../../../crates/llvmkit-ir/src/analysis/call_graph.rs)

* ValueId struct_field — `site`

## [crates/llvmkit-ir/src/analysis/demanded_bits.rs](../../../../../crates/llvmkit-ir/src/analysis/demanded_bits.rs)

* Value in — `demanded_bits`, `is_instruction_dead`, `simplify_demanded_bits`

## [crates/llvmkit-ir/src/analysis/floating_point_predicate_utils.rs](../../../../../crates/llvmkit-ir/src/analysis/floating_point_predicate_utils.rs)

* Value in — `fcmp_implies_class`, `fcmp_implies_class_of_class`, `fcmp_implies_class_of_constant`, `fcmp_to_class_test`, `fcmp_to_class_test_of_constant`
* Value out — `fcmp_to_class_test`, `fcmp_to_class_test_of_constant`, `tested`

## [crates/llvmkit-ir/src/analysis/memory_ssa.rs](../../../../../crates/llvmkit-ir/src/analysis/memory_ssa.rs)

* ValueId in — `access`
* ValueId struct_field — `0`, `instruction`

## [crates/llvmkit-ir/src/analysis/value_tracking.rs](../../../../../crates/llvmkit-ir/src/analysis/value_tracking.rs)

* Value in — `adjust_known_bits_for_select_arm`, `affects`, `analyze_known_bits_from_and_xor_or`, `can_create_poison`, `can_create_undef_or_poison`, `collect_possible_values`, `compute_constant_range`, `compute_constant_range_including_known_bits`, `compute_known_bits`, `compute_known_bits_from_context`, `compute_max_significant_bits`, `compute_num_sign_bits`, `compute_overflow_for_signed_add`, `compute_overflow_for_signed_mul`, `compute_overflow_for_signed_sub`, `compute_overflow_for_unsigned_add`, `compute_overflow_for_unsigned_mul`, `compute_overflow_for_unsigned_sub`, `have_no_common_bits_set`, `implies_poison`, `is_known_inversion`, `is_known_negation`, `is_known_negative`, `is_known_non_equal`, `is_known_non_negative`, `is_known_non_zero`, `is_known_not_poison`, `is_known_not_undef`, `is_known_not_undef_or_poison`, `is_known_one`, `is_known_positive`, `is_known_to_be_a_power_of_two`, `is_known_zero`, `is_only_used_in_zero_comparison`, `is_only_used_in_zero_equality_comparison`, `known_bits_from_operator`, `masked_value_is_zero`, `new`, `propagates_poison`, `strip_null_test`
* Value out — `collect_possible_values`, `condition`, `context_instruction`, `strip_null_test`

## [crates/llvmkit-ir/src/analysis/value_tracking/implied_conditions.rs](../../../../../crates/llvmkit-ir/src/analysis/value_tracking/implied_conditions.rs)

* Value in — `is_implied_by_dom_condition`, `is_implied_by_dom_condition_decomposed`, `is_implied_condition`, `is_implied_condition_decomposed`

## [crates/llvmkit-ir/src/analysis/value_tracking/known_fp_class.rs](../../../../../crates/llvmkit-ir/src/analysis/value_tracking/known_fp_class.rs)

* Value in — `adjust_known_fp_class_for_select_arm`, `cannot_be_negative_zero`, `cannot_be_ordered_less_than_zero`, `compute_known_fp_class`, `compute_known_fp_class_all`, `compute_known_fp_class_with_flags`, `compute_known_fp_sign_bit`, `is_known_never_infinity`, `is_known_never_infinity_or_nan`, `is_known_never_nan`

## [crates/llvmkit-ir/src/analysis/value_tracking/pointer_analysis.rs](../../../../../crates/llvmkit-ir/src/analysis/value_tracking/pointer_analysis.rs)

* Value in — `constant_data_array_info`, `constant_string_info`, `find_alloca_for_value`, `find_inserted_value`, `is_bytewise_value`, `only_used_by_lifetime_markers`, `only_used_by_lifetime_markers_or_droppable_instructions`, `pointer_base_with_constant_offset`, `string_length`, `underlying_object`, `underlying_object_aggressive`, `underlying_objects`, `underlying_objects_for_code_gen`
* Value out — `argument_aliasing_to_returned_pointer`, `array`, `find_alloca_for_value`, `find_inserted_value`, `pointer_base_with_constant_offset`, `underlying_object`, `underlying_object_aggressive`, `underlying_objects`, `underlying_objects_for_code_gen`
* Value struct_field — `0`

## [crates/llvmkit-ir/src/analysis/value_tracking/select_pattern.rs](../../../../../crates/llvmkit-ir/src/analysis/value_tracking/select_pattern.rs)

* Value bounds — `can_convert_to_min_or_max_intrinsic`
* Value in — `match_decomposed_select_pattern`, `match_select_pattern`
* Value struct_field — `lhs`, `rhs`

## [crates/llvmkit-ir/src/analysis/value_tracking/speculation.rs](../../../../../crates/llvmkit-ir/src/analysis/value_tracking/speculation.rs)

* ValueId in — `must_trigger_ub`

## [crates/llvmkit-ir/src/analysis/vector_utils.rs](../../../../../crates/llvmkit-ir/src/analysis/vector_utils.rs)

* Value in — `find_scalar_element`, `is_splat_value`, `mask_contains_all_one_or_undefined`, `mask_is_all_one_or_undefined`, `mask_is_all_zero_or_undefined`, `possibly_demanded_elements_in_mask`, `splat_value`
* Value out — `find_scalar_element`, `splat_value`

## [crates/llvmkit-ir/src/argument.rs](../../../../../crates/llvmkit-ir/src/argument.rs)

* IntoErasedValue trait — `IntoErasedValue for Argument`
* IsValue trait — `IsValue for Argument`
* Value in — `try_from`
* Value out — `as_erased`, `into_erased_value*`
* Value self — `From for super::value::Value`
* Value trait — `TryFrom for Argument`

## [crates/llvmkit-ir/src/auto_upgrade.rs](../../../../../crates/llvmkit-ir/src/auto_upgrade.rs)

* ValueId in — `upgrade_tbaa_attachment`

## [crates/llvmkit-ir/src/basic_block.rs](../../../../../crates/llvmkit-ir/src/basic_block.rs)

* Value in — `try_from`
* Value out — `to_erased`
* Value self — `From for super::value::Value`
* Value trait — `TryFrom for BasicBlockLabel`

## [crates/llvmkit-ir/src/cfg_edit_plan.rs](../../../../../crates/llvmkit-ir/src/cfg_edit_plan.rs)

* ValueId struct_field — `incoming`

## [crates/llvmkit-ir/src/comparison.rs](../../../../../crates/llvmkit-ir/src/comparison.rs)

* IsValue assoc_type — `Operand`
* IsValue bounds — `ComparisonShapeAt for {'generic': 'S'}`
* Value in — `project`
* Value out — `to_erased`

## [crates/llvmkit-ir/src/constant.rs](../../../../../crates/llvmkit-ir/src/constant.rs)

* IntoErasedValue trait — `IntoErasedValue for Constant`
* IsValue trait — `IsConstant`, `IsValue for Constant`
* Value in — `replace_all_uses_with*`, `try_from`
* Value out — `as_erased`, `as_value`, `into_erased_value*`
* Value self — `From for crate::value::Value`
* Value trait — `TryFrom for Constant`

## [crates/llvmkit-ir/src/constants.rs](../../../../../crates/llvmkit-ir/src/constants.rs)

* IntoErasedValue trait — `IntoErasedValue for ConstantAggregate`, `IntoErasedValue for ConstantFloatValue`, `IntoErasedValue for ConstantIntValue`, `IntoErasedValue for ConstantPointerNull`, `IntoErasedValue for PoisonValue`, `IntoErasedValue for UndefValue`
* IsValue trait — `IsValue for ConstantAggregate`, `IsValue for ConstantFloatValue`, `IsValue for ConstantIntValue`, `IsValue for ConstantPointerNull`, `IsValue for PoisonValue`, `IsValue for UndefValue`
* Value out — `as_erased`, `into_erased_value*`
* Value self — `From for Value`, `From for super::value::Value`

## [crates/llvmkit-ir/src/dominators.rs](../../../../../crates/llvmkit-ir/src/dominators.rs)

* Value in — `dominates_use`

## [crates/llvmkit-ir/src/dynamic_pointer_value.rs](../../../../../crates/llvmkit-ir/src/dynamic_pointer_value.rs)

* Value in — `for_value`
* Value out — `as_erased`
* ValueId out — `as_erased`

## [crates/llvmkit-ir/src/eh_personalities.rs](../../../../../crates/llvmkit-ir/src/eh_personalities.rs)

* Value in — `classify_eh_personality`

## [crates/llvmkit-ir/src/element.rs](../../../../../crates/llvmkit-ir/src/element.rs)

* IntoErasedValue assoc_type — `Value`
* IsValue assoc_type — `Value`
* Value in — `wrap_value`

## [crates/llvmkit-ir/src/float_kind.rs](../../../../../crates/llvmkit-ir/src/float_kind.rs)

* Value in — `narrow`

## [crates/llvmkit-ir/src/floating_shape.rs](../../../../../crates/llvmkit-ir/src/floating_shape.rs)

* IsValue trait — `FloatingValue`
* Value in — `project`

## [crates/llvmkit-ir/src/function.rs](../../../../../crates/llvmkit-ir/src/function.rs)

* IntoErasedValue trait — `IntoErasedValue for FunctionValue`
* IsValue trait — `IsValue for FunctionValue`
* Value in — `basic_block`, `basic_block_for_construction`, `try_from`
* Value out — `as_erased`, `into_erased_value*`
* Value self — `From for super::value::Value`
* Value trait — `TryFrom for FunctionValue`

## [crates/llvmkit-ir/src/function_signature.rs](../../../../../crates/llvmkit-ir/src/function_signature.rs)

* Value in — `call_result_from_value`, `value_from_value`, `values_from_phi_values`
* Value out — `into_call_arg`
* Value struct_field — `0`

## [crates/llvmkit-ir/src/global_alias.rs](../../../../../crates/llvmkit-ir/src/global_alias.rs)

* IntoErasedValue trait — `IntoErasedValue for GlobalAlias`
* IsValue trait — `IsValue for GlobalAlias`
* Value in — `try_from`
* Value out — `as_erased`, `into_erased_value*`
* Value self — `From for super::value::Value`
* Value trait — `TryFrom for GlobalAlias`

## [crates/llvmkit-ir/src/global_ifunc.rs](../../../../../crates/llvmkit-ir/src/global_ifunc.rs)

* IntoErasedValue trait — `IntoErasedValue for GlobalIfunc`
* IsValue trait — `IsValue for GlobalIfunc`
* Value in — `try_from`
* Value out — `as_erased`, `into_erased_value*`
* Value self — `From for super::value::Value`
* Value trait — `TryFrom for GlobalIfunc`

## [crates/llvmkit-ir/src/global_value.rs](../../../../../crates/llvmkit-ir/src/global_value.rs)

* Value out — `as_erased`

## [crates/llvmkit-ir/src/global_variable.rs](../../../../../crates/llvmkit-ir/src/global_variable.rs)

* IntoErasedValue trait — `IntoErasedValue for GlobalVariable`, `IntoErasedValue for SymbolDeltaValue`
* IsValue trait — `IsValue for GlobalVariable`, `IsValue for SymbolDeltaValue`
* Value in — `try_from`
* Value out — `as_erased`, `into_erased_value*`
* Value self — `From for super::value::Value`
* Value trait — `TryFrom for GlobalVariable`

## [crates/llvmkit-ir/src/inline_asm.rs](../../../../../crates/llvmkit-ir/src/inline_asm.rs)

* Value out — `as_erased`
* Value self — `From for crate::value::Value`

## [crates/llvmkit-ir/src/instr_types.rs](../../../../../crates/llvmkit-ir/src/instr_types.rs)

* IsValue bounds — `new`
* Value out — `inputs`

## [crates/llvmkit-ir/src/instruction.rs](../../../../../crates/llvmkit-ir/src/instruction.rs)

* IntoErasedValue trait — `IntoErasedValue for InstructionView`
* IsValue bounds — `replace_all_uses_with`
* IsValue trait — `IsValue for InstructionView`
* Value in — `try_from`
* Value out — `as_erased`, `incoming`, `incomings`, `into_erased_value*`, `remove_incoming`, `src`, `to_erased`
* Value self — `From for super::value::Value`
* Value trait — `TryFrom for InstructionView`
* ValueId in — `incoming_target`, `push_instruction_debug_record`, `set_instruction_metadata`

## [crates/llvmkit-ir/src/instructions.rs](../../../../../crates/llvmkit-ir/src/instructions.rs)

* IntoErasedValue bounds — `create_detached`
* IsValue bounds — `add_case`, `add_catch_clause`, `add_filter_clause`
* Value in — `create_detached`, `indexed_gep_type`, `is_valid_operands`, `is_valid_operands_with_constant_mask`, `set_value_operand`, `try_from`
* Value out — `address`, `aggregate`, `args`, `as_erased`, `callee`, `cases`, `catch_pad`, `clauses`, `cleanup_pad`, `condition`, `erased_operands`, `false_value`, `incoming`, `incomings`, `index`, `inserted_value`, `lhs`, `operand`, `parent_pad`, `remove_incoming`, `return_value`, `rhs`, `src`, `to_erased`, `true_value`, `value`, `value_operand`, `vector`
* Value struct_field — `0`
* Value trait — `TryFrom for GepIndex`, `TryFrom for GepPointer`

## [crates/llvmkit-ir/src/int_width.rs](../../../../../crates/llvmkit-ir/src/int_width.rs)

* Value in — `narrow`

## [crates/llvmkit-ir/src/integer_binary.rs](../../../../../crates/llvmkit-ir/src/integer_binary.rs)

* IsValue bounds — `as_erased`
* IsValue trait — `IntegerValue`
* Value in — `project`
* Value out — `as_erased`

## [crates/llvmkit-ir/src/intrinsic_inst.rs](../../../../../crates/llvmkit-ir/src/intrinsic_inst.rs)

* Value out — `return_value`

## [crates/llvmkit-ir/src/intrinsics.rs](../../../../../crates/llvmkit-ir/src/intrinsics.rs)

* Value in — `descriptor_for_callee`

## [crates/llvmkit-ir/src/ir_builder.rs](../../../../../crates/llvmkit-ir/src/ir_builder.rs)

* IntoErasedValue bounds — `IntoReturnValue for {'generic': 'V'}`, `arg`, `atomic_cmpxchg`, `atomicrmw`, `bitcast_dyn`, `call_dyn`, `call_erased`, `callbr`, `callbr_with_config`, `cast_erased`, `catch_pad`, `catch_ret`, `catch_switch`, `catch_switch_to_caller`, `cleanup_pad`, `cleanup_pad_within_none`, `cleanup_ret`, `cleanup_ret_to_caller`, `extract_element`, `extract_value`, `extract_value_dyn`, `fp_binop_erased`, `fp_cmp_erased`, `fp_neg_erased`, `freeze`, `gep_erased`, `indirect_call_dyn`, `indirect_callbr_with_config`, `indirect_invoke_dyn_with_config`, `inline_asm_call`, `inline_asm_callbr`, `inline_asm_callbr_with_config`, `inline_asm_invoke`, `inline_asm_invoke_with_config`, `insert_element`, `insert_value`, `insert_value_dyn`, `int_add_dyn`, `int_and_dyn`, `int_ashr_dyn`, `int_binop_erased`, `int_cmp_erased`, `int_lshr_dyn`, `int_mul_dyn`, `int_or_dyn`, `int_sdiv_dyn`, `int_shl_dyn`, `int_srem_dyn`, `int_sub_dyn`, `int_udiv_dyn`, `int_urem_dyn`, `int_xor_dyn`, `intrinsic_call_by_id`, `intrinsic_call_by_signature`, `invoke_dyn`, `invoke_dyn_with_args`, `invoke_dyn_with_config`, `phi_add_incoming_from_value*`, `ptr_to_addr_dyn`, `resume`, `select_erased`, `select_erased_with_fmf`, `shuffle_vector`, `store`, `store_to`, `store_with_align`, `switch_dyn`, `switch_dyn_with_args`, `varargs_call`, `vector_splat_dyn`
* Value bounds — `switch_dyn_with_args`, `switch_with_args`
* Value in — `br_with_args`, `call_erased`, `cond_br_with_args`, `from_select_value*`, `intrinsic_call`, `invoke_dyn_with_args`, `invoke_with_args`, `switch_dyn_with_args`, `switch_with_args`
* Value out — `arm_value*`, `into_return_value`
* Value type_alias — `BlockWithParams`
* ValueId in — `push_instruction_debug_record`
* ValueId out — `bitcast_dyn`, `cast_erased`, `erased`, `extract_element`, `extract_value`, `extract_value_dyn`, `fp_binop_erased`, `fp_cmp_erased`, `fp_neg_erased`, `gep_erased`, `insert_element`, `insert_value`, `insert_value_dyn`, `int_add_dyn`, `int_and_dyn`, `int_ashr_dyn`, `int_binop_erased`, `int_cmp_erased`, `int_lshr_dyn`, `int_mul_dyn`, `int_or_dyn`, `int_sdiv_dyn`, `int_shl_dyn`, `int_srem_dyn`, `int_sub_dyn`, `int_udiv_dyn`, `int_urem_dyn`, `int_xor_dyn`, `load`, `load_with_align`, `ptr_to_addr_dyn`, `select_erased`, `select_erased_with_fmf`, `shuffle_vector`

## [crates/llvmkit-ir/src/ir_builder/constant_folder.rs](../../../../../crates/llvmkit-ir/src/ir_builder/constant_folder.rs)

* Value in — `fold_bin_op_dyn`, `fold_bin_op_fmf_dyn`, `fold_binary_intrinsic_dyn`, `fold_cast_dyn`, `fold_cast_to_fp`, `fold_cast_to_int`, `fold_cmp_dyn`, `fold_exact_bin_op_dyn`, `fold_extract_element_dyn`, `fold_extract_value_dyn`, `fold_field*`, `fold_field_insert*`, `fold_gep_dyn`, `fold_insert_element_dyn`, `fold_insert_value_dyn`, `fold_no_wrap_bin_op_dyn`, `fold_select_dyn`, `fold_shuffle_vector_dyn`, `fold_un_op_fmf_dyn`, `requires_gep_instruction*`
* Value out — `create_pointer_bitcast_or_addrspace_cast`, `create_pointer_cast`, `fold_bin_op_dyn`, `fold_bin_op_fmf_dyn`, `fold_binary_intrinsic_dyn`, `fold_cast_dyn`, `fold_cmp_dyn`, `fold_exact_bin_op_dyn`, `fold_extract_element_dyn`, `fold_extract_value_dyn`, `fold_field*`, `fold_field_insert*`, `fold_gep_dyn`, `fold_insert_element_dyn`, `fold_insert_value_dyn`, `fold_no_wrap_bin_op_dyn`, `fold_select_dyn`, `fold_shuffle_vector_dyn`, `fold_un_op_fmf_dyn`

## [crates/llvmkit-ir/src/ir_builder/folder.rs](../../../../../crates/llvmkit-ir/src/ir_builder/folder.rs)

* Value in — `fold_bin_op_dyn`, `fold_bin_op_fmf_dyn`, `fold_binary_intrinsic_dyn`, `fold_binary_intrinsic_with_fmf_source_dyn`, `fold_cast_dyn`, `fold_cast_to_fp`, `fold_cast_to_int`, `fold_cmp_dyn`, `fold_exact_bin_op_dyn`, `fold_extract_element_dyn`, `fold_extract_value_dyn`, `fold_field*`, `fold_field_insert*`, `fold_gep_dyn`, `fold_insert_element_dyn`, `fold_insert_value_dyn`, `fold_no_wrap_bin_op_dyn`, `fold_select_dyn`, `fold_shuffle_vector_dyn`, `fold_un_op_fmf_dyn`, `requires_gep_instruction*`
* Value out — `create_pointer_bitcast_or_addrspace_cast`, `create_pointer_cast`, `fold_bin_op_dyn`, `fold_bin_op_fmf_dyn`, `fold_binary_intrinsic_dyn`, `fold_binary_intrinsic_with_fmf_source_dyn`, `fold_cast_dyn`, `fold_cmp_dyn`, `fold_exact_bin_op_dyn`, `fold_extract_element_dyn`, `fold_extract_value_dyn`, `fold_field*`, `fold_field_insert*`, `fold_gep_dyn`, `fold_insert_element_dyn`, `fold_insert_value_dyn`, `fold_no_wrap_bin_op_dyn`, `fold_select_dyn`, `fold_shuffle_vector_dyn`, `fold_un_op_fmf_dyn`

## [crates/llvmkit-ir/src/ir_builder/no_folder.rs](../../../../../crates/llvmkit-ir/src/ir_builder/no_folder.rs)

* Value in — `fold_field*`, `fold_field_insert*`, `requires_gep_instruction*`
* Value out — `fold_field*`, `fold_field_insert*`

## [crates/llvmkit-ir/src/ir_builder/position.rs](../../../../../crates/llvmkit-ir/src/ir_builder/position.rs)

* Value out — `read`
* ValueId out — `materialize`

## [crates/llvmkit-ir/src/layout_token.rs](../../../../../crates/llvmkit-ir/src/layout_token.rs)

* Value in — `resolve_at_end`, `resolve_between_blocks`, `sort_use_list`
* ValueId in — `push_instruction_debug_record`, `set_instruction_metadata`

## [crates/llvmkit-ir/src/metadata.rs](../../../../../crates/llvmkit-ir/src/metadata.rs)

* ValueId struct_field — `0`, `arguments`

## [crates/llvmkit-ir/src/module.rs](../../../../../crates/llvmkit-ir/src/module.rs)

* Value bounds — `constant_expr`, `constant_expr_with_options`

## [crates/llvmkit-ir/src/module/metadata_edit.rs](../../../../../crates/llvmkit-ir/src/module/metadata_edit.rs)

* Value out — `metadata_as_value`

## [crates/llvmkit-ir/src/pass_context.rs](../../../../../crates/llvmkit-ir/src/pass_context.rs)

* IntoErasedValue bounds — `replace_all_uses`
* ValueId in — `insert_phi_dyn`, `redirect`, `redirect_default`, `redirect_else`, `redirect_indirect`, `redirect_normal`, `redirect_successor`, `redirect_then`, `redirect_unwind`, `replace_operand_erased`, `replace_phi_incoming_erased`
* ValueId out — `clone_computation_before`, `clone_target_before`, `insert_phi_batch_erased`, `insert_phi_dyn`, `replace_with_branch`

## [crates/llvmkit-ir/src/pattern_match.rs](../../../../../crates/llvmkit-ir/src/pattern_match.rs)

* Value assoc_type — `Bindings`
* Value in — `m_specific`, `try_match`

## [crates/llvmkit-ir/src/phi_check.rs](../../../../../crates/llvmkit-ir/src/phi_check.rs)

* ValueId struct_field — `phi*`

## [crates/llvmkit-ir/src/phi_insertion.rs](../../../../../crates/llvmkit-ir/src/phi_insertion.rs)

* ValueId struct_field — `0`

## [crates/llvmkit-ir/src/region_clone.rs](../../../../../crates/llvmkit-ir/src/region_clone.rs)

* ValueId in — `instruction`
* ValueId out — `instruction`

## [crates/llvmkit-ir/src/ssa_repair.rs](../../../../../crates/llvmkit-ir/src/ssa_repair.rs)

* ValueId in — `new`
* ValueId out — `inserted_phis`, `value`

## [crates/llvmkit-ir/src/struct_schema.rs](../../../../../crates/llvmkit-ir/src/struct_schema.rs)

* IsValue assoc_type — `PhysicalValue`
* Value assoc_type — `Operand`
* Value in — `call_result_from_value`, `physical_value_of*`, `value_from_value`, `value_of*`, `values_from_phi_values`
* Value out — `as_erased`, `erase*`, `into_ir_field`, `into_ir_field*`, `into_layout_value`, `into_layout_value*`
* Value self — `IntoCallArg for crate::value::Value`, `IntoLayoutValue for Value`, `TryIntoStructValue for crate::value::Value*`

## [crates/llvmkit-ir/src/transforms/utils/instruction_worklist.rs](../../../../../crates/llvmkit-ir/src/transforms/utils/instruction_worklist.rs)

* ValueId in — `contains`, `push`, `remove`

## [crates/llvmkit-ir/src/typed_pointer_value.rs](../../../../../crates/llvmkit-ir/src/typed_pointer_value.rs)

* Value in — `interpret_value`
* Value out — `as_erased`

## [crates/llvmkit-ir/src/use.rs](../../../../../crates/llvmkit-ir/src/use.rs)

* Value out — `erased_operand`, `user`
* ValueId out — `operand_id`

## [crates/llvmkit-ir/src/value.rs](../../../../../crates/llvmkit-ir/src/value.rs)

* IntoErasedValue trait — `IntoErasedValue for ArrayValue`, `IntoErasedValue for FloatValue`, `IntoErasedValue for FunctionTypedValue`, `IntoErasedValue for IntValue`, `IntoErasedValue for PointerValue`, `IntoErasedValue for StructValue`, `IntoErasedValue for Value`, `IntoErasedValue for VectorValue`
* IsValue trait — `IsValue for ArrayValue`, `IsValue for FloatValue`, `IsValue for FunctionTypedValue`, `IsValue for IntValue`, `IsValue for PointerValue`, `IsValue for StructValue`, `IsValue for Value`, `IsValue for VectorValue`
* Value bounds — `sort_use_list_by`
* Value in — `try_from`
* Value out — `as_erased`, `into_erased_value*`, `read_only`
* Value self — `CapabilityOf for Value`, `Clone for Value`, `Copy for Value`, `Debug for Value`, `Display for Value`, `Eq for Value`, `From for Value`, `HasDebugLoc for Value`, `HasName for Value`, `Hash for Value`, `IntoErasedValue for Value`, `IsValue for Value`, `PartialEq for Value`, `SetName for Value`, `Typed for Value`, `Value`
* Value trait — `TryFrom for ArrayValue`, `TryFrom for FloatValue`, `TryFrom for FunctionTypedValue`, `TryFrom for IntValue`, `TryFrom for PointerValue`, `TryFrom for StructValue`, `TryFrom for VectorValue`
* ValueId out — `id`

## [crates/llvmkit-ir/src/value_id.rs](../../../../../crates/llvmkit-ir/src/value_id.rs)

* IntoErasedValue trait — `IntoErasedValue for AtomicCmpXchgInstId`, `IntoErasedValue for AtomicRmwInstId`, `IntoErasedValue for FloatValueId`, `IntoErasedValue for FpPhiInstId`, `IntoErasedValue for FreezeInstId`, `IntoErasedValue for FunctionId`, `IntoErasedValue for GlobalAliasId`, `IntoErasedValue for GlobalId`, `IntoErasedValue for GlobalIfuncId`, `IntoErasedValue for IntValueId`, `IntoErasedValue for OtherPhiInstId`, `IntoErasedValue for PhiInstId`, `IntoErasedValue for PointerPhiInstId`, `IntoErasedValue for PointerValueId`, `IntoErasedValue for VaArgInstId`, `IntoErasedValue for ValueId`
* IsValue trait — `PhiValueId`
* Value assoc_type — `View`
* Value out — `into_erased_value*`
* ValueId out — `as_value_id`
* ValueId self — `Clone for ValueId`, `Copy for ValueId`, `Debug for ValueId`, `Eq for ValueId`, `Hash for ValueId`, `IntoErasedValue for ValueId`, `Ord for ValueId`, `PartialEq for ValueId`, `PartialOrd for ValueId`, `ViewIn for ValueId`
