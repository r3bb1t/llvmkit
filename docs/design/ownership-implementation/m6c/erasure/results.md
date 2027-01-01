# Result precision by instruction family

Read beside the [emission reference](../emission/reference.md).
The second column names representative **existing** IrBuilder methods,
including parser-only paths where marked. The last two columns prescribe
the success contract for both construction interfaces. They neither
promise a new method spelling nor erase real errors. See
[cast trials](casts.md), [partial shapes](shapes.md) and
[internal admission](identity.md). Intrinsic-specific API design remains
deferred.

T denotes the exact LLVM type together with retained static components.
C denotes the whole element count including scalability. S is an address
space. A mask is i1 for scalar inputs or a vector of i1 with the same C.
A result of “none” still permits an instruction observation, successor
information and consuming control transitions. It never supplies an
ordinary data operand.

## Rules for reading the table

1. Determine the result from the operation, operands, declared destination,
   selected path, signature or layout. An unknown *input* need not make
   the *output* unknown. Preserve the stronger compatible fact from either
   operand after establishing their relation. Do not implicitly convert.
2. Reject every known contradiction before folder callbacks, naming or
   publication. Admit remaining dynamic facts once and bind them to their
   actual objects. Two independent IDs with matching dynamic Rust markers
   have not established equality.
3. Pass the same typed relation to the folder and the one D5 structural
   writer. A reused value has its actual identity. Expose insertion and
   instruction properties separately. The typed success path never needs
   to recover a known fact from a universal payload. Dynamic-schema
   results keep the exact role and relationships, even for heterogeneous
   fields. An arbitrary external folder result is an independent input.
4. Preserve result facts through explicit IDs, helpers, ordinary and scoped
   visits. Reacquire owner, liveness, placement and availability only where
   missing. Do not persist a temporary visit brand or confuse a correct
   type with availability. Unverified observation must first establish
   every relation it relies on.

## Numeric, comparison and data operations

| LLVM opcodes | Existing paths | Preserve on success | Remaining local premise or current gap |
| --- | --- | --- | --- |
| Add, Sub, Mul | `int_add`, `int_add_dyn`, `vector_int_add` | Integer T for scalars and vectors, including arbitrary widths | Require equal exact type. Dynamic erased paths lose the family. Static vector helper overconstrains length. |
| UDiv, SDiv, URem, SRem | `int_udiv`, `int_sdiv_dyn`, `int_urem`, `int_srem` | Integer T and C | Equal operands. Exactness where supported and division semantics do not change the result type. |
| Shl, LShr, AShr | `int_shl`, `int_lshr_dyn`, `int_ashr` | Integer T and C | Shift amount has the same shape. A type proof alone gives no bound on the amount. |
| And, Or, Xor | `int_and`, `int_or_dyn`, `int_xor` | Integer T including i1 masks | Equal operands. Preserve the same contract through derived integer not and negation helpers. |
| FAdd, FSub, FMul, FDiv, FRem | `fp_add`, `fp_sub`, `fp_mul`, `fp_div`, `fp_rem` | FP kind and C | Require equal exact FP types. Equal bit counts alone do not identify the kind. |
| FNeg | `fp_neg` | Input FP type | Keep applicable fast-math properties separate. |
| ICmp | `int_cmp`, `pointer_cmp`, `int_cmp_erased` | Scalar i1 or mask with operand C | Equal comparable integers or pointers, including space. Input width can be dynamic even when the result is statically i1. |
| FCmp | `fp_cmp`, `fp_cmp_erased` | Scalar i1 or mask with operand C | Equal FP shape and FP predicate. No need to know the kind to derive mask lanes. |
| Freeze | `freeze` | Exact eligible input T | A FreezeInstId by itself omits the Rust result marker. Preserve the original semantic family when returning a reused value. |
| Select | `select`, `select_erased` | Exact common arm T | A scalar i1 can choose whole vectors. A vector condition requires matching C. Preserve the known arm shape after the join. |
| ExtractElement, InsertElement | `extract_element`, `vector_extract`, `insert_element`, `vector_insert` | Extract element E independently of count. Insert preserves entire vector. | Require integer index and matching inserted element. General forms lose both dimensions. Typed extraction already projects E::Value. |
| ShuffleVector | `shuffle_vector`, `vector_splat_dyn` | Input element with **mask** count and form | Require compatible inputs and legal constant mask. Preserve applicable scalable restrictions. Splat retains the scalar family. |
| ExtractValue, InsertValue | `extract_value`, `insert_value_dyn`, `extract_field`, `insert_field`, `array_extract` | Selected leaf for extract, original aggregate for insert | Validate path, bounds and exact leaf. Even a dynamic array position may have a known element. A runtime struct choice retains the selected schema relationship. Typed field projections are useful precedents. |

## Conversions

| LLVM opcodes | Existing paths | Preserve on success | Remaining local premise or current gap |
| --- | --- | --- | --- |
| Trunc, ZExt, SExt | `trunc_dyn`, `zext_dyn`, `sext_dyn` | Destination integer and input C | Enforce strict direction. Dynamic methods force IntDyn even for a known destination. |
| FPTrunc, FPExt | `fp_trunc_dyn`, `fp_ext_dyn` | Destination FP kind and input C | Strict scalar width inequality. Same loss through FloatDyn. |
| FPToUI, FPToSI, UIToFP, SIToFP | `fp_to_ui`, `fp_to_si`, `ui_to_fp`, `si_to_fp` | Exact destination scalar family and C | Preserve independent source and result parameters. Existing scalar methods demonstrate this. No ordering between bit widths. |
| PtrToInt, IntToPtr | `ptr_to_int`, `int_to_ptr` | Declared integer or pointer in destination S, preserving C | Pointer width equality is not a general precondition. Admit target-dependent restrictions separately. |
| PtrToAddr | `ptr_to_addr`, `ptr_to_addr_dyn` | Integer of layout-derived address width and source C | Known S alone does not prove the width. Bind a layout-dependent result to the actual layout premise. |
| BitCast | `bitcast_int_to_fp`, `bitcast_dyn` | Complete destination, including any changed count | Use total TypeSize for non-pointers. Handle pointer rules separately. The broad result discards destination evidence. |
| AddrSpaceCast | `addrspace_cast` | Destination S and input C | Check different spaces and same form and count. Confirmed contradiction in [casts.md](casts.md). |

## Memory and atomics

| LLVM opcodes | Existing paths | Preserve on success | Remaining local premise or current gap |
| --- | --- | --- | --- |
| Alloca | `alloca`, `alloca_in`, `typed_alloca` | Pointer S plus admitted access schema T | Layout may supply S. Preserve T even with dynamic allocation count or space. Validate sized and local type separately. |
| GetElementPtr | `gep`, `struct_gep`, `field_gep`, `gep_with_indices`, `gep_access_with_indices` | Base S, applicable vector C, selected access schema when established | Check indexed source, path and vector agreement. A scalar base can yield a vector of pointers. Preserve justified schema separately from an opaque pointer. |
| Load | `load`, `typed_load`, `int_load`, `load_dynamic_access` | Admitted access T, regardless of unknown S | Use a typed address or explicit interpretation. Generic load currently returns ValueId even with known input type. |
| Store | `store`, `typed_store` | None | Exact value/access pair. Preserve typed operands on observation. Alignment, ordering and volatility have independent rules. |
| Fence | `fence` | None | Check ordering and scope. The instruction observation is useful without a data result. |
| AtomicRMW | `atomicrmw` | Old value of admitted T | Operation-specific categories, width and ordering. Retain through the instruction ID. FP operations can admit fixed FP vectors in this LLVM version. |
| AtomicCmpXchg | `atomic_cmpxchg`, `extract_cmpxchg_old`, `extract_cmpxchg_success` | Pair {T, i1} with exact old-value type | Match compare/new type, integer or pointer eligibility, order pair, size. Success is always i1. The dynamic old-value projection should retain a known T. |

## Control, calls and exception handling

| LLVM opcodes | Existing paths | Preserve on success | Remaining local premise or current gap |
| --- | --- | --- | --- |
| PHI | `append_block_typed`, `int_phi_dyn`, `phi_dyn` | Declared T with corresponding incoming values, predecessor and ordinal | Block input schema is public direction. Low-level dynamic helpers include parser paths. A later predecessor changes completeness, not T. |
| Br | `br`, `cond_br`, `br_call`, `cond_br_call` | None. Keep typed target to argument correspondence. | Exact i1 for conditional form. Preserve each edge occurrence and consume emission authority. |
| Switch | `switch`, `switch_dyn`, `switch_with_args` | None. Keep scrutinee type, typed constants and edge schemas. | Check case width, distinctness and targets. A dynamic case count need not erase W. |
| IndirectBr | `indirectbr` | None. Keep typed address and destination identities. | Require legal pointer and destinations in the function. |
| Ret | `ret`, `ret_void` | None. Keep function/result relationship on the operand. | Exact declared value or void. Consume the block. |
| Unreachable | `unreachable` | None | Explicit consuming terminator. |
| Call | `call`, `call_dyn`, `indirect_call`, `varargs_call` | Signature result R or no SSA result for void | Preserve fixed arguments, arity and callable contract even with runtime callee or trailing arguments. Do not reconstruct a signature from a pointer. |
| Invoke | `invoke`, `invoke_dyn` | Same return rule. Non-void result associated with normal edge. | Exceptional edge is separate. Retain ordinary and exceptional destinations and call properties. |
| CallBr | `callbr`, `inline_asm_callbr` | Eligible signature result on fallthrough and indirect edges per LLVM 22.1.4 | Preserve edge membership and availability. The broad CallBrInst return alone loses static R. Constrain eligible callees. |
| VAArg | `va_arg` | Requested admissible T | Keep operand role, explicit type and ABI context. A VaArgInstId alone does not convey T. |
| LandingPad | `landingpad` | Exact admitted exception result and clause roles | Preserve shape while clauses are incomplete. Restrict placement and personality as required. |
| Resume | `resume` | None | Preserve exception operand relationship and consume the block. |
| CatchSwitch | `catch_switch` | EH token in its legal role plus handler edges | A terminator can produce a token. Preserve parent and handler relationships. |
| CatchPad, CleanupPad | `catch_pad`, `cleanup_pad` | Corresponding EH token with pad identity | Restrict parent and arguments. A token confers no arbitrary data operations. |
| CatchRet, CleanupRet | `catch_ret`, `cleanup_ret` | None | Require the corresponding pad and destination or unwind form. |
| UserOp1, UserOp2 | No ordinary emitter | No published contract | Internal LLVM placeholders. Do not add a generic escape for them. |

## Pinned main differences

Keep the [previous reference's pinned comparison](../emission/reference.md#tracking-main)
separate from the release. This is not a claim about today's upstream head.

| LLVM change | Result rule |
| --- | --- |
| UncondBr, CondBr | Replace Br in this comparison. Neither has a data result. Retain the condition only for the conditional form. |
| BitInsert, BitExtract | Preserve the byte base for insertion and the requested result for extraction, including applicable lanes. Do not identify the LLVM byte type with i8. |

## Reproduction and scope

Use the hidden-items rustdoc JSON command in [inventory.md](inventory.md#expanded-public-signature-inventory)
and the two Instruction.def paths from the [emission study](../emission/reference.md#tracking-main).
From this directory run the following command.

```sh
python3 result_audit.py "$llvm/include/llvm/IR/Instruction.def" "$json" "$main_def"
```

Measured using the f7c163d7 production tree and Rust 1.96.0 hidden-items
JSON. The script found 381 public inherent methods on builder-family
structs, including helpers and overloads. Among 321 on IrBuilder, 33
outputs explicitly contain Value or ValueId, 30 contain a path ending
in Dyn and 33 use associated projections. These sets can overlap and
do not measure how many APIs are correct. A positioned and an ordinary
load have the same method name but different outputs. Audit both.

The 33 direct universal cases grouped by source of the missing fact:

* Integer operators (14) — int_binop_erased and the 13 int_*_dyn
  arithmetic, bitwise, division, remainder and shift methods.
* FP operators and comparisons (4) — fp_binop_erased, fp_neg_erased,
  fp_cmp_erased, int_cmp_erased.
* Selection (2) — select_erased and its fast-math counterpart.
* Aggregates (4) — extract_value and insert_value, including the
  dynamic path versions.
* Vectors (3) — extract_element, insert_element, shuffle_vector.
* Memory (3) — load, load_with_align, gep_erased.
* Conversions (3) — bitcast_dyn, cast_erased, ptr_to_addr_dyn.

Replace each path with the most precise family or role proved by that
operation. A broad opcode-driven cast dispatcher is useful in a reader,
but a stored classification tied to that operation should not become
a general operand. A known target shape wins independently of the opcode
being selected at runtime. A heterogeneous traversal can project minimal
facts without a reusable data value.

The script checks exactly one row for each release opcode, the optional
pinned-main delta and whether the named methods exist in expanded
IrBuilder impls. It also prints method-level output paths, including nested
markers. Paths do not expand aliases or normalize associated types.
One method can belong to several counts. A dynamic marker may be justified
and an instruction-specific ID can still lose a result marker. This is a
contract and signature audit. Only the linked experiments and existing
emission lab have execution evidence. It does not test emission of every
opcode. Use the earlier [expanded inventory](surface.md) for other entry
points and indirect routes.
