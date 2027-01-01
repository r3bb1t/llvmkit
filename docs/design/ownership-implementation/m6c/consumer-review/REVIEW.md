# LLVMKit consumer review

Research against [3f43565b](../architecture.md). Proposed amendments
only. Production, published doctrines, CI and M7 remain untouched.

[Reproduction](README.md) · [Pointer guarantees](pointers.md) ·
[Every remaining question mark](fallibility.md) · [Evidence](evidence/)

**I recommend freezing the semantic contracts and ordinary examples.
Keep the full exported API open.** The shortest useful signature says
what the instruction consumes and produces. It need not describe who
will eventually finish the function. Runtime discovery is a property of
the input, independent of how the writer was acquired.

[Full inventory](inventory.md) · [Tested programs](examples/) ·
[Actual hovers](evidence/editor.json) · [Production reader](current.rs)

## Decisions in priority order

The numbers in parentheses refer to the twelve additional questions.
"Adopt" is a recommendation for the next specification revision. It does
not certify a production implementation.

| Priority | Disposition | Decision and evidence |
|---|---|---|
| 0 | Adopt | Separate exact creation, unnamed internal definition, declaration, binding and resumption (4). A sealed signature projects parameters atomically. Remove open hooks after raw publication. See [refusals](fallibility.md). |
| 0 | Adopt | `Ptr<T, AS>` as access schema, bare `Ptr` as opaque, explicit interpretation, retained nominal and address-space evidence (10). Split allocation proof by target and role. [Records](examples/records.rs), [retention](examples/retained.rs). |
| 0 | Adopt | Conventional Rust spellings normalize to a single mathematical key. Admit one supplied width once. Match only independent widths (8, 9). Use the same emitter for both. [Programs](examples/program.rs), [frontend](examples/frontend.rs). |
| 0 | Adopt | `&mut entry` coerces to the restricted emitter where the expected type is concrete (1). Keep public authority narrower than the lab's emitter. Exclude termination, repositioning and unrelated protocols. [Rejections](evidence/compiler.txt). |
| 0 | Adopt | `.id()` on permanent operands, explicit capture of SSA definitions, application-owned progress recorded before notification (2, 12). [Step replay](evidence/recovery.txt), [session](examples/session.rs). |
| 1 | Adopt | Generic variable schema, unnamed default and explicit poison. Preserve initialization evidence where proved (3). Use `head.with_args(...)` then `br` (7). Keep ordinary zero-argument `br(head)`. |
| 1 | Adopt | Direct role iteration for verified resolved observations (11), with a distinct checked path for imported or incomplete evidence. [Real adapter](current.rs) demonstrates one operation. |
| 1 | Adopt contract | Named static records and a runtime role-scoped argument packet (5, 6). No universal extraction. Keep the 16-tuple implementation as ergonomic coverage only. [17 parameters](examples/signatures.rs). |
| 1 | Reject | Implicit resizing of explicitly typed integers, a unique pointee on an LLVM definition, unchecked reuse of external symbols, unconditional `.id()` on provisional definitions, caller-visible termination generics on arithmetic helpers. Each loses a tested distinction. |
| 2 | Defer | Exact spelling of large named parameter declarations, stable diagnostic names for helper aliases, general bundle policies and syntax for scalable allocation. Keep all existing constraints. Do not export the lab's recursive list types as the ordinary idiom. |

## Future reference

These excerpts compile against the isolated `surface` crate unless marked
**target**. Follow each link for its complete imports, error handling,
driver and controls. The experimental owner is `Module`. Keep the
consolidated `ModuleBuilder` name for production.

### Ordinary instructions and inference

[Complete program](examples/program.rs) · [IR](evidence/program.ll)

```rust
fn twice<W: Exact, P>(out: &mut Emitter<'_, P>, x: IntValue<W, P>) -> IntValue<W, P> {
    out.int_add(x, x)
}

// Inside a bound module
let f = m.add_function::<fn(i32, u32) -> I<32>>("sum")?;
let (x, y) = f.params();
let mut entry = f.entry();
let a = entry.int_add(x, y);
let b = entry.int_mul(a, 2u32);
let c = entry.int_add(a, b);
entry.ret(c);
```

```rust
let a = wide.zext::<i64>(x);
let b = wide.zext::<I<137>>(a);
let double = twice(&mut wide, b);
let c = wide.trunc::<i32>(double);
wide.ret(c);
```

For an anonymous internal function, `m.fresh::<fn() -> i32>().entry()`
needs no question mark. The constant 40+2 in that caller generates just
`ret i32 42`. A computed result can also be the inserted instruction's
SSA value. Keep the detailed outcome opt-in when an instruction matters.
Do not require a separate `finish`.

**Target** for a general block. Project function arguments with `f.params()`
or `entry.function_params()`. Reserve `block.params()` for its declared
arguments. Several lab examples abbreviate `function_params()` as
`params()` on their single entry. Do not carry that ambiguity forward.

### One runtime choice vs two independent discoveries

[One declaration width](examples/frontend.rs) · [Two discoveries](examples/program.rs)
· [Reopen after migration](examples/retained.rs)

```rust
// Before starting the body, once per runtime width.
let plan = Extension::from_i64(width)?;
let out = plan.with(|width| {
    let x = b.extend(x, width);
    let y = b.extend(y, width);
    let mut reg = x;
    for _ in 0..2 {
        let sum = b.int_add(reg, y);
        reg = sum;
    }
    b.back_to_i64(reg)
});
b.ret(out);
```

```rust
// Independent discoveries. Both extensions publish immediately.
let left = dyn_math.zext_to(x, widths[0])?;
let right = dyn_math.zext_to(y, widths[1])?;
let pair = dyn_math.match_width(left, right)?;
let result = pair.with(|a, b| {
    let mut reg = a;
    for _ in 0..3 {
        let t = twice(&mut dyn_math, reg);
        reg = dyn_math.int_add(t, b);
    }
    dyn_math.back_to_i64(reg)
});
dyn_math.ret(result);
```

Keep the width proof on the operand. `with` binds an invariant lifetime
for a specific relationship, never a second writer. `Same` in this model
also proves width above 64 because the only two origins require that.
**Target** keep that lower bound independent of equality. Ordinary equality
alone cannot authorize `back_to_i64`. Use the single truncation spelling
when its strict relation is proved. Preserve an exact independent ID with
its immutable runtime shape, or package two endpoints and the relation
using `x.retain_with(y)`. The latter is compiled here. The lab exposes
single `.id()` for static integers and pointers only.

### Memory and calls

[Schema declarations and complete bodies](examples/records.rs) ·
[Calls](examples/calls.rs) · [Pointer matrix](pointers.md)

```rust
fn bump<P>(entry: &mut Emitter<'_, P>, offset: Pointer<I<64>, P>) -> IntValue<I<64>, P> {
    let old = entry.load(offset);
    let next = entry.int_add(old, 4i64);
    entry.store(next, offset);
    next
}
```

```rust
let records = entry.alloca::<[Record; 256]>();
let record = entry.array_gep(records, index);
let header = entry.field_gep(record, Record::HEADER);
let offset = entry.field_gep(header, Header::OFFSET);
entry.store(seed, offset);
let value = bump(&mut entry, offset);
```

Use `Record::HEADER.then(Header::OFFSET)` for a single eligible GEP.
The separate form keeps the intermediate address. Store the seed before
reading the fresh allocation. The driver supplies index 255. The caller
is responsible for executing a valid access. Neither GEP claims inbounds.

```rust
let f = m.add_function::<fn(Ptr<i32>) -> i32>("increment")?;
let (ptr,) = f.params();
let mut entry = f.entry();
let old = entry.load(ptr);
let next = entry.int_add(old, 1i32);
entry.store(next, ptr);
entry.ret(next);
```

```rust
let counter = block.global(&global)?;
let callee = block.bind_callee(&incr)?;
let first = block.call(&callee, (counter,));
let indirect = target.as_callee::<Incr>();
let second = block.call(&indirect, (counter,));
```

A direct callee retains its signature. An indirect contract is a deliberate
interpretation, with the caller responsible for the actual target and ABI.
For `fn(Ptr<Ptr<i32>>, Ptr<i32>) -> Ptr<i32>` the load is a typed pointer
and the emitted type is `ptr`. Recursive `Node` stops layout expansion at
the pointer. The [FP/vector caller](examples/vectors.rs) verifies floating
formats, extracts a known i32 from a partially known vector, and returns
a scalable i1 mask.

### Scope, lifetime-free state and control flow

[Ordinary and scoped equivalence](examples/program.rs) · [client state](examples/session.rs)
· [actual lifter test](resumption.rs)

```rust
let mut first = Module::new()?;
{
    bind_module!(m = &mut first);
    compile(&mut m, [137, 137])?;
}
let mut other = Module::new()?;
other.scope(|mut m| compile(&mut m, [137, 137]))?;
assert_eq!(first.ir()?, other.ir()?);
```

The optional lexical macro appears once per root binding. No ambient
context, mandatory macro or per-function continuation type. Both clients
call the same `compile<R>(&mut Bound<'_, R>, ...)`. A session owns
`Module`, `Declaration<Sig>` and a stage with `IntId<I<64>>`. It never keeps
a borrowed builder. A successful visit records its stage before notifying
external code. Resume that stage under a fresh binding. Retained pairs
and layout proof can cross functions only where their **own** conditions
permit it. Layout survives here. A local value fails in the other body.

```rust
let head = b.destination::<Ptr<i64>>();
let mut saved = b.local::<Ptr<i64>>().poison();
saved.assign(p);
let join = b.br(head.with_args(saved.read()));
let v = join.param();
join.ret(v);
```

Here `saved` is a **Rust local**. The test deliberately uses a single guaranteed predecessor. **Target**
a general branch consumes its source only. Keep the destination as
a durable block key and visit it independently. Do not imply that every
branch grants a new block or seals its predecessors. The
[mixed-SSA contract](../mixed/decision.md) continues to govern declared
argument order, automatic PHIs, repeated edges and late predecessors.

### Local variables and graph-owned SSA

**Use ordinary Rust locals by default.** The reg in the dynamic loops
does not implicitly write a successor or change a later visit. The lab's
`local::<T>().poison()` is a straight-line initialization control only.
A Rust variable and an explicit typed poison value suffice for that use.

[Compiled attached case](examples/attached.rs) · [IR](evidence/attached.ll)

```rust
let f = o.define(&d)?;
let (x, y) = f.params();
let (mut b, reg) = f.ssa_entry::<i64>(x);
let old = b.read(&reg);
let next = b.int_add(old, y);
b.assign(&reg, next);
let key = reg.id();
```

The single-slot test atomically claims SSA and initializes one variable
at entry. Forgetting the writer leaves its actual binding in a module
side table. `resume_ssa(&d, &key)?` returns a new admitted variable and
writer. The original slot still holds the sum. The client cannot issue
another plain entry, use a variable from a different function or change
its kind. A variable ID never resolves as the saved add. Ordinary bodies
allocate no side records. The test has one extra empty Vec header per
module and linear lookup. It does not duplicate the optional SSA engine.

**Target for multiple variables**, retaining the base's graph authority.
The consuming `f.ssa()` claims the function before creating the first
block. A previously observed independent function key requires a checked
claim. Only the attached writer exposes variable operations. Here `b`
is the resulting entry writer, `x` an available i64.

```rust
let mut b = f.ssa().entry();
let count = b.var::<i64>();
let count = b.initialize(count, x);
let old = b.read(&count);
let next = b.int_add(old, 1i64);
b.assign(&count, next);
```

The initialization transition establishes that particular path.
`b.initialized(x)` may combine declaration and initialization on the
attached writer. An explicit poison policy takes a different transition.
An admitted dynamic schema selects the same typed declaration operation.
At a join a path-local initialized handle cannot be reused as proof
for missing predecessors. A checked general read may create PHIs.
No assignment is possible through an ordinary application key alone.
Only the single straight-line form above is implemented in this laboratory.

### Concrete and classified readers

[Actual reader and transformation](current.rs) · [emitted rebuilt pair](evidence/current.ll)

```rust
fn add(x: AddInst<'_, i32, DynBrand, ReadOnly>) {
    let pair = x.operands();
    assert_eq!(pair.lhs().id(), x.lhs().id());
    assert_eq!(pair.rhs().id(), x.rhs().id());
}
```

The real reader resolves an instruction, swaps its established pair and
emits another add. A narrow verified adapter projects two ordered roles
without another `Result`. **Target** a generic consumer uses
`for occurrence in inst.classify().operand_occurrences()` on the verified
loan. The existing generic reader remains checked. Generalizing requires
a total, pure relation for every verified opcode including variadic,
PHI and global operands. A fallible external resolver cannot hide inside
the iterator. Preserve an explicit unresolved reference role if the
verified representation permits one.

## What the measurements establish

On x86-64, rustc 1.96.0, the actual opaque and typed pointer observations
were 24 and 32 bytes, their IDs 16 and 24, all aligned to 8. Production
retains a TypeSlot. The transcript uses a deliberately large inline source
including u128 constants. Its opaque pointer, static pointer and static ID
all occupy 48 bytes aligned to 16. The **incremental static marker cost**
is zero. This does not predict final handle size. The descriptor and
selector themselves are zero-sized. Runtime access and exact integers
occupy 64 bytes. The local width pair is 128, the retained packet 112.
The block and its reborrow target each occupy one 8-byte pointer.

[Optimized host output](evidence/costs.txt) merges projection, retention
and unchanged pointer into aliases of one 48-byte copy. No emitted LLVM
pointer cast, allocation or width check was needed. Dynamic access emits
a real unsigned range comparison. An exact-width read loads the stored
field. These leaves have no allocator or panic references. The writer needs a separate proof. The [instrumented client](metrics.rs) observed zero allocations
for retyping plus ID, readmission, constant addition and width matching.
The runtime argument collector allocated once (256 bytes). Transcript
formatting allocated 1,024 times and reallocated 1,544 times for 512 adds.
Those are real costs of this model. Avoid formatting on the writer path.

One pointer admission, two raw extensions and one equality check stayed at
four for both 1 and 512 rounds. [One input width](examples/frontend.rs)
instead validates once before entering its scope, then records zero builder
admissions. [Independent inputs](examples/retained.rs) matched once, kept
the exact pair over worker migration, rejected an unrelated function and
admitted the endpoints in the original body. Six checks in total, no
second width comparison. This model has one append point per resumed
function. It cannot certify general dominance, editing or loop sealing.

The width-dispatch microprobe yielded 17, 7 and 1 unoptimized slot bodies
for surface-generic, canonical-generic and shared code, then 7, 7 and 1
at O3. Median warm metadata times were 93.9, 85.3 and 89.6 ms, object
times 147.7, 111.1 and 117.9 ms. Samples overlap and include large outliers.
Keep small canonical typed fronts over a shared implementation where
the shared code can preserve the required relationships. No speed ranking
or production budget follows from seven samples. The consolidated
[performance gates](../architecture.md#performance-requirements) still apply.
