# Evidence origins

Use the local read-only [llvmorg-22.1.4](https://github.com/llvm/llvm-project/tree/llvmorg-22.1.4/llvm)
tree. The experimental controls and statistical procedure are original
research. No workspace dependency or LLVM FFI. Reference artifact digests
come from conda-forge release metadata for linux-64.

* IRBuilder.h IRBuilderBase::CreateAdd, Insert, IRBuilderDefaultInserter,
  ConstantFolder.h FoldNoWrapBinOp, Instructions.cpp BinaryOperator,
  Instruction.cpp insertInto, BasicBlock.cpp and SymbolTableListTraits.
* User.cpp allocateFixedOperandUser, allocHungoffUses, growHungoffUses,
  Use.h addToList/removeFromList, Value.h addUse and Use::set. Order and
  multiplicity are observable. The alternative layouts must retain them.
* LLVMContextImpl.h, Constants.cpp ConstantInt::get, Value.cpp setNameImpl,
  ValueSymbolTable.cpp makeUniqueName, Module.cpp, Function.cpp.
* Verifier.cpp verifyFunction, verifyModule, tools/verify-uselistorder and
  LangRef integer add, wrapping arithmetic without flags, ret, instruction
  operands and use-list order. Input values and execution oracles below
  are independent of the measured implementations.

For main, core, allocator, schedule and scale use identical i64 inputs
x=3, y=7. High, protected, retained dynamic, repeated positioning and named
add x successively to y. Bounded advances (a,b) to (b,a+b). Repeated
doubles b. Independent adds x and y afresh. Literal adds 1..n. Fold adds
each i to 7, returning n+7. All wrap modulo 2^64. Groups repeat independent
definitions and only f0 is called by the executable oracle. Compare
[validate.py](validate.py) and [the driver matrix](measure.py). Protected
and dynamic are alternate Rust admissions of the identical LLVM function.
For navigation see [navigate.py](navigate.py) and IRBuilder::CreateAdd.

The isolate and joint experiments reuse the same integer oracles. Private
overlay from the local use_list.rs, keyed_list.rs, ir_builder.rs and
basic_block.rs, tested by original LLVMKit tests and consumer-review/real.py.
DHAT and Callgrind come from Debian Valgrind 3.24.0-3. [Pulse](pulse.py)
uses the pinned external stats_alloc probe from ../consumer-review/costs.py
in a separate measurement executable. No project dependency.

The compact and indexed models are original research. The single-block
oracle uses the integer inputs above and mirrors LLVM Use::set,
BinaryOperator and ReturnInst only for their measured roles. Replay
the existing consumer-review tests independently on disposable copies.

For [wide.cpp](wide.cpp) and [wide.rs](wide.rs) see the same tag's
IRBuilder.h CreateFAdd, CreateTrunc, CreateZExt, CreateICmpEQ, CreateAlloca,
CreateLoad, CreateStore, CreateGEP, CreateCall, CreateSwitch, CreatePHI,
CreateBr, Instruction.cpp eraseFromParent and Value.cpp replaceAllUsesWith.
LLVMKit examples in tests/builder_typed_memory.rs, builder_typed_call.rs,
block_call_typed.rs, typed_edit_surface.rs and ownership_boundaries.rs
supply real API composition. C++ and Rust construction are independent.
The measurement drivers and execution oracles are original and do not
copy upstream tests. The incremental lifter uses the repository's own
examples/lifter_session/src/main.rs through drive, step and finish.

[other.py](other.py) retrieves digest-checked published Cranelift crates
0.125.4 outside the workspace (Apache-2.0 WITH LLVM-exception), for the
comparison alone. See cranelift-entity/src/primary.rs and lib.rs
(PrimaryMap, EntityRef), cranelift-codegen/src/ir/dfg.rs (DataFlowGraph,
make_inst and make_inst_results), layout.rs (Layout) and value list
pooling. The entity-backed experiment uses the upstream implementation
as an external benchmark dependency. No embedding or production dependency.
For contrast see Rust compiler rustc_index/src/vec.rs IndexVec,
[1.96.0](https://github.com/rust-lang/rust/blob/1.96.0/compiler/rustc_index/src/vec.rs).
Typed vector offsets alone cannot separate owners or prove liveness.

The burst and stride controls vary operand selection only. Their independent
recurrence in extras.py uses the same LangRef wrapping i64 operation,
x=3 and y=7. Linux /proc/stat steal accounting follows proc_stat(5).

The capacity sensitivity controls reuse high and differ only in growth.
The overflow profile reuses joint. Neither alters operation semantics.
The Rust IndexVec comparison refers to Idx and the push implementation
in the linked source. No source was imported from rustc.

The in-memory audit derives expected user order independently from
the known operand choices per request. Compare upstream Use::addToList,
Use::removeFromList, Value::uses and Instruction::eraseFromParent.
It also uses the production BlockCursor API in ownership_boundaries.rs.
