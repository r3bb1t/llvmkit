# Source map and test provenance

Use [llvmorg-22.1.4](https://github.com/llvm/llvm-project/tree/llvmorg-22.1.4)
for all LLVM and Clang comparisons unless explicitly marked. The study is
independent of production fixtures. Its new programs test Rust API choices
and their compositions. They are original differential probes, not claimed
translations of upstream tests. The release tools provide independent
acceptance, diagnostics and execution. Preserve the existing
[production registry](../../../../../UPSTREAM.md) and [earlier records](../publication/UPSTREAM.md).

* [Opaque pointers](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/OpaquePointers.rst)
  explains why no-op bitcasts complicated passes, why load/store type
  agreement needs checking separately and why frontends can carry extra
  information. Compare [12.0.1 PointerType](https://github.com/llvm/llvm-project/blob/llvmorg-12.0.1/llvm/include/llvm/IR/DerivedTypes.h)
  with its PointeeTy and getElementType. In 22.1.4 inspect
  llvm/include/llvm/IR/IRBuilder.h CreateAlloca, CreateGEP, CreateLoad and
  CreateCall. The operation has its own type. [Clang Address.h](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/clang/lib/CodeGen/Address.h)
  RawAddress and Address separate pointer, ElementType, alignment and
  known-nonnull. withElementType changes interpretation. Do not copy
  Clang's unchecked assertions or conflate these fields.
* oracle.py targets llvm/lib/IR/Value.cpp Value::setNameImpl,
  ValueSymbolTable.cpp makeUniqueName, Module.cpp getOrInsertFunction,
  Function.cpp Function::Create, Verifier.cpp verifyFunction,
  AsmParser/LLParser.cpp parseFunctionHeader, DerivedTypes.h
  IntegerType::MAX_INT_BITS, Type.cpp IntegerType::get, FunctionType
  and the LangRef on identifiers, linkage, allocated objects, lifetime,
  pointer aliasing, load and store. A requested FunctionCallee type
  paired with an existing GlobalValue cannot prove schema agreement.
* Compare [Mergen at 1998057](https://github.com/NaC-L/Mergen/blob/1998057/lifter/core/LifterClass.hpp)
  typed memory reads and writes and lifter/test/Tester.hpp base/index
  GEP and i64 loads. They motivate explicit per-use interpretations.
  They define no LLVMKit rule. The consumer owns machine semantics.
* production_lsp.py asks about Rust-only signatures and use sites. It
  has no upstream equivalent. The navigation log identifies this checkout.

The Rust controls cover ownership, generated signatures and language limits
without upstream counterparts. The instruction probes use LangRef integer
types, add/mul and strict zext/trunc rules, and Verifier::visitCastInst
and cast-specific visitors. The independent small-scalar oracle computes
3×(2+3)×2 + (((1×2+2)×2+2)×2+2) + 42 = 94. The symbol control
expects 40+2. The actual Rust declaration test retains its existing provenance
in the production registry. See [production function authority tests](../../../../../crates/llvmkit-ir/tests/function_declaration_authority.rs).

records, calls, vectors and controls.py use Type.cpp ArrayType and
VectorType legality, GetElementPtrInst::getIndexedType, IRBuilder.h
CreateGEP, CreateLoad, CreateStore, CreateCall, CreateSelect and the
Verifier visitors for these operations. The two-field macro and Rust
owner, normalized scalar, point and ordinal controls are Rust-only.
replay.py independently checks 3×(10+4)+1+6+6 = 55 using a self-linked
node, 41+42+42 = 125 with the global, and lane two 7+11 = 18. The invalid
ordinal mutation tests the field mapping using the LLVM assembler.

current.rs reuses the established control in
crates/llvmkit-ir/tests/semantic_integer_instructions.rs
arithmetic_outcomes_preserve_shape_and_admit_identity. The extra commutation
probe computes (17+4)+(4+17). Use::role and ownership are LLVMKit-specific.
The recovery variant of examples/lifter_session is temporary. Its reference
answer is the unmodified PROGRAM sum 5+4+3+2+1. The transactional notification,
resume and compile-fail checks are original Rust controls. The session
example returns (15+6)×2 through a single predecessor PHI. Use the LangRef
for br, phi and poison, and the earlier mixed study for multiple edges.

The 17-parameter control in real.py uses the real FunctionParamList
implementation list. The static-list and runtime call probes use LangRef
"call" and "Operand Bundles", User.h NumUserOperandsBits and the
CallBase verifier. The review tag is synthetic. The repeated-callee
reduction uses tools/verify-uselistorder/verify-uselistorder.cpp,
independent of execution. Host control sums 1+sum(1..15)+3+(2+7) = 133.
Frontend computes (16−4)+2×(5+5) = 32. The fallback and inference probes
are Rust-only independent consumers.

The retained case uses LangRef zext, sext-equivalent signed i137 constant
−1, add, trunc and alloca. 31−1+3×4 = 42. The first-slot layout control
uses the signed index limit for its stated fixed space and stride.
Rejecting empty buffers applies only to first-slot eligibility.
Host layout, counts and compiler trials are Rust-only experiments.
costs.py pins stats_alloc 0.1.10 to the digest in the crates.io index.
This is isolated measurement instrumentation, outside the implementation.

The attached.rs run uses LangRef add and mul, (15+6)×2 = 42. The exclusive
one-slot attachment, competing writer and initialization tests are Rust
controls for the existing M6C claim rules. They have no C++ counterpart.
The viewer reads these exact captured transcripts and compiler responses.
