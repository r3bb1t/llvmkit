# Editable evidence · proposed consumer contract

**Decision for review.** Preserve read-only classification separately from an exclusive, consuming rewrite site. Give ordinary verified scalar code the loop below. For unrestricted IR, first choose a traversal with that exact eligibility contract. Never define “all adds” to silently skip unsupported uses. Keep a general checked path for arbitrary sites, replacement candidates and wider effects. The names are experimental.

## One ordinary program

Compiled verbatim in [client.rs](client.rs). The fixture makes a closed module. The explicit audit at the end is a differential control. Only the experiment lets this writer retain internally established validity.

```rust
pub fn simplify(editor: &mut Editor<'_>) {
    while let Some(add) = editor.next_add() {
        let (lhs, rhs) = add.operands();
        if rhs.is_zero() {
            add.replace_with(lhs);
        }
    }
}
```

`next_add` advances first, returns a single location and borrows the editor exclusively through that step. Merely inspecting or dropping the location leaves IR unchanged. `replace_with` consumes the location, rewires every use in order and retires the old instruction. `lhs` is a role-derived operand of this location. It is not a permanent ID, arbitrary producer, generic user or editable slot. It carries the scalar operation's exact family and the right to substitute here, **not** a proof of arithmetic equivalence. Generalize over the independently known exact result family only where specified. A comparison's i64 inputs do not fit its i1 result. With dynamic widths the proof is this operation's same-shape relation, never just equality of two Rust dynamic markers.

Compare LLVM 22.1.4 in [reference.cpp](reference.cpp). In C++ an early-increment range avoids touching the erased iterator, a check selects the opcode, the author maps 0/1 to roles and checks ConstantInt, then must coordinate RAUW and removal. Upstream InstCombine also maintains its worklist and handles self. Convenience in either language depends on which obligations the editor has already paid for.

```cpp
// Sketch for this proven fragment only.
for (Instruction &I : make_early_inc_range(B)) {
  if (I.getOpcode() != Instruction::Add) continue;
  auto *R = dyn_cast<ConstantInt>(I.getOperand(1));
  if (R && R->isZero()) {
    I.replaceAllUsesWith(I.getOperand(0));
    I.eraseFromParent();
  }
}
```

The more useful API is a pass-defined match. [opclient.rs](opclient.rs) compiles both of these patterns. No built-in optimization rule, manual preservation, explicit revision or erased identity is needed.

```rust
pub fn constants_first(editor: &mut Editor<'_>) {
    while let Some(binary) = editor.next_binary() {
        let (lhs, rhs) = binary.operands();
        match (binary.kind(), lhs.constant(), rhs.constant()) {
            (BinaryKind::Add, None, Some(_)) => binary.set_operands(rhs, lhs),
            _ => (),
        }
    }
}

fn identity(i: BinaryEdit<'_, '_>) {
    let (a, b) = i.operands();
    match i.kind() {
        BinaryKind::Add if a.is_zero() => i.replace_with(b),
        BinaryKind::Sub | BinaryKind::Add if b.is_zero() => i.replace_with(a),
        _ => (),
    }
}
```

`set_operands` keeps the instruction and its incarnation. It updates just changed roles in order, even when both refer to the same definition. It invalidates an old match. `replace_with` retires the instruction, never redirects the original ID. `insert_copy` proves placement and arguments at the location but intentionally uses NoFolder in this control. A production insertion should reborrow the shared emitter at a proven gap, inherit its normal folding and distinguish reused results from new instructions. Do not copy the prototype's insertion spelling into a default emitter.

**Two counterexamples.** [boundary.py](boundary.py) accepts a foreign replacement in a naive invariant-loan design. Two independent borrows can get the same lifetime. In the actual lab, a higher-ranked manager invocation issues one editor with an invariant invocation identity, then an invariant reborrow identifies one step. No public brand mint, clone, splitting of editors in that invocation or unchecked next call. The same lifetime syntax on two independent session objects alone would be insufficient. [The LLVM regression](evidence/boundary.txt) also shows an add that is its own operand can pass verification in unreachable IR. Replacing it with itself and deleting it would break the graph. The original loop cannot be total over *every* LLVM add just because input is verified. Do not manufacture poison or exit successfully without doing the requested work.

For a general module expose unfiltered read traversal, then a clearly named specialized range such as `editor.reachable_adds()` **only if** other obligations are also covered. Prefer `editor.replaceable_adds()` with documented restrictions or an explicit split between ordinary and exceptional cases. A reachability proof alone cannot cover all user constraints and metadata. For unrestricted enumeration return a typed match distinguishing approved rewrite sites from inspectable exceptional ones. The exception route must offer explicit checked rewrites. The lab's `next_add` has the shorter name because the entire input language already meets those restrictions.

## Ownership and discoverability

* Read-only `instructions()` is a real iterator of borrowed, role-aware variants. It supports match, filtering and ordinary loops without constructing occurrence snapshots. `client::collect` observes Add, direct Call and paired PHI entries. Duplicates survive. An owning worklist stores just `IntId` and reopens current role evidence. Witnesses to a previous pattern require the exact matching dependencies, including negative facts. An ID alone does not grant that. Do not promise a queued instruction will still exist.
* A conventional mutable Iterator would permit keeping items from successive steps. It cannot grant this exclusive, invalidating site contract. Use an inherent lending next method, no public GAT or extra closure per instruction. The hidden issuance boundary can be `module.run(pipeline)` with an ordinary named function. Reusable helper arguments show at most the two inferred lifetimes above. A movable module, a session holding typed IDs and an ordinary mutable helper need no TLS. A returned editor that freely shares the same Rust brand with a second session must instead bind selection internally (e.g. choosing one of two named roles), use a true root brand or admit owner equality. No claim that all lifetime restrictions can be erased.
* [Live rust-analyzer results](evidence/lsp.txt) give `AddEdit<'_, '_>`, `Operand<'_, '_>`, `BinaryEdit<'_, '_>`, `Vec<IntId>` and `Incoming<'_>`. Invoking definition on replacement goes to graph.rs, changing both roles goes to binary.rs. Completion on the subexpression only offers its matching operations. The experimental completion list still includes redundant `replace_with_left` and diagnostic methods. Keep the general operation, hide instrumentation and omit the extra role shortcut unless a non-generative API actually needs it.
* [Rustc negatives](evidence/compiler.txt) cover consumption (E0382), saved or forgotten loans (E0499), immutable reader plus mutation (E0502), nested or escaped invocation (E0521), raw graph access, type mismatch and attempts to edit unverified input. Separate unrelated function parameters correctly fail lifetime unification, although the message is less helpful than the nominal type errors. Show a “store the ID and rematch” example alongside those methods. The laboratory uses `Operand` only for witnessed i64 roles. Do not export it as a family-independent value.

## Fallibility by boundary

Direct means direct **under the stated evidence**. The right column names a reachable alternative or explains exactly why an experimental check is redundant. Open cases remain checked until their proofs exist. Distinguish normal exhaustion/absence, refusal, and a required change. Silent failure to replace is never an acceptable outcome.

| Operation | Strongest direction | Boundary or counterexample |
|---|---|---|
| Parse, verify external IR | Result, once per new input or loss of coverage | An undefined reference or missing terminator cannot yield verified evidence. Fixture generation is not parsing. |
| Privately admitted module to editor | Direct exclusive reborrow | A quarantined module exposed behind the same dynamic facade must first report interruption. A call to an arbitrary fallible user pass can also return its error. The lab uses one Result seam for both. |
| Read iteration, next site | Iterator or Option | Empty block after filtering, end of stream. No Result for a current borrow. Do not conflate terminal exhaustion with unsupported effects. |
| Opcode, lhs/rhs, incoming pair, call roles | Direct | Classifier establishes arity, exact shape, ownership and relationship. Unverified malformed data must first validate those facts. A call argument by runtime index may be absent. |
| Constant projection, optional metadata, flags | Option for genuinely optional facts, bool for predicates | An argument is not necessarily a constant. An arbitrary call need not carry an annotation. The control's literal annotation and callee are fixed by construction. |
| Operand of this admitted binary as replacement | Direct, consuming, ordered | Definition precedes the site, same exact type and transferable to all admitted users. Self in unreachable IR defeats a blanket theorem. Flags, non-data references and downstream constraints require coverage. |
| Existing operands in new roles | Direct under proven interchangeable role classes | Same-type i64 binary roles in this fragment are interchangeable structurally. An arbitrary live value cannot replace an intrinsic immarg. Swapping operands of subtraction changes its meaning. |
| Persistent identity from permanent observation | Direct | Never extract an exact LLVM ID for a private provisional SSA node. No implicit retargeting. |
| Revisit detached ID | Result for wrong owner, missing generation or wrong function, Option for normal worklist disappearance when owner proved | Erasure followed by free-slot reuse is tested. For the prototype only Add IDs escape, so a separate wrong-opcode error is redundant there. A general IntId from a load still needs classification. |
| Replace from independent ID | Checked or accept previously proven available operand | A later add or sibling branch does not dominate the site. The backwards scan is a control for a straight-line block. Do not rescan for an admitted role. |
| Erase | Direct on `Unused` with an independent deadness contract | An unused store, throwing call, used definition or required terminator cannot simply disappear. Keep drop, replace-all-and-erase and same-ID update distinct. |
| Insert | Direct at proven placement with a total publisher, otherwise checked | Inserting between musttail and ret breaks adjacency. Here pool growth can refuse at the compact coordinate bound before inserting. No production cap authorized. |
| Built-in fold | Explicit decline or result, no redundant validation | Nonconstant operands can decline. 2 + 3 may need to materialize 5 at a full pool. The control handles only this fold. A custom answer needs structural admission and the author's refinement proof. |
| DCE, CFG and PHI repair | Direct for an admitted closed operation, bool when pattern absent | Branch may already be gone. The sole admitted collapse has identical incoming values for both edges. A second predecessor, blockaddress, EH, differing incoming values or parallel-edge multiplicity can change the required repair. Coordinate all writes or refuse before the first. |
| Query analysis | Direct for established cache evidence or a total provider | The prototype can fail allocating scratch on a cold miss. The post-query missing-cache arm is redundant for an atomic successful query. A provider returning a borrowed entry should remove it. Arbitrary external analyses can fail. |
| Worklist push and processing | No allocation for a streaming visitor, checked growth in the control | A new dynamic list can exceed legal layout. Reject stale queued entries or explicitly define their removal policy. No per-use allocation for the common path. |
| Runs, diagnostics and sinks | Parameterize by real effects | A downstream pass can decline after earlier commits, a writer can hit a full disk. A pure direct helper has no reason to construct Ok. A callback panic is external, not mechanical success. |
| Recovery | Exclusive recovery route | An interrupted primitive cannot expose its intermediate graph as valid. Quarantine is demonstrated, full repair is not. Reverify uncertain boundaries before returning verified authority. |

[Additional D18 and maintenance conditions](INVARIANTS.md) apply even to direct methods. [wrong.rs](wrong.rs) is a runnable warning. The right operand of x + 0 is structurally admissible. Replacing the sum with it changes (9 + 0) + 4 from 13 to 4. Both forms pass LLVM verification and use-list tests. In the positive tests, swapping operands, removing identities and simplifying a repeated edge preserve sampled execution.
