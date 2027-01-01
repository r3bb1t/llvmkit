# Which question marks survive?

[Decision guide](REVIEW.md) · [D18 publication conditions](../architecture.md#one-immediate-emission-path)
· [original operation matrix](../publication/matrix.md) · [symbol client](examples/symbols.rs)

**Target contracts.** Direct means every semantic and publication precondition
in the specified domain has a constructive proof. A failed const evaluation
prevents an executable. It cannot catch a runtime error. A reachable
library panic disqualifies the implementation with *either* return type.
Allocation under the agreed process OOM policy is separate from representable
capacity, reference count, stack, count, alignment and layout failures.

## Separate creating from finding

```rust
// Compiled forms in this lab, inside a valid binding.
let mut b = m.fresh::<fn() -> i32>().entry();
let answer = b.int_add(40i32, 2u32);
b.ret(answer);

let d = m.declare::<fn(i32, u32) -> I<32>>("sum")?;
let f = m.define(&d)?;
let (a, b) = f.params();
let mut entry = f.entry();
let value = entry.int_add(a, b);
entry.ret(value);
```

| Intent | Public direction | Why |
|---|---|---|
| New movable independent owner supporting compact escaping IDs | `ModuleBuilder::new()?` | The non-reusing finite issuer can return its last tag. The [seeded production issuer](../publication/limits.md) refuses the next two requests. No requirement for a new tag per function, block, variable or instruction. A root that forbids every escaping key can avoid this problem, but changes the requested session contract. |
| New anonymous type expression | Direct for closed intrinsically eligible forms | No symbol lookup. Canonicalize math under the owner on first actual use in the same total publication path. No second user registration. `I<0>` and a field path rooted at another record fail compilation on the tested paths. |
| Fresh internal definition, no user name | `m.fresh::<fn(...) -> ...>()` direct | Sealed static signature and closed ABI, no external spelling or duplicate test. Start one pending body immediately. Numeric printer slots follow the module order. They are neither names nor identity. Never print an unfinished internal function as `declare internal`. LLVM rejects it. |
| New exact external definition | `m.add_function::<S>("sum")?` | A second "sum" collides even with the same S. A global named sum occupies the same namespace. Empty, embedded NUL or reserved llvm.* definition can fail earlier. This operation must create a distinct function at exactly that symbol. |
| Exact declaration only | `m.declare::<S>(name)?` | Same collision, even with an existing compatible declaration. It creates a distinct declaration. An unnamed internal forward intent belongs in pending graph state until defined. Do not invent a linkable name. |
| Static name | `const N: Name = ...` then `m.vacant(N)?.function::<S>()` | A constant check removes invalid spelling only. Two independent libraries can both choose N. With a single exclusive vacancy, consuming it cannot collide. The example uses const evaluation. A production const-only initializer must have no runtime panic path. For ordinary calls keep the one-step method. |
| New first symbol in a provably empty namespace | Could return directly for a validated ordinary name | One-shot empty-owner typestate and exclusive namespace. No such proof on a general mutable module. Reject growing type lists of names, mandatory tokens and special first-function public ceremony. |
| Find and bind existing | `lookup::<S>(name)` with distinct absence and incompatible cases | "missing" is absent. "sum" can be data, have incompatible arity, AS, calling convention or ABI attributes. A bare LLVM ptr type cannot establish a nominal access agreement. Use a single domain error for a required lookup. Offer `Option` only for pure absence, such as a prior untyped symbol search. |
| Define exactly this declaration | `m.define(&d)?` for independent keys | A clone of the knowledge may refer to another owner or an already defined symbol. A sole, owner-bound vacant definition authority can define directly. A shared key or the same Rust signature proves neither. No `d.typed()`. |
| Resume an unfinished point | `m.resume(&id)?` or checked visit | Foreign body, previously returned block or a stale incarnation. The transcript deliberately refuses a joined block as a fresh entry. General visits use the actual point. A known open local writer needs no resume check. |
| Direct call | `let f = b.bind_callee(&d)?; b.call(&f, args)` | A declaration from another module has the same Rust type. Bind once per applicable owner and ABI evidence. Carry it across compatible local operations. An already owner-bound callee needs no new check. A one-use checked shorthand may combine the two. |
| Unnamed local operation | Direct on the closed path | No name policy. Optional `_named` requests the established LLVM local naming protocol. Example refusals are embedded NUL and exhausted collision sequence. Do not silently sanitize input or rename an exact requested external symbol. A reused value consumes no local name. |

This distinguishes **required external identity**, **unnamed internal fresh
identity**, and the existing explicit request for **LLVM local naming**.
An external symbol spelling alone cannot prove resolution at link or run
time. The LLVM [oracle](oracle.py) checks duplicate internal and external
cases, numeric strings vs slots, declarations and reserved definitions.
Exactness here is an explicitly stronger contract than LLVM's uniquing.
An API for LLVM-style symbol suggestions would have to say that it
requests a suggestion. It is unnecessary for ordinary exact construction.

### Atomic typed declarations

[Production](../../../../../crates/llvmkit-ir/src/module.rs) currently adds
a raw declaration before finishing a typed binding. The production
[refusal tests](../../../../../crates/llvmkit-ir/tests/function_declaration_authority.rs)
exercise downstream validation or retention refusal. No amount of infallible
syntax repairs that sequence. Eliminate those post-publication hooks from
ordinary signatures.

1. Accept a data description of parameters, result and ABI roles. Validate
   dynamic inputs and normalize the entire sequence before attaching a
   declaration. Use the same closed operation for header, typed ordinal
   projections, call eligibility and return. User declarations may supply
   schemas. They cannot implement the lowering, wrap parameters or relabel
   outputs. Generated field metadata needs the same protection.
2. Stage owner-qualified identity, parameter storage, the exact symbol
   insertion if applicable and all structural registrations. Publish as
   one prepared change using the consolidated no-refusal commit discipline.
   Prepare extensible input before it. If an external notification is
   needed afterward, return the committed key independently of its result.
3. Project bound parameters by construction. The transcript uses sealed
   ordinal expansions and no iterator in [symbols.rs](src/symbols.rs).
   The production [next_function_param](../../../../../crates/llvmkit-ir/src/function_signature.rs#L1365)
   matches iterator exhaustion with `unreachable!`. The private validated
   tuple path intends equal cardinality. The hook failure is a different
   issue. We found no reachable exhaustion in that path. D18 still forbids
   that branch. Keep a shaped store or typed projections from the creating
   definition. Validate a dynamic list before binding and expose only a
   bounded iterator or checked arbitrary index. Retain the independent
   signature verifier to detect a wrong ordinal with the same type.

For the closed construction domain this removes a **semantic** source of
partial declarations. The experiment does not prove atomic installation
in the production graph. Abandoning a successfully started body still
leaves a real unfinished definition. A callback that can reject only
*after* inspecting a live new declaration necessarily has a post-commit
effect. It cannot be part of this atomic API.

## Other boundaries in the examples

Each row describes where a failure actually lives. Separate independent
inputs from established operands even if an example deliberately visits
both paths.

| Input | Strongest result and a concrete refusal where retained |
|---|---|
| Static widths, same shape operations, eligible casts, fixed fields | Direct. `zext::<i32>` on i64, an address-space mismatch or an out-of-range ordinal is a compiler rejection. A bare 7 in the tested i64 overload also fails type checking. No retry by converting an i32. |
| Raw width for extension | `Extension::from_i64(n)?` or independently `zext_to(x,n)?`. 64 is no extension, 8,388,609 exceeds the LLVM maximum. If one choice drives both operations, admit it **once** and use `plan.with`. It removes both per-use results and the equality check. |
| Two separately discovered shapes | `match_width(a,b)?`. Legal widths 137 and 139 differ. This failure in frontend.rs leaves two valid extensions, no add. Reopen the saved pair directly. Newly admitting that pair after a visit checks both endpoints, never width equality again. |
| Literals | Direct native exact-width values, representable static bit patterns and i64 into a witnessed wider signed domain. A runtime unsigned 256 for i8 cannot fit. `unsigned_like` refuses. A signed −65 for i7 fails const evaluation. An explicitly requested wrapping operation would be a different contract. |
| Static allocation or access | Direct for a closed layout-independent proof or compatible fixed policy. Ordinary `Ptr<T>` alone provides no such proof. For a registered nominal body, opaque %R may still be undefined, or a previous %R may have different fields. Dynamic counts can exceed target index limits. A 2²⁸-element i64 array spans 2³¹ bytes, over the signed 32-bit bound in the probe. |
| `Words::on64/on32` | Prove array size and the existence of a first slot once. Zero gives no first element and u64::MAX words overflow. A zero-length array itself remains a valid type. `buffer(&plan)` is direct on a compatible target. No stack capacity or dereferenceability promise. |
| Opaque memory access | `p.interpret::<i32>()` is direct under the fixed policy. Runtime `interpret_integer(0)` is invalid. Extending an independently loaded i64 to i64 is invalid. The example's 37 is a deliberately dynamic path. For a constant 37 use `interpret::<I<37>>()` and `zext::<i64>` directly. |
| Persistent operand, variable, SSA retention or global | `admit`, `admit_pointer`, `admit_pair`, `global`, `admit_variable` and `resolve_ssa` need provenance and applicable use evidence. A valid key from the other function or module, an erased slot, a sibling definition, or a retired SSA history fails respectively. Continuing with the original operand in the same point needs no round trip. |
| Variables | Direct construction for a legal unnamed schema, initialization and explicit poison policy. An unresolved read may encounter an uninitialized incoming path or an incompatible pending input. A complete initialization proof removes the first refusal, but independently possible PHI placement or use failures still count. |
| Branch and return | Direct for closed contracts with stable destination, source, argument, arity, PHI capacity and pending demands proved. Return consumes the writer. Two cases labelled 1 in an arbitrary switch are a real collision. Repeated destinations must also agree on values for repeated edges from the same predecessor. Sealed destinations reject late edges. Preserve open authority on refusal. |
| Dynamic calls and bundles | Runtime `[i64,i64]` does not match `(i32,i64)`. Reject before insertion. An operand count including the callee and all bundle inputs can exceed LLVM's User representation. Validate tag-specific constraints separately, e.g. two deopt bundles on one call. Static eligible packs within bounds omit that check. |
| Checked ID resolution, classified inputs | An AddId from another owner must fail even under Verified. Once resolved on a coherent verified graph, iterate known roles directly. Imported, unverified data may have a bad PHI count, stale referenced definition or a wrong role type. Validate or retain the checked path. |
| Completion and readout | No end ceremony after `ret`. `ir()?` is this transcript's whole-module export. An unfinished block after the unequal-width refusal is a concrete counterexample to unconditional complete export. Production also retains independent verification, printing and I/O errors, e.g. a closed output pipe. |
| External code | The session callback deliberately returns Interrupted after one add. The driver parser rejects a line without a separator or a nonnumeric width. A worklist sink can refuse a bounded insertion. Propagate the caller's own error only for a fallible sink. Infallible sinks and pure classifications add none. |

The old [real reader](current.rs) deliberately exercises checked legacy
builder and parser interfaces. A runtime parameter index 2 on a binary
function is absent. A pointer parameter fails integer conversion.
Positioning on a closed block fails. A malformed text module fails parsing
and an imported instruction using a non-dominating definition can fail
verification. The static replacement removes the lookup, conversion and
positioning from normal construction. It does not inherit every `?`
written to use the old library.

**D18 release stop.** No proof here covers total segmented storage,
interning, names, use links, revision arithmetic, iterative destruction,
unbounded input depth, custom code or unwind cleanup. Until each path
passes the [existing gates](../architecture.md#ci-acceptance-gates),
the proposed direct form cannot ship on that implementation. A refusal
must be returned at the real boundary. Calling a fallible function and
asserting success or recording an error to report later violates the proposal.
