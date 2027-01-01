# Panic freedom before consolidation

**Investigation baseline** [23ae5804](../publication/README.md).
The prior readiness recommendation is on hold. Research only. No
production, published doctrine, CI configuration or M7 changes.

## Plan and gates

1. Reconcile production behavior, AGENTS.md, published D1–D11 and the
   [drafts](../doctrine-drafts.md) using source, history, compiler and LSP.
2. Resolve the four optimized publisher references to their actual
   origins, failure predicates and reachability assumptions. Include
   cleanup and transitive paths.
3. Experiment with a closed issuer and structurally simpler storage.
   Compare checked debug and optimized code. Preserve direct emission,
   immediate effects, multiplicity, folding, scoped and ordinary loans.
4. Exercise complete real LLVMKit paths and independent LLVM execution
   in both profiles. Add positive and negative enforcement controls.
5. Propose a reviewable panic contract and acceptance gates. A passing
   example, lint or optimized build alone is insufficient.

Do not count allocation policy, consumer failures, malformed IR, compiler
diagnostics and library panics as a single failure mode. Record what
was actually demonstrated, including failed controls.
