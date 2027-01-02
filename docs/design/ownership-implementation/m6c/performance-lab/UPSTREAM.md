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
