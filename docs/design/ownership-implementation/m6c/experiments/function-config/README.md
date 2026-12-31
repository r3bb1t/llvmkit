# Configuring a function before creating it

**Experiment on [148b929c](https://github.com/r3bb1t/llvmkit/commit/148b929ce985111d7c6512fdc3302fe679b6702f).**
The caller and the compiler probes live outside the Cargo workspace packages.
Typed parameter views are the [working choice](../../decisions.md#function-configuration).
Production code is unchanged.

## Give the caller the actual parameters

The [current attribute setter](../../../../../../crates/llvmkit-ir/src/function.rs#L2057-L2059)
takes a number. [Mergen](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Symbolic.hpp#L236-L257)
builds a function with a state aggregate followed by a pointer. It places
`noalias` on argument 1. If the order changes, the number can silently
refer to the wrong parameter. [Cranelift](https://docs.rs/cranelift-codegen/latest/cranelift_codegen/ir/struct.AbiParam.html)
keeps the extension policy with the parameter. LLVMKit already exposes
[typed parameter tuples](../../../../../../crates/llvmkit-ir/src/function_signature.rs#L616-L622)
when reading a function. Try the same shape when configuring it.

```rust
let main = FunctionConfig::<fn() -> i32>::external("main");

type Lookup = fn(Ptr, i32) -> i32;
let mut cfg = FunctionConfig::<Lookup>::internal("lookup").fastcc();
let (data, index) = cfg.params_mut();
data.name("data").no_alias();
index.name("index").set_extension(Extension::Zero);
```

The [closure form](shape.rs) borrows the same settings for one call.

```rust
let cfg = FunctionConfig::<Lookup>::internal("lookup").fastcc()
    .with_params(|(data, index)| {
        data.name("data").no_alias();
        index.name("index").set_extension(Extension::Zero);
    });
```

Both forms produced the same IR through the existing library.

```llvm
define internal fastcc i32 @lookup(ptr noalias %data, i32 zeroext %index) {
entry:
  ret i32 %index
}
```

The simple constructor selects linkage. An externally visible function
can still acquire a body under the [first-block rule](../../decisions.md#starting-a-function-body).
The name and linkage are independent of the signature. Derive the
parameter order, arity and return type from one signature. The two
configuration calls above borrow no module and need no user macro.

## What fails today

[The current caller](current.rs) uses a fresh module for each row. It
runs the existing builder and `verify_borrowed()`, then prints the IR.
The LLVM columns agree on LLVM 22.1.2 and 23.1.8. The source reference is
LLVM 22.1.4. No generated function was executed.

| File | Request | LLVMKit | LLVM |
| --- | --- | --- | --- |
| pointer | `noalias` on `ptr` | Accept | Accept |
| missing | Set argument 2 on a function with two parameters | Builder refuses before insertion | Accept the remaining empty module |
| integer | `noalias` on `i32` | Accept | [Verifier rejects](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Attributes.cpp#L2434-L2441) |
| both | `signext` and `zeroext` on one integer | Accept | [Verifier rejects](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp#L2156-L2159) |
| vararg | `fastcc` on a variadic declaration | Accept | [Verifier rejects](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp#L3134-L3142) |
| common | `common` function linkage | Accept | [Parser rejects](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/AsmParser/LLParser.cpp#L6763-L6765) |
| appending | `appending` function linkage | Accept | [Parser rejects](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/AsmParser/LLParser.cpp#L6763-L6765) |

The [existing flag type](../../../../../../crates/llvmkit-ir/src/attributes.rs#L833-L859)
documents that its guarantee covers the attachment category. A function
parameter can carry `noalias` only if its type permits that attribute.
The caller still has to establish the semantic promise.
A stronger constructor alone leaves the verifier gap open for imported
IR and edits. Keep these cases at the [module boundary](../../decisions.md#module-admission) too.

## What the Rust model established

[The isolated caller](shape.rs) uses LLVMKit's real `FunctionSignature`,
`FunctionParamList` and `Ptr`. Its sample covers tuples of zero through
three parameters and a small subset of LLVM types and conventions.
The helper writes one concrete signature into an ordinary branded module
and a dynamic module lent to a closure. This tests composition with
today's library. It does not implement a generative module scope.

* Rust 1.101.0 reports E0599 for `index.no_alias()` in either form, for
  integer extension on a pointer and for `fastcc` on the variadic form.
  A third binding for the pair reports E0308. An escaping parameter
  view reports E0521. A live parameter view prevents moving the config.
* Restrict linkage at function creation. The sample admits only internal
  and external linkage. A complete API must cover all legal function
  linkages. A static variadic signature needs a compatible convention
  from the start. A dynamic convention requires a check.
* The integer slot holds one extension choice. Calling `set_extension`
  consumes the view. A fresh view can explicitly replace the setting.
  There is no storage state for both flags.
* For [draft D13](../../doctrine-drafts.md#d13-enforce-invariants-inside-the-implementation),
  the script inserts code inside the representation's own module. Two
  pointer slots originally allowed `mem::swap`. Making the position part
  of the slot type stopped that swap but left their attribute payloads
  interchangeable. In the final model the payload also carries its
  position. Both attempts fail with E0308, even for `fn(Ptr, Ptr)`.
  Rust infers the positions at the call site.
* Two independent configurations of the same signature still allow an
  internal swap at the same position. A configuration has no function
  identity yet. Preserve the association with the actual function once
  its configuration is accepted. Rust also cannot tell which of two
  pointers a programmer meant to annotate.

## Why a wrapper is insufficient

The bridge in `emit` must translate the pointer's promise back to
`param_attribute(0, ...)` for the current builder. [The driver](check.py)
changes that one index to 1 in an isolated copy. The altered code still
compiles, both caller styles still agree, and LLVMKit still verifies the
output. Both LLVM versions reject `misrouted.ll`.

```text
typed parameter and options together ───► ordered record ───► IR
                │
                └── split into index and flag ───► possible reassignment
```

The experiment compares this bridge with a separate observation of a
fixed function body using ordered typed records. That observation detects
the change. It covers only the example above. A production
publication design should consume the records together. It must still
demonstrate owner checks, preservation of the agreed call contract,
rejection before publication and recovery from interrupted callbacks.
[Current custom schema hooks](../../../../../../crates/llvmkit-ir/src/module.rs#L5127-L5135)
can refuse after a raw declaration exists.

## Direct calls

[A separate caller](direct_call.rs) on
[d724fc54](https://github.com/r3bb1t/llvmkit/commit/d724fc54459b808d9b5c8388148f804c394d13a2)
keeps the typed function ID and passes the same argument to the same
callee twice. It uses `call` first and then `call_with_config` with
`CallSiteConfig::new("configured")`. LLVMKit prints the following lines.

```llvm
declare fastcc i32 @lookup(i8 zeroext %0)

; Inside caller
%plain = call fastcc i32 @lookup(i8 %0)
%configured = call i32 @lookup(i8 %0)
```

The [plain call](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L7241-L7268)
preserves the calling convention. The [explicit config](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L769-L783)
starts at the C convention with an empty attribute list, as
[documented](../../../../../type-safety-vs-llvm.md#deliberate-divergences-from-upstream-defaults).
Both omit `zeroext`. LLVMKit and both reference verifiers accept this
module. Do not execute it. The [calling convention must agree](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst#L318-L322)
and [ABI attributes must be specified on both sides](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst#L1285-L1300).
LLVM permits differences in optimization attributes such
as `noalias`. Some classifications depend on context, including
[`noundef` under MemorySanitizer](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst#L1635-L1642).

The [working decision](../../decisions.md#direct-typed-calls) keeps the
known callee's calling convention and ABI attributes in both forms.
A [Mergen call](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/Semantics_Helpers.ipp#L154-L170)
uses a known callee and its arguments. [Rust's LLVM backend](https://doc.rust-lang.org/beta/nightly-rustc/src/rustc_codegen_llvm/abi.rs.html)
applies ABI information at both functions and call sites. Indirect
calls and unknown external contracts need separate review.

### Following upstream

The [22.1.4 language reference](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst#L1285-L1300)
says to specify ABI attributes on both sides. At upstream revision
[`c9e613aa`](https://github.com/llvm/llvm-project/blob/c9e613aa3ece75dfbcb6d39dda0dabc653111dc0/llvm/docs/LangRef.md#L1318-L1347),
LLVM recommends matching them and explains that a mismatch can be
well-defined if the lowered ABI is compatible on the target. The
[calling convention must still match](https://github.com/llvm/llvm-project/blob/c9e613aa3ece75dfbcb6d39dda0dabc653111dc0/llvm/docs/LangRef.md#L312-L317).
The choice for new direct typed calls avoids depending on target-specific
exceptions. A verifier accepting a call does not confirm its runtime ABI.

The newer [attribute definitions](https://github.com/llvm/llvm-project/blob/c9e613aa3ece75dfbcb6d39dda0dabc653111dc0/llvm/include/llvm/IR/Attributes.td#L416-L417)
mark `zeroext` with `ABIAttr`. LLVM exposes this property through
[`Attribute::isABIAttr`](https://github.com/llvm/llvm-project/blob/c9e613aa3ece75dfbcb6d39dda0dabc653111dc0/llvm/lib/IR/Attributes.cpp#L835-L837).
Investigate using this classification when updating the pure Rust tables.
Keep context-dependent rules, including
[`noundef` under MemorySanitizer](https://github.com/llvm/llvm-project/blob/c9e613aa3ece75dfbcb6d39dda0dabc653111dc0/llvm/docs/LangRef.md#L1745-L1748),
explicit. The current [ten-kind list](../../../../../../crates/llvmkit-ir/src/attributes.rs#L464-L476)
serves a [musttail comparison](../../../../../../crates/llvmkit-ir/src/verifier.rs#L4633-L4643)
and omits `zeroext`. It cannot supply the entire direct call contract.
This is a source comparison. The executable checks below used the two
released LLVM builds recorded above.

## Reproduce

From the repository root with a Rust 1.101.0 toolchain and the locked
dependencies, pass a fresh output directory to the driver.

```sh
out="$(mktemp -d)/ir"
python3 docs/design/ownership-implementation/m6c/experiments/function-config/check.py "$out"
for file in "$out"/*.ll
do
    printf '%s\n' "$file"
    llvm-as "$file" -o /dev/null || echo "rejected"
done
```

The driver runs the Rust checks independently of LLVM. The comparison
above used the printed modules with `LLVMParseIRInContext` and
`LLVMVerifyModule` from the two Rust toolchains as external references.
The assembler loop is a local alternative. Expect `pointer`, `missing`,
`lookup` and `direct_call` to pass and the other six files to be rejected.
