# D13 investigation — where does a typed result come from?

Research only, based on c236372d. [Earlier failure](retention.md) ·
[Working D13](../doctrine-drafts.md#d13-enforce-invariants-inside-the-implementation)
· [Provenance](UPSTREAM.md). Ordinary and scoped entry should call the
same emitter. This work assigns no new public obligations.

## Two open production defects

| Still open | Reproduction and acceptance criterion |
| --- | --- |
| [Foreign DemandedBits input](identity.md#two-actual-wrong-answers) | Run the owner example. Two same-brand modules can both have slot 5. The foreign dead i64 instruction currently gets a 32-bit answer and false for deadness. Require domain admission before both lookups. A sparse miss cannot imply membership. |
| [Same-space addrspacecast](casts.md#production-contradiction-to-fix-first) | Run check.py with the LLVM tools. The builder emits AS3 → AS3 and Module::verify accepts it. LLVM rejects it. Require the distinct-space premise before emission and independently in verification. Retain AS3 → AS5. |

Both characterizations describe defects, not desirable behaviour. Invert
them on the fixed dependency. Neither fix is in this research.

## First checkpoint — production path

Run `python3 issuer_lsp.py` from this directory, using the [lab setup](README.md#reproduce).
rust-analyzer 1.96.0 found 19 folder implementations including tests,
11 references to push_instruction and three to register_instruction_uses.
These are navigation results at the baseline. Check actual call sites before
changing anything, including clone and edit paths. Relevant production files
are under [llvmkit-ir/src](../../../../../crates/llvmkit-ir/src).

* ir_builder.rs int_binop_outcome takes an opcode **and** a kind constructor.
  The opcode controls the folding hook. The constructor controls insertion.
  Use one operation for both. trunc_dyn admits the destination and checks
  strict narrowing but routes through an erased fold and returns IntDyn.
* ir_builder/folder.rs and accept_folded_int explicitly account for internal
  typed handles made from mismatched payloads. checked_folded_value checks
  owner, exact type and availability. Keep these checks on the old route.
* append_int_at, link_instruction and instruction.rs push_instruction
  eventually pass a separate TypeSlot and kind. The latter function already
  retrieves the actual stored instruction for registration. Preserve this
  good property. Change the callable boundary that separately accepts the
  user slot and kind. visit_operand_cells and block_operand_ids account for
  distinct kinds of uses. Preserve the authoritative schema.
* value_id.rs ViewIn for IntValueId gets live_data and uses a debug assertion
  for the width correspondence. Live owner and slot alone cannot establish
  a phantom width. Eliminate the ability to create the lie before relying
  on it at resolution. In particular, a public wrapper around the current
  unchecked internal primitives does not suffice.

LLVM 22.1.4 IRBuilder.h CreateAdd returns the folder answer or inserts.
CreateTrunc additionally returns its input for equal types. The trial below
uses strict narrowing. Preserve the distinction between an explicit LLVMKit
truncation and an upstream convenience that can do nothing.

## Same type, different semantics

Run `python3 issuer_oracle.py` with LLVM_LLI pointing to lli 22.1.4.
[Production consumer](examples/issuer_oracle.rs) · [Driver](issuer_oracle.py).
All four modules passed LLVMKit verification and LLVM 22.1.4 llvm-as and
opt verification. The interpreter made twelve calls, including wraparound.
For source 259 and a separate byte parameter 73, truncation gives 3.

| Caller requested | Returned | Expected | Observed |
| --- | --- | ---: | ---: |
| low + 1 | Actual addition | 4 | 4 |
| low + 1 | Other parameter, despite inserting the addition | 4 | 73 |
| low + 0 | Custom folder reuses low | 3 | 3 |
| low + 1 | Same custom folder reuses low | 4 | 3 |

The second case deliberately substitutes at the caller. The last case
deliberately supplies an incorrect folder. Neither is a defect claim
against the default folder. The final two bodies perform the same work.
Their requests differ. The type, owner, availability and even the original
operand are all correct in the bad fold. A verifier of the resulting IR
cannot reconstruct the discarded request. Check equivalence against the
requested operation, including flags, poison and memory effects.

## Next trials

Move issuance behind a consumed operation, try to splice two operations
at the same privacy level, and test both natural and request-bound folder
answers. Test the final raw storage boundary separately.
