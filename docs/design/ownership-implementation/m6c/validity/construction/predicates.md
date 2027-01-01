# Which facts can the builder establish?

## Scope of the evidence

At LLVMKit source `e9b0f0af` run `python3 ../check.py` then `python3 mutants.py`
from here. Repeat each with `stable`. The [baseline](../rules.md) maps
119 diagnostic names and 308 lexical references. The [script](mutants.py)
marks 21 names relevant to [this restricted grammar](discover.rs), leaving
98 outside its argument. It checks membership in the old inventory.
These are review tags. A single tag can represent several different rules.
Neither counting nor mutating examples proves a rule for every program.

| Mechanism | Tags | Why it works in this particular language |
| --- | ---: | --- |
| Fixed shapes | 12 | Only i64 arithmetic, constant cases, i64 returns, fixed direct calls and i64 PHIs. Destinations are non-entry labels of the source function. |
| Phases | 3 | Only a closed body has a terminator. The emitter traverses the incoming index before the ordinary operations. Only closed bodies can appear in completed output. |
| Edge index | 2 | Every successor occurrence contributes the same source block's last result, once per occurrence. Repeated edges from one predecessor cannot disagree. |
| Local prefix | 3 | No public operand selection. Each operation reads the previous result or a local input. The PHI reads a source's final value on that edge. |
| Local admission | 1 | A runtime case value needs a vacant slot. A duplicate is rejected before any edge changes. |

Start with all required internal definitions requested. Each admitted
successor contributes a source and requests its destination. A new
non-entry block therefore already has an incoming occurrence. Finishing
a block prevents further ordinary definitions there. Its outgoing operand
is stable. A late predecessor extends the incoming index without changing
the identity of the PHI. An empty request set plus no open blocks or
partial switches then implies a closed graph. External declarations are
already well-formed. This argument assumes uninterrupted updates, the
fixture's fixed names and types, and access only through the stated
operations. The open maps retain forgotten writers' work.

**Try to falsify it.** Allow one arbitrary operand from another block and
add a later bypass. Dominance can disappear. Allow changing a sent value
independently of the saved edge and an existing PHI can be wrong. Permit
erasing an operation and the ordinal ID can alias its successor. See
[availability](../availability.md), [storage](storage.md) and
[interruption](publication.md). Closing these holes is essential before
generalizing the argument.

## Destructive controls on emitted text

The same commands on Rust 1.96.0 and 1.101.0 fed the original graph and
22 single replacements through LLVMKit's parser and separate borrowed
verification. The script asserts the stage for each case and the exact
verifier rule on the later failures. No IR was executed.

| Outcome per compiler | Cases |
| --- | --- |
| 14 rejected during parsing | Wrong operand, opcode family, return, missing end, late PHI, incoming type, missing duplicate edge, differing duplicate value, duplicate case, key type, nonconstant case, explicit call count and type, internal declaration |
| 4 rejected by verification | Entry target, wrong PHI edge, bypass of a definition, self-reference |
| 5 accepted | Original, subtraction instead of addition, different same-signature callee, shorter call, different last argument type |

The last two controls deserve care. Given `@Odd(i64, i1)`, these spellings
present different information to the reader.

```llvm
%a = call i64 @Odd(i64 %x)            ; infers i64(i64)
%b = call i64 (i64, i1) @Odd(i64 %x)  ; missing an explicit parameter
```

In [22.1.4 · `LLParser::parseCall`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/AsmParser/LLParser.cpp)
and [main · `LLParser::parseCall`](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/lib/AsmParser/LLParser.cpp),
short syntax can infer the call-site type. The verifier compares actuals
with that type in [22.1.4 · `Verifier::visitCallBase`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp)
and [main · `Verifier::visitCallBase`](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/lib/IR/Verifier.cpp).
Compare [LLVMKit · `check_call`](../../../../../../crates/llvmkit-ir/src/verifier.rs)
and the `fn_ty_data` lookup in [the script](lookups.py) at the same source.
Acceptance alone establishes neither ABI compatibility nor intent. A
typed direct call should take its signature from the selected declaration.
An explicitly supplied indirect call type requires its own evidence.
Never silently infer a different declaration from arguments.

## Where to keep the verifier

Give each supported instruction family a row per predicate, including
owner, structural types, placement, use registration, mutation routes,
interruption recovery and a negative control. Keep the full D8 boundary
while any applicable predicate lacks an argument. Check module flags,
attribute combinations, metadata, intrinsic constraints, EH and nonlocal
use rules too. The local enum is smaller than the LLVM specification.

Pin the rules to a target revision. For example a dedicated tail-call
operation can consume the ordinary writer and constrain the remaining
suffix. [Release · `Verifier::verifyMustTailCall`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp)
allows an intervening bitcast under conditions.
[Current main · `Verifier::verifyMustTailCall`](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/lib/IR/Verifier.cpp)
requires the return immediately. A public promise derived from one
revision must be reviewed when tracking the other. Upstream comparisons
are source readings. The controls above ran against LLVMKit.
