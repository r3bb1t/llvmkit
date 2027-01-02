# D11 · sources and test register

All pinned LLVM C++ paths use [llvmorg-22.1.4](https://github.com/llvm/llvm-project/tree/llvmorg-22.1.4/llvm). No LLVM library is linked to Rust. The native C++ executable is an independent reference, like the earlier performance labs. Test oracles and measurements have assertions. No assertion is a production safety guarantee.

* boundary.py runs the upstream test/Transforms/InstCombine/2004-04-04-InstCombineReplaceAllUsesWith.ll control with the original instcombine and adds explicit verification, then a clearly separate derivative replacing 1 with 0 to reach the proposed consumer's exact branch. Compare InstCombiner::replaceInstUsesWith and Verifier::verifyDominatesUse. The upstream combiner explicitly handles self-substitution by using poison in unreachable code. The Rust ownership counterexample is original. LLVM has no Rust loan-lifetime analogue.
