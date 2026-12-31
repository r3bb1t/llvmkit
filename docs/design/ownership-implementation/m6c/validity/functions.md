# What makes a function ready?

[Validity investigation](README.md) · [Typed configuration](../experiments/function-config/README.md) · [First block decision](../decisions.md#starting-a-function-body)

**D4, D8, D12–D14 and draft D17.** Keep one callable identity before
and after the body appears. Track what the module still needs. The first
block creates an obligation that survives dropping or forgetting its writer.

```text
@f declared external  ──► @g calls @f  ──► change @f to internal
  ready                     ready              needs a body
                                                │
@f returns 7          ◄── reopen by ID ◄── attach entry, lose writer
  ready                                        needs a terminator
```

A legal declaration is already usable. When a body is required, the draft
can still use the signature for forward calls and recursion. Changing
linkage back to external cannot discard a block. Changing a definition to
`extern_weak` needs either a different edit or a refusal. Do not silently
remove a body or insert a return.

## Reproduced on the current implementation

At LLVMKit `fc1573be` run `python3 functions.py` and `python3 functions.py stable`
from this directory. The [driver](functions.py) checks 22 printed snapshots,
including 9 parser refusals, on Rust 1.96 and 1.101. It uses
[the original caller](../experiments/function-config/current.rs) and
[a second caller](lifecycle.rs) with [a separate reader](inspect.rs).
The editor cases start from a module that has passed consuming verification.
For the five configuration cases, both borrowed and consuming verification
succeed after the edit. The reader also checks the surviving attributes
in the reprinted text. No generated IR executes.

| Request | Construct and verify | Edit and verify | Reparse and verify | LLVM main rule |
| --- | --- | --- | --- | --- |
| `noalias` on `i32` | accepts | accepts | accepts | [Pointer required](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Attributes.cpp#L2547-L2555), [checked here](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L2515-L2524) |
| Both integer extensions | accepts | accepts | accepts | [Incompatible](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L2475-L2479) |
| Variadic `fastcc` | accepts | accepts | accepts | [Fixed prototype](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/docs/LangRef.md#L328-L340), [convention check](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L3593-L3596) |
| `common` on a function | accepts | accepts | parser refuses | [Parser](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/AsmParser/LLParser.cpp#L7434-L7456), [verifier](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L3489) |
| `appending` on a function | accepts | accepts | parser refuses | [Global variables only](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L670-L678) |

Controls include legal pointer `noalias`, a missing slot rejected before
insertion, an empty module, a legal forward call, a forgotten first writer
and recovery with the saved block ID. The last case reports
`MissingTerminator` until the return is emitted. The same probe found two
more disagreements. LLVMKit verifies the edited bodyless internal function
and the edited `extern_weak` definition. Its parser refuses both, following
[main's header switch](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/AsmParser/LLParser.cpp#L7434-L7456).
See also [declaration linkage](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L590-L596).
The main comparison is by source at `6b183252e51db61157d57eaac45f970cb4884942`.
[Earlier binary comparisons](../experiments/function-config/README.md#what-fails-today)
used released LLVM versions.

Rust-analyzer traced [consuming verification](../../../../../crates/llvmkit-ir/src/module.rs#L7705-L7709)
through [the pass witness](../../../../../crates/llvmkit-ir/src/module.rs#L3657-L3670) to
[the verifier](../../../../../crates/llvmkit-ir/src/verifier.rs#L204). The [function builder](../../../../../crates/llvmkit-ir/src/function.rs#L2088-L2119)
checks ownership and parameter bounds. The [linkage parser](../../../../../crates/llvmkit-asmparser/src/ll_parser.rs#L10665-L10692)
checks shape. Neither covers a later [property edit](../../../../../crates/llvmkit-ir/src/function.rs#L221).
The probe reproduces these gaps after dropping the verification witness.
Simply invalidating a cache cannot supply a missing rule.

## Proposed division of responsibility

* Keep linkage choices specific to functions. A fixed parameter exposes
  options legal for its type. Model integer extension as one choice. Use a
  separate explicit replacement for changes to a prior choice. While building
  from text, diagnose a conflicting pair before collapsing it to one choice.
* Store the signature, convention and parameter options together. Bind a
  parameter to its **function and position** when it gains an identity. A
  reusable template before binding may deliberately supply the same settings
  twice. A pointer type can authorize the spelling of `noalias`. Only the
  caller can justify that semantic promise.
* Keep the rule definitions common to static choices, dynamic input, group
  expansion and editor admission. Independently recompute from the stored
  graph at verification. A dynamic error should identify the rejected option
  and parameter. Reject an incompatible edit before writing it. Recheck
  callers when editing facts that direct calls relied on. A code address
  alone never proves an indirect signature.
* Treat one valid linear chain of operations as a typestate problem.
  Account for the parts that can arrive in either order in the owner.
  Both direct borrows and scoped helpers use the same transitions.

[Binding trial](binding.rs) runs 5 Rust rejection controls via the same
commands at `fc1573be`. They cover a wrong argument category, two
ordinals, the same ordinal in different functions, a swap after publication
and substitution of a bound option. A deliberate access to the raw payload
still permits replacement. Keep those settings as inputs and prevent mutable
projection from published records. The scoped model demonstrates the
distinction. A direct, repeatedly instantiated function type still needs
distinct origins or an owner check if bound records can move independently.

[Completion trial](completion.rs), with the same commands and revision,
explores the finite state graph to a fixed point. The 105 states include
45 ready states. Across 1,260 transitions, 566 refusals leave the old state
unchanged. Readiness from maintained obligations agrees with independent
recomputation. The model covers one callee, one optional completed caller,
a single block, three linkages and an optional boolean module flag with
one requirement. It checks abandonment by forgetting the writer. It
does not model body deletion, aliases, parameter groups, actual call
rewrites or arbitrary metadata. Conflicting writes are rejected immediately
in this trial. Editing several dependent facts together is a separate
transaction.

[Mergen](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/Semantics_ControlFlow.ipp#L274-L287)
keeps call information alongside an address.
[rustc](https://github.com/rust-lang/rust/blob/6537fe452574a8fddf4c197a7611922aac96d8f3/compiler/rustc_codegen_llvm/src/builder.rs#L1492-L1550)
uses function ABI information when applying call attributes.
[Inkwell](https://github.com/TheDan64/inkwell/blob/2113bf8d7e013cbe03105e51dbf0d56d8e2820ab/src/builder.rs#L428-L451)
takes an explicit indirect function type. Those are reasons to preserve
the information through the call builder. No CPU-specific type belongs in
the generic function API.
