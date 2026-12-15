# Inkwell → llvmkit migration guide

llvmkit implements LLVM IR in Rust and builds independently of `libLLVM`.
When moving code from inkwell, start with the ownership, ID, and builder
differences below. The mappings cover common IR operations.

Migration is feasible for the shipped textual-IR and IR-construction surface:
types, constants, functions, globals, instructions, the modeled IrBuilder,
parser entry points, verifier typestate, and pass infrastructure. For
typed analysis inputs, transformations, and textual pipelines, use the
[pass and analysis guide](pass-authoring.md).

The API described here is the unreleased **0.0.4** surface, tracking LLVM 22.1.4.

## Three structural differences to read first

Most rows in the tables below are renames. These three are not: they change the
shape of the calling code, and they are the places where the migration gives
something back rather than only tightening a check.

1. **There is no `Context`, and no context lifetime to plumb.** inkwell's
   `Context::create()` produces a value that every handle borrows from, so
   `'ctx` propagates into every struct field and function signature holding an
   inkwell handle. llvmkit has no separate context value — the module is the
   root — and a module's *identity* is a `'static` type parameter `B`, not a
   lifetime.
2. **The module is an owned value.** `Module<B, S>` has no lifetime parameter,
   owns its storage (`Box<ModuleCore>`), and is `Send`. It can be returned from
   a function, held in a struct field, collected into a `Vec`, and moved to
   another thread.
3. **What you store is an id; a handle is what you take to read.**
   Declarations and value-producing builders return a `Copy + Send + 'static`
   **id** — `IntValueId<W, B>`, `FloatValueId<K, B>`, `PointerValueId<A, B>`,
   `FunctionId<R, B>`, `TypedFunctionId<Ret, Params, B>`, `GlobalId<B>`,
   `BlockId<R, B, Params>`, and the instruction ids. A borrowing handle (the
   analogue of inkwell's `IntValue<'ctx>`) is minted per operation with
   `m.resolve(id)?` — which reports a foreign owner or a retired slot — or
   `m.try_view(id)`, which returns `None`. So the inkwell habit of parking an
   `IntValue<'ctx>` in a `HashMap<u64, _>` becomes parking an
   `IntValueId<i32, B>` there, and the map borrows nothing.

Not every builder returns an id, and the exceptions are deliberate.
**Blocks** are minted as linear, `!Copy` insertion handles —
`FunctionValue::append_basic_block` returns `BasicBlock<'ctx, R, Unterminated, B>`
and `IrBuilder::append_block_with_params` returns a
`(BasicBlock<..>, Vec<Value<..>>)` pair — and `.id()` on the handle gives the
storable `BlockId`. No *appender* hands back a `BlockId` directly; discovery
reads do (CFG successors / predecessors, a terminator's destinations,
`Instruction::parent`), because those name an existing block rather than
minting insertion authority. **Terminator**
builders consume the builder by value and return borrowing handles, not ids:
`br` / `cond_br` / `ret` return `TerminatedBlockInst<'ctx, R, B>`
(a `(BasicBlock<'ctx, R, Terminated, B>, Instruction<'ctx, Attached, B>)` pair)
and `ret_void` returns `VoidReturnInst<'ctx, B>`, its `R = ()` alias.
`BasicBlock` is deliberately not `Copy`: it is an insertion token, and
consuming it is what makes "append past a terminator" unrepresentable.

## Crate path

```diff
- use inkwell::context::Context;
- use inkwell::module::Module;
- use inkwell::types::IntType;
+ use llvmkit::ir::{Module, IntType};
```

`llvmkit` re-exports the implementation crates. Use `llvmkit::ir` for the
IR data model, `llvmkit::asmparser` for the `.ll` lexer and parser,
`llvmkit::transforms` for passes, and `llvmkit::support` for span utilities.
Depending on an implementation crate directly works just as well, and is the
spelling the snippets below use — `use llvmkit_ir::{Module, IntType};`. The
`IrStruct` derive rides along behind the `macros` feature, which both
`llvmkit` and `llvmkit-ir` enable by default.

## Context vs Module

Inkwell:

```rust
let ctx = Context::create();
let module = ctx.create_module("foo");
let i32 = ctx.i32_type();
```

llvmkit:

```rust
use llvmkit_ir::module_new;

let module = module_new!("foo")?;
let i32 = module.i32_type();
// Build or parse IR using `&module`, then `module.verify()?`.
```

`module_new!` yields a `Module<B, Unverified>` — an owned token carrying a
compile-time brand `B` (declared at the macro's expansion site, so unnameable
elsewhere) and the unverified mutation authority. `Module::branded::<B>` takes a
brand you name; `Module::dynamic` opts out of the compile-time half of identity
when the module count is decided at run time. There is no separate `Context`
value to construct first, and there is no public raw `ModuleCore` handle.

The token owns its storage and borrows nothing, so it can be returned from a
function, stored in a struct or `Vec`, and moved across a thread boundary.

End to end, a two-argument `add` — the shape every row below composes into:

```rust
use llvmkit_ir::{IrBuilder, IrError, Linkage, module_new};

fn build() -> Result<(), IrError> {
    let mut module = module_new!("demo")?;
    // The permission to change the module's layout. A builder borrows it
    // `&mut`, so one builder edits the module at a time; `m` reads it meanwhile.
    let mut key = module.layout_token();
    let m = key.module();
    // A declaration returns a storable id, not a handle.
    let f = key.globals().add_typed_function::<i32, (i32, i32), _>("add", Linkage::External)?;
    // `m.resolve(f)?` is the borrowing handle; the block it appends back is a
    // linear insertion token (call `.id()` on it to store it).
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

    let b = IrBuilder::at_end(&mut key, entry)?;
    let (lhs, rhs) = m.resolve(f)?.params();
    let sum = b.int_add::<i32, _, _, _>(lhs, rhs, "sum")?; // IntValueId<i32, _>
    b.ret(sum)?;                                           // consumes `b`

    print!("{m}");
    Ok(())
}
```

## Type identity

Inkwell hands out typed wrappers around `LLVMTypeRef` — a `*mut LLVMType`.
Equality is pointer-identity at the FFI boundary.

llvmkit type handles are `Type<'ctx, B>` records pairing an interned arena
index (`TypeSlot`) with a `ModuleRef<'ctx, B>` that carries a process-global
`ModuleId`. Identity is derived from those integer fields — no pointers, no
`as` casts. Two modules' handles compare unequal even if their numeric
`TypeSlot` happens to match; and when the two modules have *distinct* brand
types, mixing their handles does not compile at all, so no comparison is
reached.

The arena indices are crate-private: neither `TypeSlot` nor `ValueSlot` can be
named outside `llvmkit-ir`, and no public function returns or accepts one.
The `(ModuleId, slot)` payload inside every public id is private with no
`from_raw_parts`. A slot cannot be forged from an arbitrary integer.

## LLVM 22 semantic deltas

These come from upstream LLVM, not from llvmkit's design choices:

- **Opaque pointers are mandatory**. `PointerType::get_element_type()`
  is gone (already so in inkwell-era LLVM 17+). `ptr` carries no
  pointee; `getelementptr` / `load` / `store` carry the element type
  explicitly.
- **`ptrtoaddr` syntax** is new in LLVM 22 alongside `ptrtoint`.
  llvmkit accepts it in parser / constant-expression paths where modeled.
- **Switch case values** are no longer instruction operands.
- **`@llvm.masked.{load,store,gather,scatter}`** lost their alignment
  arg.

## Type-state additions vs inkwell

llvmkit surfaces invariants in the type system that inkwell can only
check at runtime:

|Invariant|Inkwell|llvmkit|
|---|---|---|
|"this is a sized type"|runtime `is_sized()`|`SizedType<'ctx, B>` refinement (`TryFrom<Type>`, or `From` an integer, float or pointer type); the `DataLayout` size and alignment queries take it, so none can be asked of an unsized type, and the verifier's alloca / load / store / GEP element-sizedness rules are phrased through it — `alloca` accepts any `IrType`, and sized-ness is enforced at verification|
|"this is first-class"|n/a|`BasicTypeEnum<'ctx, B>` excludes function / label / metadata / token / void / opaque-struct|
|"this is an aggregate"|n/a|`AggregateType<'ctx, B>` (array or struct only — vector is *first-class but not aggregate* per LangRef)|
|"this is basic-or-metadata" (variadic intrinsic)|n/a|`BasicMetadataTypeEnum<'ctx, B>`|
|"this is any IR type"|n/a|sealed `IrType<'ctx, B>` trait — closed extension point|
|"int predicate vs FP predicate"|inkwell uses two distinct enums (good)|`IntPredicate` + `FloatPredicate` are distinct types|
|"integer width is valid"|panic on bad width|`Module::custom_width_int_type` returns `IrResult`|
|"this handle belongs to this module"|n/a (a `Value *` from another `Context` is accepted and diagnosed later, if at all)|the owning module is the `B: ModuleBrand` type parameter on every handle, id, and builder. Two modules with **distinct** brands cannot exchange operands: a type error, no runtime check involved. Where a brand is deliberately shared (`Module::dynamic`'s `DynBrand`, or a named brand re-issued after the previous module dropped) the runtime `ModuleId` tag on the id is the backstop — `IrError::ForeignValueId`, `try_view` → `None`, or a `view` panic|
|"the builder has an insertion point"|runtime `BuilderError::NoInsertionPoint`|`IrBuilder<'_, 'ctx, B, F, S, R>` typestate: `S = Unpositioned` has no emitter methods at all; `position_at_end` consumes `self` and returns `IrBuilder<..., PositionedAtEnd, R>`. Calling `int_add` on an unpositioned builder is a compile-time error.|
|"a block ends in exactly one terminator"|runtime `Verifier::visitBasicBlock`|`BasicBlock<'ctx, R, Term, B, Params>` termination typestate: terminator builders (`br`, `ret`, ...) consume the positioned builder **and** the block token, and return the insertion block re-tagged `Terminated`; `position_at_end` accepts only `Unterminated` blocks. A second terminator call is `E0382` (use of moved value), where upstream's `IRBuilder` keeps its insertion point and silently appends one. The copyable `BasicBlockLabel<'ctx, R, B, Params>` — the view `m.resolve(block_id)?` resolves to — names a block as a branch target / phi predecessor without granting insertion.|
|"the instruction I am positioning before is in a block"|no check at all — `Builder::position_before(&self, instruction: &InstructionValue)` takes any instruction and returns `()`, and LLVM dereferences the null `getParent()` of one that was built without an insert position or removed from its block|`IrBuilder::position_before` takes a `PlacedInstruction<'ctx, B>`, which has no public constructor, so an instruction that was never in a block is `E0308` (locked by `tests/compile_fail/position_before_needs_a_placed_instruction.rs`). Mint one with `InstructionView::placed` (checked), `Instruction<Attached>::placed` (total), or `BasicBlock::placed_instructions` (checkless). The residue is staleness — a detach between the mint and the call is refused with `IrError::InstructionHasNoParent`|
|"an instruction lifecycle handle cannot be reminted from a copyable view"|raw `InstructionValue`/`LLVMValueRef` handles can be copied and reused for mutation|`Instruction<Attached>` is linear; copyable discovery returns `InstructionView`, while mutation uses builder results, `BlockCursor`, or detached reinsertion.|
|"this value is an integer"|runtime `is_int_value()` / `as_int_value()`|`IntValue<'ctx, W, B>` per-kind handle, with `IntValueId<W, B>` as its storable form. `int_add` takes `IntoIntValue<'ctx, W, B>` operands — the typed handle, the typed id, or a Rust scalar literal — and rejects non-int arguments at the type level. Same for `FloatValue`, `PointerValue`, etc.|
|"add operands have the same width"|runtime `assert_eq!(lhs.ty(), rhs.ty())` inside LLVM|`int_add<W: IntWidth, Lhs, Rhs, Name>(lhs: Lhs, rhs: Rhs, name: Name) -> IrResult<IntValueId<W, B>>` pins both operands to one `W` via `IntoIntValue<'ctx, W, B>`. Mixing an `i32` value with an `i64` one is a compile error — no runtime check.|
|"`ret` value matches function return type"|runtime `BuilderError::TypeMismatch`|`FunctionValue<'ctx, R, B>` carries a `ReturnMarker`. The IrBuilder's `ret` is dispatched per `R`: integer Rust marker types require the matching `IntValue`, float Rust marker types require the matching `FloatValue`, `Ptr` requires a `PointerValue`, and `()` exposes only `ret_void()`. The runtime type-equality check survives only on `Dyn`-marked builders.|

Width markers are **Rust scalar types**: `bool`, `i8`, `i16`, `i32`,
`i64`, `i128` for static widths, plus `IntDyn` for parsed-IR / runtime
integer widths. Float kinds follow the same shape: `f32`, `f64` for the
binary32 / binary64 IEEE kinds; `Half`, `Bfloat`, `Fp128`, `X86Fp80`,
`PpcFp128` for kinds without a Rust scalar counterpart; `FloatDyn` for the
runtime-checked float path. The top-level `Dyn` marks fully-erased return
shapes and is distinct from `IntDyn` / `FloatDyn`.

## Method-name deltas

In the llvmkit column, `m` is an owned `Module<B, Unverified>` and `b` a
`PositionedAtEnd` `IrBuilder` (a `PositionedBefore` one, from
`position_before`, spells every build with a trailing `?`: its anchor can go
stale). Two spelling conventions make many llvmkit cells
shorter than their inkwell twins: emitters drop inkwell's `build_` prefix
(`b.int_add(..)` vs `builder.build_int_add(..)`), and lookups are bare nouns
with no `get_` prefix (`m.global(n)` vs `module.get_global(n)`; `get_` survives
only in the std-consistent `get_or_insert_*` entry points). Where a declaration
or builder hands back an id, the
row says so; `m.resolve(id)?` (or `b.resolve(id)?` mid-chain) is how you get the
borrowing handle to read from.

`f` is a plain `FunctionId<R, B>`, so `m.resolve(f)?` is a `FunctionValue`. `typed_f`
is a `TypedFunctionId<Ret, Params, B>`, and `m.resolve(typed_f)?` is the
`TypedFunctionValue` facade — which is where `.as_function()` lives, for handing
the plain form to an API that wants one. `crates/llvmkit-ir/examples/factorial/src/main.rs`
takes the typed route, which is why its call reads
`m.resolve(f)?.as_function()` where the row below reads `m.resolve(f)?`.

|Inkwell|llvmkit|Notes|
|---|---|---|
|`Context::create()`|`module_new!(name)?`|owned, branded module token; no separate context|
|`context.create_module(n)`|`module_new!(n)?` / `Module::branded::<B, _>(n)?` / `Module::dynamic(n)?`|Each constructor reserves a unique runtime identity. `dynamic` reports `ModuleIdExhausted`. Named construction also admits a brand through the process-wide registry.|
|storing an `IntValue<'ctx>` in a struct or `HashMap`|store the id (`IntValueId<W, B>`, `FunctionId<R, B>`, `BlockId<R, B, Params>`, …); read through `m.resolve(id)?` / `m.try_view(id)`|ids are `Copy + Send + 'static` and borrow nothing. `handle.id()` mints one from a handle. An erased or foreign ID yields `IrError::ErasedValueId` or `IrError::ForeignValueId` via `resolve`, or `None` via `try_view` — never a dangling read (`#![forbid(unsafe_code)]` workspace-wide)|
|`context.i32_type()`|`m.i32_type()`|on the module (or its `ModuleView`), not on a context|
|`context.ptr_type(AddressSpace::from(n))`|`m.ptr_type(space)` / `m.ptr_type_in::<N>()`|the address space is part of the pointer's Rust type: `ptr_type(space)` takes an `AddressSpace` (`AddressSpace::new(n)` checks a run-time number against LLVM's 24 bits, `address_space::<N>()` a known one at compile time) and is a `PointerType<'ctx, SpaceDyn, B>`, `ptr_type_in::<N>()` a `PointerType<'ctx, Space<N>, B>`, and pointers built from it keep `Space<N>` through GEPs, `select` and phis. `TryFrom` narrows `SpaceDyn` to `Space<N>`, refusing another space with `IrError::AddressSpaceMismatch`; `as_dyn()` erases. A typed signature's `Ptr` is address space 0 and `Ptr<N>` is address space `N`|
|`context.custom_width_int_type(n)`|`m.custom_width_int_type(n)?`|fallible (returns `IrResult<IntType<'ctx, IntDyn, B>>`)|
|`int_type.vec_type(n)`|`VectorType::of(int_type, lanes::<N>())` / `m.vector_type(ty, lanes)?`|`VectorType::of` cannot fail: its element is a `VectorElement` (an integer, float or pointer handle) and `lanes::<N>()` refuses `0` at compile time (`FixedVectorType::get` asserts `NumElts > 0`). `scalable_of` is the `<vscale x …>` twin. A runtime `Type` goes through `m.vector_type(ty, lanes)?` (`lanes: NonZeroU32`), which refuses an invalid element (`IrError::InvalidTypeComponent`) and a foreign one (`IrError::ForeignType`)|
|`basic_type.array_type(n)`|`ArrayType::of(ty, n)` / `m.array_type(ty, n)?`|`ArrayType::of` cannot fail: its element is an `ArrayElement` handle (LLVM allows a zero length). A runtime `Type` goes through `m.array_type(ty, n)?`, which refuses `void`, `label`, `metadata`, function types, `token` and `x86_amx` (`ArrayType::isValidElementType`) and a foreign element|
|`context.struct_type(&fields, packed)`|`m.struct_type(fields)?` / `m.packed_struct_type(fields)?`|takes any `IntoIterator<Item = T>` with `T: IrType<'ctx, B>`; packed-ness is the method, not a trailing `bool`. Fallible: an element no struct may hold (`void`, `label`, `metadata`, a function type, `token`) is `IrError::InvalidTypeComponent` — stricter than `StructType::get`, which checks nothing (`docs/divergences.md` D19) — and a type from another module is `IrError::ForeignType`|
|`context.opaque_struct_type(n)`|`m.get_or_insert_named_struct(n)`|get-or-create, name preserved; the bare noun `m.named_struct(n)` is the lookup (`Option`), and `m.opaque_struct(n)?` is the typestate form (`StructType<'ctx, Opaque, B>`, `Err(IrError::StructBodyAlreadySet)` if that name already has a body)|
|`StructType::set_body(...)`|`m.set_struct_body(opaque, fields, packed)?`|on `Module`; upgrades `Opaque` → `BodySet` in the type system. `set_struct_body_dyn(st, fields, packed)?` is the runtime-checked erased path (returns `Err` on second-set or non-named struct)|
|`fn_type(&params, var_args)`|`m.function_type(ret, params)?` / `m.variadic_function_type(ret, params)?`|return type explicit; variadic-ness is the method, not a trailing `bool` (`*_no_parameters` twins cover the empty parameter list); refuses an invalid result or parameter (`FunctionType::isValidReturnType` / `isValidArgumentType`), which inkwell builds unchecked|
||`key.globals().add_typed_function::<Ret, Params, _>(name, linkage)?`|builds the function signature from Rust marker types and returns `IrResult<TypedFunctionId<Ret, Params, B>>`; `m.resolve(id)?` gives the `TypedFunctionValue` facade|
||`key.globals().add_typed_function_of::<fn(i32) -> i32, _>(name, linkage)?`|builds the same typed facade from a Rust function-pointer alias; `unsafe` / `extern "C"` / `extern "system"` aliases are accepted|
||`#[derive(IrStruct)] struct Point { x: i32, y: i32 }`|derive-backed named struct schemas (the `macros` feature, on by default); generated `PointValue<'ctx, B>` wrappers expose typed field accessors and builders over `extractvalue` / `insertvalue`. See [`ir-struct-derive.md`](ir-struct-derive.md).|
||`WindowPlacementValue::try_from(raw)?`|validates an existing raw `StructValue`, `Value`, `Argument`, `Constant`, or attached `Instruction` against the derived schema before returning the generated wrapper.|
||`StructFields<WindowPlacement>`|typed-function parameter schema that emits one LLVM parameter per top-level field while keeping nested struct fields as generated wrappers.|
|`int_type.const_array(&values)`|`array_type.const_array(elements)?`|on the array type; takes any `IntoIterator<Item: IntoConstantValue<'ctx, B>>` and validates element type + length|
|`int_type.const_int(v, sign_extend)`|`int_type.const_int(v_rust)`|infallible when the Rust input fits losslessly — sign-vs-zero extend is driven by the Rust input type's signedness via `IntoConstantInt<'ctx, W, B>`; `const_int_checked` / `const_int_raw(v: u64, signedness: Signedness)` are the fallible / raw paths|
|`float_type.const_float(d)` (f64)|`f64_ty.const_double(value)` / `f32_ty.const_float(value)`|infallible; `const_from_bits(u128)` covers the half / bfloat / fp128 / x86_fp80 / ppc_fp128 kinds|
|`pointer_type.const_null()`|`pointer_type.const_null()`|same; also `const_zero()`|
|`type.get_undef()` / `get_poison()`|`ty.undef()` / `ty.poison()`|bare nouns, no `get_` prefix — shorter than inkwell's spelling|
|`module.add_function(name, fn_ty, linkage)`|`key.globals().add_function_dyn(name, fn_ty, linkage)?`|fallible (`Err(DuplicateFunctionName)`); returns `IrResult<FunctionId<Dyn, B>>` — the runtime-checked shape. Re-type later with the checked `m.function::<R>(name)?`|
|`module.get_function(name)`|`m.function_dyn(name)`|`Option<FunctionId<Dyn, B>>` — an id, symmetric with `add_function_dyn`. `m.function::<R>(name)?` is the narrowing form: `IrResult<Option<FunctionId<R, B>>>`, where a signature that does not match `R` is `IrError::ReturnTypeMismatch` rather than a silently widened id|
|`module.get_global(name)`|`m.global(name)`|`Option<GlobalId<B>>`; `alias` / `ifunc` follow the same bare-noun shape — llvmkit's lookup is shorter than inkwell's. All of these take `&self` and work on a `Verified` module too|
|`module.get_functions()`|`m.as_view().functions()`|`ExactSizeIterator<Item = FunctionView>` on the read-only module view|
|`Context::create_module_from_ir(buf)`|`parse_dynamic(src)?` / `parse_into(Module::branded::<B, _>(name)?, src)?`|in `llvmkit_asmparser`; textual `.ll` only — there is no bitcode reader, and no path-taking entry point — reading a file is the caller's job (`std::fs::read` before parsing), the same split upstream draws between `lib/AsmParser` and Support's `MemoryBuffer::getFileOrSTDIN`. `parse_dynamic` returns the owned `Module<DynBrand, Unverified>`, so a parsed module can be verified, stored and moved; `parse_into(module, src)?` parses into a module you already made — a branded one included — and hands it back. The closure form `parse_assembly(src, |m, parsed| ..)` remains only for callers who need the `ParsedModule` slot mapping, which borrows the module it came from|
|—|`key.globals().function_builder::<Dyn, _>(name, fn_ty)`|new — chainable `.linkage()` / `.calling_conv()` / `.attribute()` / `.build()?`, where `build()` yields `IrResult<FunctionId<R, B>>`|
|`function.get_nth_param(n)`|`m.resolve(f)?.param(n)?`|fallible (`Err(ArgumentIndexOutOfRange)`); returns `Argument<'ctx, B>`|
|`function.get_param_iter()`|`m.resolve(f)?.params()`|`ExactSizeIterator<Item = Argument<'ctx, B>>`|
||`m.resolve(typed_f)?.params()`|returns a typed tuple such as `(IntValue<'_, i32, _>, PointerValue<'_, Space<0>, _>)` for `(i32, Ptr)`|
|`function.get_first_basic_block()`|`m.resolve(f)?.entry_block()?`|`Option<BasicBlock<'ctx, R, Terminated, B>>` — a read-only view; appends go through the `Unterminated` handle from `append_basic_block`|
|`function.get_basic_blocks()`|`m.resolve(f)?.basic_blocks()?`|`ExactSizeIterator` of the same read-only `Terminated` views|
|`function.append_basic_block("l")`|`m.resolve(f)?.append_basic_block(&mut key, "l")?`|requires the matching unverified module token; returns the linear `BasicBlock<'ctx, R, Unterminated, B>` insertion handle (not an id — call `.id()` for the storable `BlockId`)|
|`Builder::build_int_add(a, b, name)`|`b.int_add(lhs, rhs, name)?`|no `build_` prefix — the llvmkit call is shorter. Operands are anything satisfying `IntoIntValue<'ctx, W, B>` — an `IntValue<'ctx, W, B>`, an `IntValueId<W, B>`, or a Rust scalar literal; `W` is inferred at the call site (explicit form `::<W, _, _, _>`) and mismatched widths reject at compile time. Returns `IrResult<IntValueId<W, B>>`. `b.int_add_dyn(lhs, rhs, name)?` is the runtime-checked `Value`-level fallback|
|`Builder::build_int_sub` / `_mul`|`b.int_sub(...)` / `b.int_mul(...)`|same shape as `add`, including the `_dyn` fallbacks|
|`Builder::build_call(callee, &[args], name)`|`b.call(typed_callee, (args...), name)?` for a typed callee, or `b.call_dyn(callee, [args], name)?` for a plain function|typed path returns `IrResult<TypedCallInstId<Ret, B>>`; wrong arity / wrong-typed argument are compile errors via `CallArgs`/`IntoCallArg`, and `b.resolve(call)?.result()` narrows to the callee's real return type with no `try_into`. Dyn path returns `IrResult<CallInstId<R, B>>` and rejects a wrong arity or argument type at build time with `IrError::CallArgumentCountMismatch` / `CallArgumentTypeMismatch` instead of reaching the verifier|
|`OperandBundle::create(tag, &[values])`|`OperandBundleDef::new(OperandBundleTag::…, [values])`|the tag is an enum (`OperandBundleTag::Deopt`, …, `Custom(String)` for the rest); the inputs stay value handles, each carrying its module|
|`Builder::build_direct_call_with_operand_bundles(fn, &[args], &[bundles], name)`|`b.call_builder(callee).arg(a).operand_bundles([bundle]).name(name).build()?`, or `CallSiteConfig::new(name).operand_bundles([bundle])` on `call_erased` and the `_with_config` invoke / callbr entries|bundles go beside the arguments, as `IRBuilderBase::CreateCall(…, Args, OpBundles, …)` takes them, never inside `CallAttributeData`; an input of another module is refused with `IrError::ForeignValueId` before the call is created|
|`CallSiteValue::get_operand_bundles()`|`m.resolve(call)?.operand_bundles()` / `.operand_bundle(&tag)?`|on `CallInst`, `InvokeInst` and `CallBrInst`; each yields `OperandBundleUse` views whose `inputs()` are `Value`s. `operand_bundle` refuses a tag the call carries twice (`DuplicateOperandBundle`) where upstream's `getOperandBundle` asserts|
|`Builder::build_return(Some(v))`|`b.ret(value)?`|`value: impl IntoReturnValue<'ctx, R, B>`; type must match the function's return marker. Consumes the positioned builder and returns `TerminatedBlockInst<'ctx, R, B>` — the (`BasicBlock<'ctx, R, Terminated, B>`, `Instruction`) pair, a borrowing handle rather than an id|
|`Builder::build_return(None)`|`b.ret_void()` (`R = ()`) or `b.ret_void()?` (`Dyn`)|typed `void` builders are infallible and return `VoidReturnInst<'ctx, B>`; the `Dyn` path errors if the function does not return `void`|
|`Builder::position_at_end(bb)`|`IrBuilder::new(&mut key).position_at_end(bb)`, or `IrBuilder::at_end(&mut key, bb)?`|`key` is the module's `LayoutToken` (`let mut key = module.layout_token(); let m = key.module();`). A builder borrows it `&mut` for as long as it lives, so only one builder per module exists at a time, and nothing can terminate its block or erase its anchor behind its back. `position_at_end` consumes `self` and transitions `Unpositioned` → `PositionedAtEnd`; the emitter methods are only reachable in `PositionedAtEnd` and `PositionedBefore`. Accepts only `Unterminated` blocks. It is bounded `B: UniqueBrand` (a `module_new!` or `Module::branded` brand that names one live module) and checks nothing; a `Module::dynamic` builder uses `try_position_at_end(bb)?`, which refuses a block of another module with `IrError::ForeignValueId`. `IrBuilder::at_end(&mut key, bb)?` is the one-step form — it infers `R` from the block, works for any brand, and refuses a block of another module than the token's with `IrError::ForeignValueId`. A builder a function pass's context lends (`builder_before` / `builder_at`) is in the `InPass` state: it builds the function's body only, with no repositioning and no terminators. `b.position_at_end_dyn(block_id)?` is the checked escape for a dynamically discovered CFG, returning `IrError::ForeignValueId` on an id from another module|
|`Builder::position_before(&instruction)`|`IrBuilder::new_for::<R>(&mut key).position_before(witness)?`|takes a `PlacedInstruction` rather than an `&InstructionValue`, and returns `IrResult` — `ForeignValueId` for an anchor from another module, `InstructionHasNoParent` for one detached after the witness was minted. `Instruction::move_before` / `move_after` / `insert_before` / `insert_after` take the same witness|
|—|`block.placed_instructions()?`|checks the block once and yields a placement witness for each instruction|
|—|`IrBuilder::new_for::<R>(&mut key)`|new — produces a return-marker-tagged builder for compile-time-checked `ret`|
|—|`module.layout_token()` → `LayoutToken`|new — the permission to change the module's layout. Builders and position-moving edits (`erase_from_parent`, `detach_from_parent`, `move_*`, `insert_*`, `append_to`, `split_at`, `split_before`, `splice_into`) take it `&mut`. Two `inkwell::Builder`s over one block are legal and can leave one appending past the other's terminator; here the second builder is `E0499`|
|—|`key.globals().add_typed_function::<i32, (), _>(name, linkage)?`|typed form — the signature is *derived from* the `Ret`/`Params` markers (no separate `fn_ty`, a marker/signature mismatch is unrepresentable); parameters come back typed via `m.resolve(id)?.params()`|
|—|`key.globals().function_builder::<R, _>(name, fn_ty)`|chainable: `.linkage()` / `.calling_conv()` / `.unnamed_addr()` / `.attribute()` / `.return_attribute(ReturnAttributeFlag::NO_UNDEF)` / `.param_attribute(slot, ParameterAttributeFlag::NO_UNDEF)` / `.param_name(slot, name)` / `.build()?`|
||`m.resolve(f)?.with_typed_params::<Params>()?`|wraps functions built through the existing `function_builder` path; yields `IrResult<TypedFunctionId<R, Params, B>>`|
||`m.resolve(f)?.with_typed_signature::<fn(i32) -> i32>()?`|wraps an existing raw function with a function-pointer schema, yielding the same kind of id|
||`IrBuilder::new_for_return::<fn(i32) -> i32>(&mut key)`|creates a builder whose return typestate is taken from the function-pointer alias|
|`Builder::build_int_truncate(v, dst, name)`|`b.trunc(value, dst_ty, name)?`|`Src` / `Dst` are inferred from the value and the `IntType<'ctx, Dst, B>` argument; widths checked at compile time via `Src: WiderThan<Dst>` — widening fails to compile. Returns `IrResult<IntValueId<Dst, B>>`|
|—|`b.trunc_dyn(value, dst_ty, name)?`|runtime-checked fallback for `IntDyn`-width paths; errors with `IrError::OperandWidthMismatch`|
|`Builder::build_int_z_extend(v, dst, name)`|`b.zext(value, dst_ty, name)?`|widths checked at compile time via `Dst: WiderThan<Src>`|
|`Builder::build_int_s_extend(v, dst, name)`|`b.sext(value, dst_ty, name)?`|widths checked at compile time via `Dst: WiderThan<Src>`|
|—|`b.zext_dyn` / `b.sext_dyn`|runtime-checked fallbacks for `IntDyn`-width paths|
|`Builder::build_int_compare(p, l, r, name)`|`b.int_cmp(pred, lhs, rhs, name)?`|`pred` is an `IntPredicate`; both operands share width `W` and the result is `IrResult<IntValueId<bool, B>>`. `icmp_eq` / `icmp_ne` / `icmp_ult` / ... are per-predicate shorthands|
|`Builder::build_unconditional_branch(bb)`|`b.br(target)?`|target is any `IntoBasicBlockLabel<'ctx, R, B>` — a `BlockId`, a `BasicBlockLabel`, or an in-scope `BasicBlock`. Its `R` and module brand match the builder, so a foreign *brand* is rejected by the type signature and a foreign-tagged `BlockId` is `IrError::ForeignValueId`. Consumes the builder and returns the insertion block re-tagged `Terminated`|
|`Builder::build_conditional_branch(c, t, e)`|`b.cond_br(cond, then_bb, else_bb)?`|`cond` accepts any `IntoIntValue<'ctx, bool, B>`; consumes the builder like `br`|
|`Builder::build_unreachable()`|`b.unreachable()`|infallible (no operands); returns the (`Terminated` block, instruction) pair directly|
|`Builder::build_phi(ty, name)` + `phi.add_incoming(&[...])`|`b.append_block_with_named_params(m.resolve(f)?, [(i32_ty.as_type(), "acc")], "loop")?` returns the block plus its head-phi parameter values; each edge then supplies them, e.g. `b.cond_br_with_args(cond, other_id, &[], loop_id, &[init.as_erased()])?`|**Replaced, not renamed.** The marker-typed phi builders and `PhiInst::add_incoming` are crate-internal; block arguments are the public phi-authoring surface. A block declares its head-phis as *parameters* and each incoming edge supplies *block arguments*, so an edge and its phi operands are written together instead of being patched afterwards. `append_block_with_params` is the unnamed form; `IrBuilder::append_block_typed::<Params>` is the compile-time-checked form, whose `label.call(args)` edge — consumed by `br_call` / `cond_br_call` — makes a wrong-arity or wrong-typed block argument a compile error. `crates/llvmkit-ir/examples/factorial/src/main.rs` builds a loop this way end to end.|
|—|`b.phi_dyn(ty, name)?` / `int_phi_dyn` / `fp_phi_dyn` / `pointer_phi_in_addrspace`|the erased phi builders that remain public for parser- and pass-shaped code that must materialise a bare phi. They return a phi id; `m.resolve(id)?.remove_incoming(&mut key, index)?` mirrors `PHINode::removeIncomingValue`. Prefer block arguments in new construction code|
|manual `builder.build_phi` + `phi.add_incoming` for loop-carried values|`SsaState::for_function(m, m.resolve(f)?)?` then `SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut state)?`, plus `declare_int_var::<W, _>` / `declare_float_var` / `declare_pointer_var` and `def_*_var` / `use_*_var`|no direct inkwell counterpart. Braun et al. on-the-fly SSA construction: declare a typed variable once, then read/write it like a mutable local. The engine inserts, completes, and trivial-phi-eliminates the phis itself as blocks are sealed (`seal_block` / `finish`); no manual phi pre-declaration or incoming-edge patching. `SsaState<B>` is owned, `'static`, `Send` and `Clone`, so a lifter can park it in a struct field between steps. See the [Auto-SSA factorial example](../crates/llvmkit-ir/examples/factorial_auto_ssa/src/main.rs).|
|`value.into_pointer_value()` narrowing plus manual access-type bookkeeping|`typed_alloca::<T, _>(name)` or `field_gep(address, SchemaFields::FIELD, name)`|Returns a scalar `TypedPointerValue<'ctx, T, A, B>` with the admitted access schema and address space. `.id()` retains the schema and `typed_load` or `typed_store` can use the typed address or ID. `ptr.with_pointee::<T>()` supplies a caller assertion that the builder must admit. `DynamicPointerValue::for_access` selects an explicit runtime type for a raw scalar pointer.|
|Read and write a value under a declared access schema|`typed_load(address, name)` and `typed_store(value, address)`|A typed load returns a `StaticAccessValue` whose ID retains the schema. Store the observation or ID with the same schema. Use `erase_nominal()` for the typed LLVM layout value. `address.interpret_value(raw)` checks an independent value's owner, liveness and exact physical type before selecting that declaration.|

## Error model

Inkwell's `BuilderError` becomes llvmkit's crate-level `IrError`
(`thiserror`-flavored). Every fallible path is `Result<T, IrError>`
aliased as `IrResult<T>`. Pure constructors (`module.i32_type()`,
`module.bool_type()`) stay infallible.

There is no `IrError::NoInsertionPoint`: `IrBuilder<'_, 'ctx, B, F, S, R>`
encodes insertion state, and `S = Unpositioned` has no emitter methods. There
is no `IrError::WrongModule` either: two modules with distinct brand types
cannot exchange operands at all, so there is no runtime check to report. Where a
brand is deliberately shared — every `Module::dynamic` module is `DynBrand`, and
a named brand is re-issued once the previous module drops — the runtime
`ModuleId` tag on the id is the backstop, and it reports
`IrError::ForeignValueId` (or `None` from `try_view`, or a panic from `view`).

`IrError` is exhaustive (no `#[non_exhaustive]`), so a `match` on it needs no
`_` arm, and a new variant is a breaking change flagged in its commit (`!`).

## Module brand

llvmkit handles carry a compile-time module brand: a type that names the owning
module. `module_new!` mints one per expansion site (unnameable outside it),
`Module::branded::<B>` takes one you name, `Module::branded_once::<B>` retires it
permanently on drop, and `DynBrand` (via `Module::dynamic`) opts out in favour of
the runtime module tag alone. A process-global registry admits at most one live
module per named brand (`BrandError::InUse` / `Retired`); `DynBrand` is
exempt from it, which is precisely why it buys no compile-time separation.
Handles from two distinct brands cannot be mixed in normal code. Both
brand policies reserve a unique runtime tag and report exhaustion.

The trait is empty and unsealed, so you can name your own brand — a bare unit
struct is a complete declaration:

```rust
struct LiftedBin;
impl llvmkit_ir::ModuleBrand for LiftedBin {}

let m = llvmkit_ir::Module::branded::<LiftedBin, _>("lifted")?;
```

`ModuleBrand: 'static` — nothing more. The `'static` exists because the
uniqueness registry keys brands by `TypeId`. (Until the 0.0.4 freeze the trait
also required `Copy + Debug + Eq + Hash`, an artifact of the brand-generic
handles using std `#[derive]`; they now use a bound-free derive, so the
requirement is gone.)

Because a brand is a type rather than a lifetime, the module token is an ordinary
owned value: `Module<B, Unverified>` has no lifetime parameter. Handles still
borrow it (`Value<'ctx, B>`), while storable ids (`ValueId`, `FunctionId`,
`BlockId`, …) carry the brand without the borrow and so outlive the module — the
runtime `ModuleId` tag is what refuses a stale one.

**Metadata is covered too.** It was the last currency outside the id model — a
bare `MetadataSlot` arena index with neither a `ModuleId` tag nor a brand — and
the 0.0.4 freeze closed that: the public currency is `MetadataId<B>`, so a
mix-up across named brands is a compile error and within one brand it is
`IrError::ForeignMetadataId` (out-of-range native ids stay
`IrError::UnknownMetadataSlot`). Named metadata follows the same shape:
`NamedMetadataId<B>` plus the validated `NamedMetadataName` replace the raw
index, `m.named_metadata(&name)` is the lookup, and `named_metadata_get(id)`
resolves an id back to its node.

## Things you give up

- **No FFI escape hatch, and no raw handle at all.** There is no
  `LLVMValueRef` / `LLVMModuleRef` equivalent and no public `ModuleCore`, so
  there is nothing to drop down to when the modeled surface stops short.
  Mutation requires the unverified `Module` token, and verification consumes
  that capability.
- **No code generation.** llvmkit ends at IR; lowering / linking still
  goes through upstream LLVM.
- **Bitcode and full optimization presets.** Textual module and function
  pipelines can run registered passes. Bitcode and LLVM's `default<O2>`
  pipeline are beyond the current surface.


## AsmWriter (`format!("{module}")`)

`Module`, `FunctionValue`, `BasicBlock`, `Instruction`, and `Value` implement
`Display` and produce real `.ll` (as do `ModuleView` and `InstructionView`, so a
pass can print what it is looking at). The printer mirrors
`llvm/lib/IR/AsmWriter.cpp` for the shipped opcode surface: arithmetic, casts,
memory, GEP, calls, select, phi, terminators / EH / atomics, globals, target
directives, module asm, and modeled metadata forms. Slot numbering for unnamed
values shares a single per-function counter (arguments, block labels,
instruction results), matching the upstream `SlotTracker`.

## Compile-time invariants

llvmkit promotes LLVM runtime checks into Rust types where the modeled surface
can make invalid states unrepresentable. The current ledger of bugs that
compile down to a Rust type error rather than a runtime `IrError` — the
compile-fail fixtures in `crates/llvmkit-ir/tests/compile_fail/`, registered in
`crates/llvmkit-ir/tests/typestate_compile_fail.rs`, lock these:

- The IrBuilder must be positioned (`Unpositioned` has no emitter methods).
- Terminator builders consume the positioned builder *and* the block token,
  and re-tag the insertion block `Terminated`; `position_at_end` accepts only
  `Unterminated` blocks. Appending past a terminator is unrepresentable, and a
  second terminator on the same builder is a use-of-moved-value error.
- Integer-arithmetic operands must share a width (`W: IntWidth`).
- `trunc`'s source / destination widths are tagged statically;
  the runtime check only fires on the `_dyn`-flavoured fallbacks.
- `zext` / `sext` reject narrowing the same way: the
  destination width must be statically wider than the source.
- `int_cmp`'s result is statically `IntValueId<bool, B>`
  (`i1`); downstream `cond_br` accepts it without further
  narrowing.
- `cond_br`'s condition slot accepts any `IntoIntValue<'ctx, bool, B>`.
- Branch targets share the parent function's `R` so the typed-return
  invariant flows transitively across branches.
- Block arguments on a typed branch edge match the target block's declared
  parameter schema — `label.call(args)` carries a `CallArgs<Params>` bound, so
  a wrong arity or a wrong-typed position does not compile.
- `ret` on a typed-return builder requires a value of the
  function's exact return shape (`i32` / `f32` / `Ptr` / `()` markers).
- `ret_void` is *only* reachable on a `void`-returning builder (`()`)
  or on `Dyn` with a runtime check.
- The runtime `IrError::ReturnTypeMismatch` survives only on the `Dyn` path
  — every static marker enforces the invariant at compile time.
- A borrowing handle cannot outlive the owned module it was minted from
  (`E0597`), which is exactly why the `.id()` form exists: the same program
  written against ids compiles.
- Two modules with distinct brand types cannot exchange handles, ids, or
  builders at all — no runtime check is involved and no `IrError` variant
  exists for it.
- Verification consumes `Module<B, Unverified>` and yields `Module<B, Verified>`.
- A pass pipeline's output typestate is derived from its members' capability
  rungs: an all-`Inspect` (read-only) run preserves `Module<B, Verified>`, while
  any mutating pass downgrades it to `Module<B, Unverified>`.
- Saved-handle mutators require a `CanMutate` handle (`Module::resolve` on a
  `Module<B, Verified>` mints `ReadOnly` ones, which have no mutators), and
  most also take the `&Module<B, Unverified>` token, so verified modules cannot
  be mutated through old IDs or handles without explicitly calling
  `unverify()`. Instruction attachments use `set_instruction_metadata`
  on an exclusive unverified owner, layout token, or module editor.
  `push_debug_record` uses the unverified module token and a mutable view.
