# Writing instructions in LLVMKit

**Proposed interface for review.** The examples in [the external
lab](lab/examples) compile. This reference also specifies future
operations beyond the prototypes. It describes the success type
of each operation. Read [when a call can fail](#when-a-call-can-fail)
before treating that as an unconditional return type.

[Start](#one-writer) · [Numbers](#arithmetic-and-predicates) ·
[Casts](#conversions) · [Vectors and aggregates](#selection-and-projection) ·
[Memory](#addresses-and-memory) · [Atomics](#atomics) ·
[Control flow](#control-flow-and-phi) · [Calls](#calls) ·
[Exceptional paths](#specialized-receivers) · [Version differences](#tracking-main)

## One writer

```rust
fn build_function(module: ModuleBuilder<'_>, d: Declaration) -> ModuleBuilder<'_> {
    module.define(d, |function| {
        let mut entry = function.append_block();
        let (x, y, _) = entry.params();
        let a = entry.int_add(x, y);
        let b = entry.int_mul(a, 2i64);
        let c = entry.int_add(a, b);
        entry.ret(c)
    })
}
```

In this runnable grammar the declaration specifies a fixed signature,
including an extra condition. The [full caller](lab/examples/application.rs)
uses application state, helpers and a loop. For a **direct** body the
opening is the only change.

```rust
make_guard!(function_id);
let function = module.add_function(d, function_id);
let mut entry = function.append_block();
let (x, y, _) = entry.params();
let sum = entry.int_add(x, y);
let module = entry.ret(sum);
```

The [mixed loop](lab/examples/signatures.rs) supplies the current
signature in the declaration and removes the fixture condition.

```rust
make_guard!(identity);
let f = module.add_function(d.typed::<fn(i64, i64) -> i64>(), identity);
let mut entry = f.append_block();
let (x, y) = entry.params();
let sum = entry.int_add(x, y);
let module = entry.ret(sum);
```

A declaration specification can be
reused. An existing module symbol carries a separate owner and identity.
Turning that symbol into a definition requires unique access to its
available body slot. See [ownership and tradeoffs](ownership.md).

**Every row below applies in both styles.** The receiver is the open
block. The tables omit the `entry.` prefix. A closure can take that
same block by value, or borrow it for a portion of the body.

| Intent | Direct | Scoped |
| --- | --- | --- |
| Emit, then keep using the result | `let a = entry.int_add(x, y);` | `let a = entry.with(\|b\| b.int_add(x, y));` |
| Borrow for a helper | `advance(&mut entry, offset)` | `entry.with(\|b\| advance(b, offset))` |
| Terminate | `entry.ret(value)` | `module.define(d, \|f\| end(f.append_block(), 4))` where end consumes its block |
| Visit a discovered block | `let b = f.block(label, fresh)?;` | `f.with_block(label, \|b\| { end(b, 4); })?` |

The last row uses optional lookup in the lab. A borrowed `with` cannot
move out a terminator. Use an owning callback when closing a block.
A callback that freshly opens a visit also prevents its local operands
escaping. Ordinary reborrows of an existing visit preserve its brand.

### Reading types

- `V<T>` abbreviates `Value<'visit, T>`, an exact available operand. The
  value is independent of each short mutable method borrow. `I`, `F`,
  `P<S>` mean an integer width, FP kind and opaque pointer in space S.
  `Vec<E, L>` here means the lab's `Vector<E, L>`, where L is `Len<N>`
  or `ScalableLen<N>` and positive. A scalable length varies by the
  target's vscale.
- For arithmetic rows, `T` can be scalar or a vector of the specified
  element category. `M<T>` is i1 for a scalar and a vector of i1 with
  the original count and scalability for a vector. Rust `bool` names i1.
  `x, y: T` means both are usable as exactly T at this point. No
  untyped public value, implicit extension, truncation, splat or conversion
  between different FP kinds. A sealed literal adapter accepts an exact
  native shape. Use `4i64` when inference would otherwise be ambiguous.
- `A<T,S>` means one opaque pointer with a separate admitted access
  schema T, space S and justified alignment. Read `Address<'v,i64>`
  for the common scalar case. `A` carries no guarantee that dereferencing
  the pointer in the executing program is safe.
- `C` is the receiver's actual destination on termination. It can be
  inferred, returned generically or ignored for a borrowed visit.
  `Label<Q>` is a target in this function with an input tuple Q.
  A plain stored block ID must first be resolved in its owner.

### When a call can fail

The following rules apply to **each** row, including calls made through
a scoped receiver. The row's last column lists any additional effects
or properties. A caller supplies no switches to disable checking.

| Effect | What immediate success establishes | Remaining reason for error |
| --- | --- | --- |
| Foldable | A typed result, either a permitted replacement or one newly installed definition | Replacement constants, types and use registration can still need publication. An inserted operation has the write effects below. |
| Write | One typed instruction, its exact operand occurrences and any requested result name are visible | Until the real writer is total, retain the actual publication error, including interruption or a representational limit. |
| Edge | A consuming write that includes the successor occurrences, inputs and any required suffix | A dynamic target, case set, argument relationship or ABI can fail admission before consumption. Keep the compound write protected. |
| Projection | A read of facts already present, no new instruction | Admitting a separately held ID, unresolved schema or unchecked relationship can fail. |

Proposed direct results require **all** actual effects of that call to
be total. On the current protected writer, even the arithmetic in the
first example can need `?`. See [the production comparison](memory.md).
Do not move a per-write risk into `finish`, a callback exit, or a later
operation. A caller-supplied resource budget, if present, is distinct
from ordinary Rust allocation. No result signature proves panic freedom.

### What carries forward

For every `V<T>` below, retain exact T, including actual dynamic
dimensions, across compatible appends and short reborrows. For every
address retain the established schema, space and justified alignment.
Appending another instruction cannot change the type or relative
order of earlier definitions. A store can change what a later load
reads. A new predecessor can change the set of PHI inputs. Neither
changes an already established result type.

| Saved form | Persists across a new visit | Needs evidence at the next use |
| --- | --- | --- |
| Typed value ID | Exact definition or constant identity, owner, type and any retained nominal key | Membership, liveness and availability here. A scoped equality brand cannot leave its binder alone. |
| Typed address ID | Pointer identity, exact selected schema, space and stable justified alignment | Pointer availability, plus any stronger access-specific requirement. A plain pointer ID cannot recover a discarded schema. |
| Typed instruction ID | Exact inserted opcode, owner and typed projections, including any result type | Resolve for current operands, flags, name and parent. A value ID alone promises no instruction. |
| Block and PHI IDs | Identity, function and established input shapes | Whether a block is still open, current predecessors and completeness. No snapshot of incoming values is implied. |
| Callable ID | Symbol and its admitted signature, convention, space and stable ABI contract | Current membership, compatible call site and any additional promise about an indirect target. |

Return and other void instructions have no value ID. A consuming
terminator can expose a typed instruction through later traversal.
No “last instruction” lookup is necessary for a computation.

### Names, flags and inserted instructions

```rust
let a = entry.int_add(x, y);
let b = entry.int_add_named(a, y, "subtotal");
let outcome = entry.int_add_with(b, x, AddOptions::default().nsw().named("total"));
let total = outcome.value();
```

Use the base method for the value. Keep the last-argument `_named`
form for nameable results. Use **one** `_with` form for typed properties
and detailed outcomes. Pass default options when only the insertion
outcome matters. For a foldable operation match `Emission::Inserted(op)`
or `Emission::Reused(value)`. The inserted variant alone provides the
requested instruction's identity. A replacement can itself be an
older instruction result. No name, flags or body revision are applied
to that older definition. For an always-inserted operation the detailed
form can return the typed instruction directly. For a consuming
operation preserve C, with a typed instruction alongside it only
if a detailed form is justified. No naming on a void instruction.

> [!WARNING]
> A requested name can differ from the final name. Apply the
> [agreed NUL and collision policy](../decisions.md#duplicate-names)
> on insertion. Replace NUL with underscore, then resolve duplicate
> spellings like LLVM. The laboratory's static fixture strings do
> not implement that policy. The intended name parameter is `&str`.

Flags are explicit semantic promises. The type system can prove a flag
is allowed here. It cannot prove every runtime input satisfies it.
No flags are inferred from how a Rust literal was spelled. Folders
must preserve the exact result contract or decline.

## Arithmetic and predicates

| LLVM opcodes | On the block, with inferred result | Restrictions and admission | Effects and properties |
| --- | --- | --- | --- |
| Add, Sub, Mul | `int_add(x,y)`, `int_sub(x,y)`, `int_mul(x,y)` → `V<T>` | Same integer T. Match independent runtime widths once. | Foldable. `nsw`, `nuw`. |
| UDiv, SDiv, URem, SRem | `int_udiv`, `int_sdiv`, `int_urem`, `int_srem` on x,y → `V<T>` | Same integer T. The operation chooses signedness. | Foldable. `exact` only on the divisions. |
| Shl, LShr, AShr | `int_shl(x,n)`, `int_lshr`, `int_ashr` → `V<T>` | Shift amount has the same LLVM integer shape as x. | Foldable. Left shift accepts no-wrap. Right shifts accept `exact`. |
| And, Or, Xor | `int_and(x,y)`, `int_or`, `int_xor` → `V<T>` | Same integer T. | Foldable. Only OR accepts `disjoint`. |
| FAdd, FSub, FMul, FDiv, FRem | `fp_add(x,y)`, `fp_sub`, `fp_mul`, `fp_div`, `fp_rem` → `V<T>` | Same FP type and lanes. Equal storage width does not make distinct FP formats interchangeable. | Foldable. Fast-math flags. |
| FNeg | `fneg(x)` → `V<T>` | Floating scalar or vector. | Foldable. Fast-math flags. |
| ICmp | `icmp(IntPredicate::Slt,x,y)` → `V<M<T>>` | Agree on integer shape or pointer shape including space. Require an integer predicate. | Foldable. `samesign` only in its legal domain. |
| FCmp | `fcmp(FloatPredicate::Olt,x,y)` → `V<M<T>>` | Same FP shape. Ordered and unordered tests are explicit. | Foldable. Fast-math flags. |
| Freeze | `freeze(x)` → `V<T>` | Admitted first-class freeze operand, exclude unsupported special types. | Write in the default design. Do not identify distinct freezes merely because their source matches. |

Expose `int_neg(x)` as subtraction from zero and `int_not(x)` as XOR
with all ones, including vectors. Their detailed results identify
the actual opcode if inserted. Supply flag options only for the
underlying operation. Unusual widths use `Width<N>` and exact bit
patterns, with explicit construction for arbitrary-width constants.
A primitive i64 cannot stand in for an i137. Accept LLVM's legal
integer range, checked at compile time for static widths and on
admission for runtime widths. Never clamp.

```rust
let wide = entry.zext::<Width<137>>(x);
let total = entry.int_add(wide, wide);
let narrow = entry.trunc::<i64>(total);
let score = entry.sitofp::<f64>(narrow);
let negated = entry.fneg(score);
let test = entry.fcmp(FloatPredicate::Olt, score, negated);
let result = entry.select(test, narrow, x);
```

For dynamic input, `entry.match_width(a,b,guard)?` or
`entry.with_same_width(a,b,|e,x,y| ...)?` establishes shared width.
[The same generic helper](width.md) then adds and multiplies without
another check. Only the original unpaired shape needs the comparison.
For general vectors a match must include element type, minimum count
and scalability. A value used twice already agrees with itself. A
future single-value binder can expose this without comparing it to a
second value.

Integer division by a runtime zero, poison from an oversized shift
and an unsatisfied no-wrap promise are semantic issues. Apply LLVM's
specified behavior. Do not insert a guard, change a flag or replace
a dangerous operand to obtain structural validity.

## Conversions

The type argument is the **destination**. For an elementwise vector
conversion the input determines the lanes. A shape-changing bitcast
instead names its whole destination. Unary operators take one available
input. The result ID retains that exact destination. No choice between
signed and unsigned, or zero and sign extension, is implicit.

| LLVM opcodes | On the block, with inferred result | Restrictions and admission | Effects and properties |
| --- | --- | --- | --- |
| Trunc, ZExt, SExt | `trunc::<D>(x)`, `zext::<D>(x)`, `sext::<D>(x)` → integer D in the original lanes | Integer elements. Destination strictly narrower for truncation and strictly wider for extension. Admit unknown direction or size once. | Foldable. Truncation has its own wrap flags. Zero extension accepts `nneg`. |
| FPTrunc, FPExt | `fptrunc::<D>(x)`, `fpext::<D>(x)` → FP D in the original lanes | FP source and destination. Require the correct strict size ordering. | Foldable. Fast-math flags. |
| FPToUI, FPToSI, UIToFP, SIToFP | `fptoui::<D>`, `fptosi::<D>`, `uitofp::<D>`, `sitofp::<D>` on x → D in the original lanes | Source and result categories follow the opcode. Out-of-range execution is separate from shape validity. | Foldable. Only unsigned integer to FP accepts `nneg` here. |
| PtrToInt, IntToPtr | `ptr_to_int::<D>(p)`, `int_to_ptr::<S>(x)` → integer D or `P<S>` in the original lanes | Match scalar or vector kind. Spell the destination space. Respect target pointer restrictions. | Foldable where legal. No access schema or callable contract follows automatically. |
| PtrToAddr | `ptr_to_addr(p)` → address-width integer in the original lanes | Source pointer space and active DataLayout determine the address width. Keep actual runtime bits if unknown statically. | Foldable where legal. Address bits have their own meaning. |
| BitCast | `bitcast::<D>(x)` → `V<D>` | Eligible non-pointers require equal total bit size including scalability. Pointer casts require both sides pointers in the same space and matching counts, including LLVM's scalar ↔ fixed single-lane exception. | Foldable. A no-op may return x. No pointer/integer shortcut. |
| AddrSpaceCast | `addr_space_cast::<S>(p)` → `P<S>` in the original lanes | Different spaces, matching pointer lane count. Check any dynamic space relation. Target-specific meaning remains a caller concern. | Foldable where legal. Re-establish any space-sensitive access evidence. |

Prefer existing exact relations such as `WiderThan`. The trial also
tests inline const checks at monomorphization. `cargo check` alone may
miss these errors. For a runtime destination, a checked constructor
such as `zext_to(x,bits)?` combines width admission with the one
requested conversion. This difference is justified by a real input.
Avoid an entire family of `_dyn` arithmetic methods.

## Selection and projection

| LLVM opcodes | On the block, with inferred result | Restrictions and admission | Effects and properties |
| --- | --- | --- | --- |
| Select | `select(c,yes,no)` → `V<T>` | Exact same selectable T. Scalar i1 chooses a whole value, including a vector. A vector mask must match data lanes exactly. | Foldable. Fast math only for supported floating results. Retain common justified address facts only. |
| ExtractValue, InsertValue | `extract_value(r,key)` → `V<FieldOf<R,K>>`. `insert_value(r,v,key)` → `V<R>` | Exact nominal field selector and compatible v. For nested paths project each step. A runtime path must be nonempty, index aggregates within bounds and resolve to a legal LLVM constant index list before emission. | Foldable. Preserve the selected schema or complete aggregate respectively. |
| ExtractElement, InsertElement | `extract_element(vec,i)` → `V<E>`. `insert_element(vec,x,i)` → `V<Vec<E,L>>` | Integer scalar lane index. x has element type E. Fixed or scalable L. Out-of-range lane execution has LLVM poison semantics. | Foldable. Preserve L on insertion. |
| ShuffleVector | `shuffle_vector(a,b,mask)` → `V<Vec<E,N>>` | Both inputs are the same `Vec<E,L>`. A checked i32 mask determines N and preserves scalability. Fixed entries select a legal input lane or poison. Scalable masks are restricted to LLVM's uniform zero or undef/poison forms. | Foldable. The result count can differ. Never synthesize a hidden second input. |

```rust
let seed = entry.poison::<Vector<i64, ScalableLen<4>>>();
let vec = entry.insert_element(seed, x, 0);
let broadcast = entry.shuffle_zero(vec, vec, ScalableLen::<4>);
let twice = entry.int_add(broadcast, broadcast);
let mask = entry.icmp(IntPredicate::Slt, twice, broadcast);
let lanes = entry.select(mask, twice, broadcast);
let first = entry.extract_element(lanes, 0);
```

The example's `shuffle_zero` is a narrow probe. Prefer one general
`shuffle_vector` with a typed zero-mask constructor for the final API.
A runtime SSA integer is legal for lane extraction. A nonconstant SSA value
cannot stand in for an aggregate field ordinal. Keeping this difference
visible prevents a particularly easy mistake.

## Addresses and memory

```rust
let page = entry.alloca::<Page>();
let header = entry.field_gep(page, PageFields::HEADER);
let offset = entry.field_gep(header, RecordFields::OFFSET);
entry.store(x, offset);
let old = entry.load(offset);
let next = entry.int_add(old, 4i64);
entry.store(next, offset);

let counters = entry.field_gep(page, PageFields::COUNTERS);
let slot = entry.array_gep(counters, index);
entry.store(next, slot);
let raw = slot.pointer();
let interpreted = entry.interpret::<i64>(raw);
let current = entry.load(interpreted);
entry.store(next, interpreted);
```

As in [the runnable example](lab/examples/memory.rs), choose a valid
index for the actual access and initialize the slot before reading it. The typed address proves a schema.
A GEP computes an address without accessing memory.

| LLVM opcodes | On the block, with inferred result | Restrictions and admission | Effects and properties |
| --- | --- | --- | --- |
| Alloca | `alloca::<T>()` or `array_alloca::<T>(n)` → `A<T,S>` | Admitted stack layout, sized eligible T, scalar integer count and target alloca space. Admit unresolved or external schemas before use. | Write. Respect stack placement, preferred versus ABI alignment and the chosen space. Special ABI modes such as inalloca require dedicated rules. |
| GetElementPtr | `field_gep(p,key)` → `A<FieldOf<T,K>,S>`, `array_gep(p,i)` → `A<E,S>`, `gep(p,path)` → selected scalar or vector address | Sized indexable source, compatible input space and valid path. Check unknown selectors, layouts, index kinds and lane relations once, before folding. | Foldable. Explicit GEP no-wrap and inbounds promises. Preserve selected physical type, nominal schema when established, space and derivable alignment. |
| Load | `load(p)` for `A<T,S>` → `V<T>` | Legal sized load through one pointer. Scalar address can point to vector or aggregate data. | Write. Alignment and volatile. No automatic reuse of an earlier load. |
| Store | `store(v,p)` → `()` | Exact compatible T with the admitted access schema. A literal needs the declared physical shape and its authorized schema adapter. | Write. Alignment and volatile. No arithmetic result. |

**Admitting a path.** A typed field selector belongs to the exact schema,
even if a different struct has the same physical representation. A
runtime struct field number selects a checked constant i32 ordinal, or
a legal constant splat where appropriate. The lab's `field_at(p,n)?`
returns an enum distinguishing the available field schemas. A general
runtime path can instead return an address carrying its exact runtime
type for later narrowing. A runtime SSA array index is legal and
requires no structural bounds test. Indexing past the object can
invalidate an inbounds promise or a later access.

For `gep`, the leading index steps over objects of the declared source
type. The field and array helpers explicitly mean projection **within**
one object and include the leading zero. Traversing a pointer-valued
field requires an explicit load and an access interpretation before
continuing. A vector base or vector indices produce a vector of pointers.
Every vector dimension must agree including scalability. Keep scalar
`load` and `store` unavailable on that result. Reject GEP into a
struct containing scalable vectors even in a case where it is sized.
The production `IrField` bound currently excludes `[Record; 4]`.
See [the isolated rejection](memory.md).

**Alignment.** A bare opaque pointer needs explicit interpretation.
It carries no automatic natural alignment. For ordinary memory use the
strongest stable established alignment, down to explicit align 1,
including packed fields and dynamic offsets. A promised higher alignment
must be spelled explicitly. Validate the numeric alignment and its LLVM
limit. A well-formed promise can still be false at execution. Derive
access byte extent from the access type, separately from allocation
stride. Keep bit and byte units and fixed versus scalable sizes distinct.
Do not attach alignment inferred solely from the predecessors seen so far.

## Atomics

Use dedicated domains from [LLVMKit's semantic contracts](../../../semantic-instructions.md#related-m6-public-contracts).
Every address here is scalar. Require a legal fixed total bit size,
at least a byte and a power of two. Check unknown layout, alignment
and synchronization scope before writing. Atomic access has distinct
requirements from ordinary align 1. Require sufficient evidence or
an explicit legal promise. Volatility is independent of the ordering.

| LLVM opcodes | On the block, with inferred result | Restrictions and admission | Effects and properties |
| --- | --- | --- | --- |
| Fence | `fence(order)` → `()` | Acquire, release, acquire-release or sequentially consistent. | Write. Scope, no address or volatility. |
| AtomicRMW | `atomic_rmw(op,p,x,order)` → old `V<T>` | Use a typed operation whose argument and memory word agree. At least monotonic. Choose a legal category below. | Write. Ordering, scope, alignment and volatile. |
| AtomicCmpXchg | `cmpxchg(p,expected,new,success,failure)` → `V<CompareExchange<T>>` | Same eligible scalar integer or pointer T. Success at least monotonic. Failure monotonic, acquire or sequentially consistent. Follow the specified LLVM domains independently. | Write. Separate orderings, alignment, scope, volatile and weak. Result is one aggregate. |

- `atomic_load(p,order)` produces `V<T>`. Permit unordered, monotonic,
  acquire or sequentially consistent. `atomic_store(x,p,order)` produces
  unit and permits unordered, monotonic, release or sequentially consistent.
  Both are writes to IR. Follow the supported fixed integer, pointer,
  floating and eligible vector shapes of the selected LLVM revision.
- Use typed RMW operation values at the call site. Exchange permits a
  scalar integer, FP value or pointer. Floating add, sub, max, min,
  maximum and minimum accept FP scalars or eligible fixed FP vectors.
  Other operations use integer scalars, including logical operations,
  extrema, wrapping increment/decrement and special subtraction forms.
  The lab's `atomic_add` tests the narrow integer case. Prefer one
  typed RMW family over a public suffix for every combination.
- `extract_old(pair)` yields `V<T>` and `extract_success(pair)` yields
  `V<bool>`. Each explicitly requests an aggregate projection. The
  atomic itself always remains in the body. Returning an automatically
  extracted tuple would conceal extra instructions.

## Control flow and PHI

```text
 left                         right (visited later)
 sum = call binary(x, y)      twice = mul y, 2
 br join(sum)                 br join(twice)
             ↘                ↙
                join(input)
                use input
                ret result

 LLVM form of the input     %input = phi i64 [ %sum, %left ], [ %twice, %right ]
```

Each predecessor supplies the value it actually has. The join sees
one value of a known type. The running program selects the incoming
value by the edge it took. The builder can emit the join's body
before it has discovered every predecessor. [Complete branch and
switch example](lab/examples/flow.rs).

| LLVM opcodes | On the block, with inferred result | Restrictions and admission | Effects and properties |
| --- | --- | --- | --- |
| PHI | `join.parameter()` → `V<T>` in the example. Generalize to `block.inputs()` for a typed input tuple and `block.phi::<T>()` on the PHI prefix only. | Function entry has no incoming PHI. Require a legal first-class PHI type, exact incoming shapes and availability on each incoming edge. Runtime inputs need a checked target schema. | Declare the slot in the prefix, then project its result. Incoming data belongs to edge writes. Fast math only for supported FP results. |
| Br | `br(dst,args)` or `cond_br(test,yes,no)` → C | Scalar i1 condition. Each destination and argument tuple must agree in this function. Use a destination with arguments for each data-carrying conditional arm. | Edge. Preserve true and false roles even when targets coincide. Explicit applicable branch metadata. |
| Switch | `switch(key,default,cases)` → C after admission | Scalar integer key. Same-width integer constant case values are unique by bit pattern. Each successor supplies its target inputs. | Edge. Dynamic case lists need checks. Preserve every occurrence and its associated metadata. |
| IndirectBr | `indirect_br(address,targets)` → C | Pointer address and admitted legal labels in this function. Runtime lists need membership and edge checks. Listing every possible runtime destination is the caller's semantic promise. | Edge. Retain each successor occurrence. |
| Ret | `ret(v)` or `ret_void()` → C | Exactly the declared result or exactly void. Ordinary consuming return unavailable during a restricted suffix. | Write and close. No implicit cast, missing terminator or terminal value ID. |
| Unreachable | `unreachable()` → C | Explicit terminal operation where the receiver allows it. | Write and close. Never a fallback for unfinished work. |

**Policy for inputs.** The regular function's `params()` exposes
arguments. Keep block inputs distinct using `block.inputs()` in the
general API, so projecting an argument in a non-entry block is never
confused with reading a PHI. The lab uses `params()` for function
arguments and `parameter()` for its only PHI. An explicit PHI builder
is a specialized receiver for a caller that needs LLVM's precise
placement and properties. An open mutable body must never expose
arbitrary “add incoming” operations disconnected from actual edges.

A loop header can have an initial incoming value and a later backedge.
For a known input tuple, record later contributions atomically with
their edges. An open block with missing incoming data is incomplete.
A known wrong type or conflicting value for a repeated predecessor
is a contradiction and must fail before the change. Duplicated edges
from one predecessor to a destination have the same incoming value
per PHI, repeated with the proper multiplicity. If supplied separately,
check sameness of identity or construct the repeated contribution from
one supplied tuple. Equal Rust types alone cannot ensure that equality.

Do not use “dominates so far” to admit an arbitrary result permanently.
A later bypass can invalidate that inference. Function arguments,
permitted constants, earlier local definitions and explicit incoming
values survive compatible appends. For a cross-block use require
stable structural evidence or use a block input. A late-discovered
input to a block with existing incoming edges requires simultaneous
coverage of those edges, or an explicitly incomplete specialized
construction. No automatic `undef`, poison, SSA repair or silent
loss of earlier work.

For a runtime switch, validate a finite table **before** consuming
the writer when possible, for example `let cases = f.cases(...)?;`
then `b.switch(key, default, cases)`. Bind that table to its function
and key shape, and keep its target premises valid. Case admission has
a real independent purpose. If the table arrives at the terminal call,
return the open block with the error, as in the runnable retry.
Interruption of publication still follows the real recovery contract.

## Calls

```rust
let sum = a.call(callee, (x, y));
a.br(join, sum);
```

The example target hovers as `Callee<'_, fn(i64, i64) -> i64>`.
A future general declaration must also retain the actual symbol.
Different functions with this signature are distinct. For recursion,
obtain the typed callable when declaring the symbol. Mutual recursion
can declare both signatures before supplying either body. Keep
external declarations legal. A started and abandoned definition
cannot silently become an external declaration.

| LLVM opcodes | On the block, with inferred result | Restrictions and admission | Effects and properties |
| --- | --- | --- | --- |
| Call | `call(callee,args)` → `V<R>` or unit. `varargs_call(callee,fixed,extra)` for an admitted variadic signature. | Exact fixed tuple and result. Validate each actual extra type and all dynamic ABI details. An indirect pointer requires explicit signature and ABI interpretation. | Write. Convention, tail kind where allowed, legal attributes, operand bundles and fast math only on supported FP call results. |
| Invoke | `invoke(callee,args,normal,unwind)` → C | Same call evidence, plus legal distinct edge roles and EH destination. The result is available on the normal edge only, subject to dominance. | Edge. Record the typed result identity with its edge availability, never a general local value returned alongside the closed writer. |
| CallBr | `call_br(asm,args,fallthrough,labels)` → C | Approved asm-goto callable, consistent constraints, legal unique destinations, no unwinding. Intrinsic-specific cases deferred. | Edge. Apply the revision's callbr result availability rules to successor uses. Preserve label order. |
| VAArg | `va_arg::<T>(list)` → `V<T>` | Eligible scalar pointer to an initialized argument list. Admit eligible result and target ABI. The actual next runtime argument type is a caller obligation. | Write. Consumes list state at execution. No implicit C promotions. |

Use `musttail_ret(callee,args)` to consume the whole legal suffix.
The lab admits an identical signature and the default convention.
Before generalizing, admit the relation between caller and callee,
variadic status, ABI attributes, allowed conventions, any permitted
cast and exact uses of the result. Emit the call and required return
as one protected suffix with distinct instruction identities.
A flag on the ordinary call would leave room to insert other
instructions before returning.

**Signature scope.** Begin with the actual
[FunctionSignature and FunctionParamList](../../../../../crates/llvmkit-ir/src/function_signature.rs)
projections. At `038fed9e` inspect
`rg -A3 '^impl_function_signature!' crates/llvmkit-ir/src/function_signature.rs`.
The generated fixed signatures extend through arity 16. Supported
markers include bool, i8 through i128 at the declared native widths,
`Width<N>`, `Ptr<AS>`, f32, f64, Half, Bfloat, Fp128, X86Fp80 and
PpcFp128, plus void returns. Rust, C and system function pointer spellings have safe and unsafe
schema implementations in that file. These describe shapes. Calling
convention still needs explicit evidence. Use checked derived struct support where
the corresponding traits and ABI admission exist. Do not assume a
vector accepted by arithmetic already has a callable ABI. Remove
incidental tuple Debug bounds separately from genuine arity or
lowering limits. Runtime signatures need a checked argument list
retaining each admitted type. Keep the known fixed prefix.

Attach attributes by site using legal payload types. Validate dynamic
parameter indices, conflicts, alignment and any signature-dependent
requirements before publication. A well-formed promise such as a
no-alias attribute still needs to be true at execution.

## Specialized receivers

These rows describe required contracts for a future extension. The lab
does not claim EH coverage. Keep these methods off an unrestricted
ordinary block until the corresponding receiver can enforce placement,
personality, nesting, unwind rules and required suffixes.

| LLVM opcodes | Proposed receiver and result | Restrictions and admission | Effects and properties |
| --- | --- | --- | --- |
| LandingPad | `pad.landing_pad::<T>(clauses)` → `V<T>` | Eligible exception result, first non-PHI in its unwind block, personality and legal constant catch/filter clauses. | Write. Cleanup or a nonempty legal clause list. |
| Resume | `pad.resume(exception)` → C | Compatible exception aggregate and EH context. | Edge with no local successor. |
| CatchSwitch | `pad.catch_switch(parent,handlers,unwind)` → C | Legal parent, nonempty handler list, consistent unwind and placement. | Edge and pad together. Its token belongs to the applicable handlers. |
| CatchPad, CleanupPad | `handler.catch_pad(parent,args)`, `cleanup.cleanup_pad(parent,args)` → typed pad token | Require correct parent kind, ancestry, location and admitted argument rules. | Write. Token carries its role and origin, with no general arithmetic, select or PHI route. |
| CatchRet, CleanupRet | `handler.catch_ret(pad,target)`, `cleanup.cleanup_ret(pad,unwind)` → C | Exact pad role and permitted exit, including explicit unwind-to-caller where allowed. | Edge. Preserve the destination and exit kind. |
| UserOp1, UserOp2 | No builder method | LLVM internal placeholders outside ordinary IR. | No public emission. |

## Tracking main

The baseline is [LLVM 22.1.4](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/Instruction.def).
The comparison is [main at 37a0e59ee724](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/include/llvm/IR/Instruction.def).
These are source snapshots. Keep revision differences explicit.

| LLVM opcodes | Proposed surface | Restriction |
| --- | --- | --- |
| UncondBr, CondBr | Keep `br` and `cond_br` | Replace the shared release opcode with separate classified instruction identities when targeting this revision. |
| BitInsert, BitExtract | Future `bit_insert(base,value,offset)` → base shape and `bit_extract::<D>(source,offset)` → D in the same lanes | Require LLVM byte base/source, i32 offsets and scalar or same-lane integer, FP, pointer or byte payload. Check payload width against base with DataLayout. Foldable. No reinterpreting an i8 as LLVM's byte type. |

Main also explicitly rejects aggregate `va_arg` results in the
verifier. Restrict new calls to supported targets and types. See
[main operand checks](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/lib/IR/Instructions.cpp)
and [main verifier](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/lib/IR/Verifier.cpp).
The opcode comparison checks inventory only. Additional semantic
differences require opcode-specific evidence before implementation.

## Sources and scope of proof

- [IRBuilder](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h)
  for insertion, folder behavior and familiar operation boundaries.
- [Operator](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/Operator.h)
  for wrap, exact, disjoint, non-negative and fast-math capability.
  Include LLVM's supported homogeneous floating forms for result-sensitive
  flags. Do not apply the call rule to invoke or callbr by analogy.
- [Instructions](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Instructions.cpp)
  for `CastInst::castIsValid`, `SelectInst::areInvalidOperands`
  and `ShuffleVectorInst::isValidOperands`.
- [Verifier](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp)
  for `checkPtrToAddr`, `checkGEPOperator`, atomic size and operation
  checks, PHIs, call sites, `verifyMustTailCall` and EH.
- [LLVMKit semantic contracts](../../../semantic-instructions.md),
  [working decisions](../decisions.md), [typed internal trial](internal.md)
  and [coverage index](README.md). Only examples and controls linked
  from the index have experimental status. Proposed spelling is
  independent of production compatibility.
