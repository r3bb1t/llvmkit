# What can actually return a value directly?

The prototype has a restricted append-only grammar. Matching a type
does not make the production publisher total. A method can drop its
`Result` only after **every reachable path** has no remaining refusal.
A library error cannot become an assertion, a default value, a missing
write or an error discovered when printing the module.

## An actual production caller

[Production arithmetic and names](production.rs) and the earlier
[protected memory caller](../../../record-protected.rs) compile against
the real public dependency. Run `python3 check.py 1.96.0` or
`python3 check.py stable`. Both outputs pass the LLVM 22.1.4 oracle.
Here is the production output for the arithmetic caller, with LLVMKit
production sources unchanged from `6003c745`.

```llvm
%Header = type { i32, i64 }

define i64 @measure(i64 %0) {
entry:
  %sum = add i64 %0, 42
  %sum1 = add i64 %sum, 4
  ret i64 %sum1
}
```

The caller requests `sum` first for 40 + 2. It gets a constant. It
then tries an invalid name on an actual add and gets a rejection.
Both real insertions ask for `sum`. Only those own names. It also
checks duplicate, reserved and NUL-bearing external declarations.
A mismatching request for the registered Header body fails with
`StructBodyMismatch` before a subsequent matching request succeeds.
The protected example admits a record, projects an offset, stores,
repeatedly loads and adds a host literal, and returns the final load.
That caller still uses `?` for publication.

## Decision table

In this table **publish** covers both the instruction and its required
bookkeeping. See the gate below. Direct results marked conditional are
the desired API **after** meeting that gate. Until then the narrow
failure still belongs on the effectful operation.

| Call | Static or established fact | Remaining effect and honest result |
| --- | --- | --- |
| `Context::try_current()`, `Context::scope` | Private, invariant root. No new graph. | Ordinary claim can be busy or inaccessible. Return a diagnostic. Scope uses a fresh binder and returns the callback's own result. |
| `cx.split()` | Exclusive loan of a unique root. | Direct. Disjoint left and right types borrow the parent. No additional runtime claim. |
| `entry.id(v)`, `entry.admit(&id)` | ID retains scalar type and identity separately from availability. | Retention is a direct copy of private identity handles. Admission checks owner and local function, then restores a fresh point in this append-only body. |
| `storage.resume::<S>()` | Recovery control for the sole unfinished body. | Requires an existing unfinished body of that signature and a coherent prefix. Returns a diagnostic on mismatch. |
| `storage.module()`, `module.ir()` | Completed authority permits observation. | Reopening storage checks for incomplete work. The lab string printer is an observation of complete storage. Production printing must exclude concurrent publication. |
| `declare::<S>`, `add_function::<S>` | Marker proves a supported signature. | Check actual name policy, intrinsic reservation, type materialization, target and declaration legality. Register parameters, function, uses and names together. Return a diagnostic on failure. |
| `define(&id)` | Stored ID retains exact signature. | Check owner, existence, declaration status and definition legality. An already defined or foreign ID fails. Preserve storage on failure. |
| `entry`, `with_entry`, `try_with_entry` | Consumed fresh single-body authority. The fixture body is already established. | Direct when opening an existing body position is just a move. Creating or naming a block in today's API is a publication. A [fallible callback](errors.md) propagates its own errors. Do not hide a fallible append in a getter. |
| `params`, `emitter`, `selector.then`, `as_constant_int` | Signature, loan, field tuple and current constant representation respectively. | Pure projection, reborrow, path construction or query in this grammar. Direct. Absence of a constant is a normal query result. No implicit cast or symbol lookup. |
| Typed literal or `literal(n)` | Exact i64 bits. | The lab carries immediate bits. Creating a real constant may intern a type, value or use. Materialize only on an admitted path. The public operand conversion should be sealed and pure. |
| `int_add`, `int_mul`, `int_and`, `fneg`, helper calls | Available inputs at this point with the precise operation's shape. | Conditional direct result. A trusted fold may reuse a value or intern a constant expression. Otherwise publish the typed operation and its uses. Return the same exact result shape. A restricted helper inherits these effects. |
| `int_add_named`, `int_add_with` | Same operand rules. Only permitted properties. | Name selection is insertion-only. Suffix exhaustion and any genuine folder refusal still require a diagnostic. Only the detailed form needs to distinguish inserted from reused. |
| `zext_to`, `match_width`, `with_same_width` | Inputs are available. | Reject invalid direction or width before the cast. Then publish it. Check relation once at binding, before invoking a callback. A mismatch emits nothing. Exact loop steps require no more equality tests. |
| `low_word` | All exact runtime sources in this fixture are wider than 64. | Publish a truncation. Direct conditional on publication and the range proof. For general widths require direction admission. |
| `alloca::<T>()` | A declared schema is known. | In general **fallible**, even for static T. Register or resolve its actual body and admit the target, size and alignment. Then publish. An already admitted layout avoids repeated registration. |
| `field_gep`, `array_gep` | Legal field chain or array and explicit integer index. | Conditional direct. Intern index constants, preserve address space and leaf layout, derive valid alignment and publish. No implied inbounds or dereference guarantee. Dynamic field numbers need separate admission. |
| `load`, `store` | A typed address and exact value where required. | Conditional direct value or unit. Publish a real access. Literal stores also materialize the literal. No guarantee of initialization, alias freedom or source-language safety. |
| `ret`, `ret_void` | Consumed open block with precise return role. | Conditional direct parent for the sole block. Publish the operand use and terminator once. No check repeated at finish. If publication can still fail, preserve the incomplete state and report that failure at return. |

## Source trace and release conditions

Production links below refer to `crates/llvmkit-ir/src`. rust-analyzer
definition requests followed the declaration projection, schema mint,
array handle, named insertion and publication gate.

1. [Module declarations](../../../../../../crates/llvmkit-ir/src/module.rs).
   `add_typed_function_of` projects the real `FunctionSignature`.
   `check_function_name` checks coherence, spelling, reserved names,
   duplicates and revision capacity. The lab uses exact external
   declarations. If a fresh global spelling is requested separately,
   apply the [agreed global rules](../../decisions.md#duplicate-names).
   Never silently bind an existing external symbol under a changed name.
2. [Positioned operations](../../../../../../crates/llvmkit-ir/src/ir_builder/position.rs).
   `admit_alloca` checks the target alloca address space, mints a
   schema, checks sizedness and illegal target extensions and obtains
   alignments. `field_gep` currently builds index constants within
   publication. `store` can materialize a literal there. A typed pointer
   alone cannot eliminate those writes.
3. [Arithmetic and return](../../../../../../crates/llvmkit-ir/src/ir_builder.rs).
   `int_binop_outcome` checks broad widths, consults the opcode-specific
   folder, validates a replacement and requests the name on insertion.
   Protected `int_add` plans operands first and still calls
   `require_publishable` on the fold path.
   [constant_add_admitted](../../../../../../crates/llvmkit-ir/src/constant_fold.rs)
   can intern a constant expression with operand uses. The trial's
   wrapping i64 folder proves none of the other folder cases. Dynamic
   return admission in `ret` is separate from `append_ret`.
4. [ValueSymbolTable](../../../../../../crates/llvmkit-ir/src/value_symbol_table.rs).
   The agreed local-only builder policy replaces NUL with underscore
   before collision handling. It is a documented spelling policy.
   Production currently rejects NUL. Do not apply this change to
   external symbols. `select` can exhaust the finite suffix space and
   `insert_local_name` publishes both the instruction and the binding.
   Keep a real error until a terminating selection rule including
   representation limits is established. Never suppress or drop a name.
5. [PublicationAuthority](../../../../../../crates/llvmkit-ir/src/module/publication_authority.rs)
   and [the error types](../../../../../../crates/llvmkit-ir/src/error.rs).
   `begin_publication` can reject interrupted state, printing and
   revision exhaustion. It arms interruption until completion.
   Exclude printing by construction, use an identity mechanism without
   recoverable exhaustion on the direct path and keep untrusted callbacks
   outside writes. Prove the private commit covers the node, constants,
   uses, names and completion without a mid-write failure. An exclusive
   borrow alone cannot do that. Reuse the [caught-unwind evidence](../../validity/construction/publication.md)
   and [production fault tests](../../../../../../crates/llvmkit-ir/src/ir_builder/emission_fault_tests.rs)
   as gates. General allocator failure policy does not cover a checked
   revision overflow, a callback unwind or a semantic validation error.

The trial uses private raw words, formatting and vectors to test caller
signatures. Those private rows are **not** the D13 production issuer.
Keep the earlier [typed issuer](../internal.md), a single authoritative
graph and its stronger construction invariants. No panic-freedom claim
follows from these experiments.
