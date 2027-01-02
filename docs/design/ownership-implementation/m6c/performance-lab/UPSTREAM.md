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
