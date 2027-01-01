# Current spelling to recommended contract

Generated groups from [coverage.py](coverage.py) against bc72da1c.
Use this index for lookup. API spellings are provisional. Multiple receivers can
share one spelling. The operation, [shared effects](matrix.md#shared-effects)
and the applicable capability all matter. For example `br` on an
SSA writer also inherits [SSA demand](matrix.md#ssa-construction).
Generic configuration methods inherit the configured operation.
All named, outcome, dynamic, memory and property forms retain their
own admission conditions.

### [Excluded surface](matrix.md#excluded-surface)

`call_erased` `cast_erased` `declare_intrinsic_in` `erased` `fp_binop_erased`
`fp_cmp_erased` `fp_neg_erased` `gep_erased` `int_binop_erased` `int_cmp_erased`
`intrinsic_call` `intrinsic_call_builder` `intrinsic_call_builder_by_id` `intrinsic_call_by_id` `intrinsic_call_by_signature`
`select_erased` `select_erased_with_fmf`

### [SSA construction](matrix.md#ssa-construction)

`block_count` `clear_position` `create_block` `current_block` `declare_float_var`
`declare_float_var_dyn` `declare_float_var_dyn_poison` `declare_float_var_poison` `declare_int_var` `declare_int_var_dyn`
`declare_int_var_dyn_poison` `declare_int_var_poison` `declare_pointer_var` `declare_pointer_var_in_addrspace` `declare_pointer_var_in_addrspace_poison`
`declare_pointer_var_poison` `def_float_var` `def_int_var` `def_pointer_var` `finish`
`for_function` `ins` `is_positioned` `owner` `seal_block`
`state` `switch_to_block` `use_float_var` `use_int_var` `use_pointer_var`
`variable_count` `with_folder_for_function`

### [Identity and loans](matrix.md#identity-and-loans)

`admit_integer_pair` `at_end` `available_value` `fold_writer` `id`
`insert_block` `into_insert_block` `position_at_end` `position_at_end_dyn` `position_before`
`position_past_allocas` `resolve` `restore_insert_point` `save_insert_point` `try_position_at_end`
`try_view` `unposition` `with_folder` `with_position`

### [Block contracts](matrix.md#block-contracts)

`append_block_typed` `append_block_with_named_params` `append_block_with_params` `br` `br_call`
`br_with_args` `cond_br` `cond_br_call` `cond_br_with_args` `fp_phi_dyn`
`fp_phi_dyn_with_fast_math_flags` `indirectbr` `int_phi_dyn` `phi_add_incoming_from_value` `phi_dyn`
`phi_dyn_with_fast_math_flags` `pointer_phi_in_addrspace` `ret` `ret_void` `switch`
`switch_dyn` `switch_dyn_with_args` `switch_with_args` `unreachable`

### [Calls and special control](matrix.md#calls-and-special-control)

`arg` `attrs` `attrs_value` `call` `call_attributes`
`call_builder` `call_dyn` `call_site_type` `call_with_config` `callbr`
`callbr_with_config` `calling_conv` `calling_conv_value` `catch_pad` `catch_ret`
`catch_switch` `catch_switch_to_caller` `catch_switch_within_none` `catch_switch_within_none_to_caller` `cleanup_pad`
`cleanup_pad_within_none` `cleanup_ret` `cleanup_ret_to_caller` `indirect_call` `indirect_call_dyn`
`indirect_callbr_with_config` `indirect_invoke_dyn_with_config` `inline_asm_call` `inline_asm_callbr` `inline_asm_callbr_with_config`
`inline_asm_invoke` `inline_asm_invoke_with_config` `invoke` `invoke_dyn` `invoke_dyn_with_args`
`invoke_dyn_with_config` `invoke_with_args` `invoke_with_config` `landingpad` `must_tail`
`no_tail` `operand_bundles` `operand_bundles_value` `resume` `tail`
`typed_call_builder` `va_arg` `varargs_call`

### [Memory](matrix.md#memory)

`addr_space` `admit_alloca` `admit_memory_address` `align` `alloca`
`alloca_builder` `alloca_in` `alloca_with_align` `array_alloca` `array_alloca_with_align`
`atomic` `atomic_cmpxchg` `atomicrmw` `element_gep` `element_gep_dynamic_access`
`element_gep_dynamic_access_with_flags` `extract_cmpxchg_old` `extract_cmpxchg_success` `fence` `field_gep`
`field_gep_with_flags` `fp_load` `fp_load_dyn` `gep` `gep_access_with_indices`
`gep_dynamic_access` `gep_with_flags` `gep_with_indices` `global_string` `inalloca`
`inbounds_element_gep` `inbounds_gep` `inbounds_ptr_add` `int_load` `int_load_dyn`
`int_load_with_align` `load` `load_dynamic_access` `load_from` `load_with_align`
`pointer_load` `pointer_load_in` `ptr_add` `read_field` `store`
`store_dynamic_access` `store_to` `store_with_align` `struct_gep` `swifterror`
`sync_scope` `typed_alloca` `typed_load` `typed_load_with_align` `typed_store`
`typed_store_with_align` `volatile` `write_field`

### [Casts](matrix.md#casts)

`addrspace_cast` `bitcast_dyn` `bitcast_fp_to_fp` `bitcast_fp_to_int` `bitcast_int_to_fp`
`bitcast_int_to_int` `fp_ext` `fp_ext_dyn` `fp_ext_dyn_with_fmf` `fp_to_si`
`fp_to_ui` `fp_trunc` `fp_trunc_dyn` `fp_trunc_dyn_with_fmf` `int_to_ptr`
`pointer_cast` `ptr_to_addr` `ptr_to_addr_dyn` `ptr_to_int` `sext`
`sext_dyn` `si_to_fp` `trunc` `trunc_dyn` `trunc_with_flags`
`trunc_with_flags_dyn` `ui_to_fp` `ui_to_fp_with_flags` `ui_to_fp_with_flags_dyn` `zext`
`zext_dyn` `zext_with_flags` `zext_with_flags_dyn`

### [Selection and projections](matrix.md#selection-and-projections)

`array_extract` `array_insert` `extract_element` `extract_field` `extract_value`
`extract_value_dyn` `insert_element` `insert_field` `insert_value` `insert_value_dyn`
`select` `shuffle_vector` `struct_poison` `try_struct_poison` `vector_extract`
`vector_insert` `vector_splat` `vector_splat_dyn`

### [Arithmetic](matrix.md#arithmetic)

`clear_fast_math_flags` `fast_math_flags` `fcmp_oeq` `fcmp_oge` `fcmp_ogt`
`fcmp_ole` `fcmp_olt` `fcmp_one` `fcmp_ord` `fcmp_ueq`
`fcmp_uge` `fcmp_ugt` `fcmp_ule` `fcmp_ult` `fcmp_une`
`fcmp_uno` `fp_add` `fp_add_fmf` `fp_add_outcome` `fp_cmp`
`fp_cmp_fmf` `fp_div` `fp_div_fmf` `fp_div_outcome` `fp_mul`
`fp_mul_fmf` `fp_mul_outcome` `fp_neg` `fp_neg_fmf` `fp_neg_outcome`
`fp_rem` `fp_rem_fmf` `fp_rem_outcome` `fp_sub` `fp_sub_fmf`
`fp_sub_outcome` `freeze` `icmp_eq` `icmp_ne` `icmp_sge`
`icmp_sgt` `icmp_sle` `icmp_slt` `icmp_uge` `icmp_ugt`
`icmp_ule` `icmp_ult` `int_add` `int_add_dyn` `int_add_outcome`
`int_add_pair` `int_add_with_flags` `int_and` `int_and_dyn` `int_and_outcome`
`int_ashr` `int_ashr_dyn` `int_ashr_outcome` `int_ashr_with_flags` `int_cmp`
`int_cmp_with_flags` `int_cmp_with_flags_dyn` `int_lshr` `int_lshr_dyn` `int_lshr_outcome`
`int_lshr_with_flags` `int_mul` `int_mul_dyn` `int_mul_outcome` `int_mul_with_flags`
`int_neg` `int_neg_nsw` `int_not` `int_or` `int_or_dyn`
`int_or_outcome` `int_or_with_flags` `int_sdiv` `int_sdiv_dyn` `int_sdiv_outcome`
`int_sdiv_with_flags` `int_shl` `int_shl_dyn` `int_shl_outcome` `int_shl_with_flags`
`int_srem` `int_srem_dyn` `int_srem_outcome` `int_sub` `int_sub_dyn`
`int_sub_outcome` `int_sub_with_flags` `int_udiv` `int_udiv_dyn` `int_udiv_outcome`
`int_udiv_with_flags` `int_urem` `int_urem_dyn` `int_urem_outcome` `int_xor`
`int_xor_dyn` `int_xor_outcome` `is_not_null` `is_null` `literal`
`pointer_cmp` `vector_int_add` `vector_int_and` `vector_int_ashr` `vector_int_lshr`
`vector_int_mul` `vector_int_or` `vector_int_shl` `vector_int_sub` `vector_int_xor`
`with_fast_math_flags`

### [Shared effects](matrix.md#shared-effects)

`array` `build` `fp` `int` `name`
`new` `new_for` `new_for_return` `pointer` `push_instruction_debug_record`
`typed`
