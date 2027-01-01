# API migration matrix

Proposal against d16a033b. The [expanded symbol index](surface.md) is the
work queue. Names in this table describe contracts. Only the linked
[external callers](examples) have been compiled. Keep the lexical and
scoped forms on the same emitter and the same classified graph.

| Current path or use | Proposed public contract | What still needs admission |
| --- | --- | --- |
| Value as a general function argument | Concrete family or a sealed capability for the operation. A generic algorithm keeps its input type parameter. | The particular role, including shape or owner only if missing |
| ValueId in a queue | InstructionId for instruction work. Typed result IDs for definitions. Equality-only Identity for sets and counts across families. | Reobserve live definitions in their owner. A key cannot be observed. |
| IsValue::as_erased and inherent as_erased / to_erased | Remove the universal conversion. Supply name, comparison, type observation, reverse users and definition as independent projections on eligible receivers. | A fresh snapshot can fail on retired or interrupted data |
| IntoErasedValue::into_erased_value, including hidden implementations | Replace each bound with the actual role. Separate input from privileged lowering. | An independent ID still needs owner and liveness checks |
| From / Into, TryFrom, Deref, extension methods, prelude and re-exports | Close automatic and explicit widening. Classify at the source or request a family-specific projection. | A genuine dynamic mismatch is a result or a non-match according to the operation |
| ViewIn::View, FunctionParam::Value, StaticVecElem::Value, IntoCallArg::Operand | Resolve family IDs to their own views. Retain exact associated types. Remove universal bounds, impls, checked raw tuple fields and hidden return methods. | Validate runtime signatures once. Keep trusted lowering separate from open adapters. |
| Typed ID lose-shape helpers, as_dyn | Explicitly retain the mathematical family, runtime type identity and applicable relations even when omitting a static marker. Prefer a generic helper if widening gains nothing. | Two unrelated dynamic inputs need equality admission |
| AccessValue, dynamic pointers, erase_schema, GepPointerId::as_value_id | Keep typed paths. Explicit schema omission keeps address space and scalar/vector form. Recover a global, instruction or comparison key directly. | Reinterpretation requires its own access contract |
| Runtime integer truncation to a known destination | Preserve the destination marker in the result. The [Mergen byte example](mergen.md) currently needs an extra conversion to recover i8. | Establish source wider than destination unless already proven for these operands. |
| Add, FP, vector, comparison and cast accessors, erased_operands | Named operands and sealed BinaryOperands, IntegerBinary or analogous capabilities. Carry exact pair and result or mask relationships. | Classified unverified input may fail a prerequisite. A common Dyn marker does not establish equality. |
| IrBuilder dynamic arithmetic and select | Bound exact scalar or vector operands on the shared emitter. Condition and arms keep their relationship to result. | Admit missing shape, lane, legality and availability facts before emission |
| Constant, poison, undef, dyn fold hooks, aggregate lowering | Keep constant-specific inspection. Parameterize known result types. Fold to the operation's exact result or decline. | Check independent custom results at the boundary. Do not create an instruction on a successful reuse. |
| Matcher::Bindings for MValue | Bind the actual input family or an operation-specific match relation. A predicate-only match can return a boolean or typed captures. | Dynamic classification belongs at the match |
| InstructionView::to_erased, attached Instruction conversion, call and invoke results | Preserve instruction observations and consuming lifecycle operations separately. Expose typed result only when it exists, with edge constraints for exceptional control flow. | Confirm signature, placement and applicable edge |
| Use::{user,operand_id,erased_operand}, Classified::operand_occurrences | Return instruction user directly, semantic role, raw or directly resolved equality key, optional defining instruction or global, and typed projections for admitted roles. | No current edit authority. Currentness and owner still matter for live queries. |
| Value::users and num_uses | Snapshot instruction users with repeats on relevant families. Separate total use count and other use kinds. | Do not infer absence of metadata or constant uses from a filtered view |
| PHI incoming lists and removal, block parameters, br_with_args, switch/invoke variants | Typed destination plus tuple where known. Otherwise bind a runtime schema and its arguments together in the owner. PHI observations retain predecessor, incoming ordinal, exact type and value. | Arity, shape, availability, same-predecessor consistency and final predecessor coverage as applicable |
| Calls, varargs, bundles, inline asm, pads | Signature-associated fixed inputs. Separate vararg rules, bundle role and ordinal, callee kinds, and pad/token capabilities. | Runtime grammar may be wider than ordinary data operands. Validate that role. |
| DebugMetadataOperand, metadata-as-value, diagnostics | Keep metadata family, referring site and operand role. Visit a bound payload or store a typed reference in the owner. Use identity or rendering for diagnostics. | Check owner, metadata legality and unresolved state separately |
| GlobalValueRef, pointer analysis, public race example | Project the direct global family or resolved comparison key. A pointer query retains pointer-specific shape. | Wrapper resolution is distinct from alias chasing or following replacement |
| SSA variables and repair, region-clone and rewrite maps | Typed source key selects associated definition type. Bind source, expected relation and destination for runtime cases. | Fresh placement, dominance, stale targets and edge-specific checks are independent of type equality |
| replace_operand_erased / replace_all_uses_with | Current typed target plus a compatible replacement. For an unknown shape let the target admit a specific proposed substitute or bind an exact relation. Keep an ordered batch inside the editor. | Recheck changed premises before publication. No public positional setter. |
| Call graph sites, memory access, instruction worklist, demanded bits | Call site, memory instruction or other exact query domain. Typed IDs and equality projections for indexing. | The [D7 finding](owner-and-type.md) requires admitting the actual owner before slot lookup |
| AsmParserContext::instruction_at and instruction_at_range | Return instruction observation directly. Use role-limited forward references for imported data. | Preserve unverified inspection and report unresolved or malformed relationships |
| Generic type discovery, type constants and layout | Exact Type observation, typed family and admitted role for use. Separate intern authority. | A type descriptor establishes neither a legal operand nor a complete schema |

### API closure test

For each row, start at a concrete input or an inferred result. Follow
associated type normalization, blanket impls generated by From, iterator
items, callbacks, errors, indexing, extension and supertrait methods,
and the umbrella crate. Attempt the forbidden use **without naming the
intermediate type**. Include downstream wrappers and same-privacy
helpers. An unnameable type, a private field, a hidden method and a
sealed trait each address different problems. None alone demonstrates
that a broad value cannot be recovered.

Test the positive path beside the refusal. Removing the old conversion
without supplying the role-specific operation is an incomplete migration.
