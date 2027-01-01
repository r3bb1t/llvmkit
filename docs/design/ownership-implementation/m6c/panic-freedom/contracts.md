# Which contract is actually in force?

The table records the research baseline at
[23ae5804](https://github.com/r3bb1t/llvmkit/blob/23ae5804/AGENTS.md).
Its references to AGENTS.md and line numbers describe that revision.
The [current instructions](../../../../../AGENTS.md) retire the exceptions.
[Mandatory D18](../architecture.md#d18-panic-freedom-across-safe-calls)
governs the migration. The historical analysis below preserves the
original conflicts and reproductions.

| Tension | Evidence | Recommended resolution |
|---|---|---|
| Honest fallibility vs a documented panic with a fallible twin | AGENTS.md introductory rules at 29 and 82, D7 restatement at 294, and rules at 501 and 514 | Remove the twin and exception rules. A doc comment cannot discharge a failure. A single checked boundary suffices for open inputs. Give admitted operations their own stronger receiver. |
| Dynamic construction called infallible at line 501 | LSP and production `Module::dynamic` expose `ModuleIdExhausted` | Keep that result for today's finite allocator. Direct construction needs a genuinely non-exhausting identity design under the allocator policy. Reissuing an ID breaks D7 even after the module dies. |
| Named exception for both `view` methods | Removed in 95d73178. Production module.rs:3737–3751 and 6807–6824, negative controls below | Retire the exception. Keep `resolve(id) -> IrResult<...>` across independently owned or stale state. Successful lookup proves liveness, not dominance. Inside a compatible loan carry the established reference. |
| `try_view` presence-only query | Both implementations use `resolve(id).ok()`, collapsing foreign, missing and interrupted | Omit this overload in the new surface. Use `Result<Option<_>, E>` only for a search that really permits an absent match. A known ID that cannot resolve deserves its exact error. |
| Invariant-message exception for `unreachable!` | AGENTS.md:514, e.g. typed global accessed through a general payload (global_variable.rs:594), PHI construction (phi_insertion.rs:295–298), unsized walk (data_layout.rs:1053, docs/divergences.md around 1411) | Retire for production LLVMKit source, including helpers and generated code. Carry the typed payload or sized decomposition, derive the result from the actual constructor and use exhaustive cases. Validate a genuine dynamic discrepancy where first knowable. A new generic internal error for every impossible branch also fails this test. |
| Existing wrappers, `debug_assert!` and implicit std checks | The five banned spellings at line 514 are insufficient. Clippy unnecessary_wraps only covers one direction. | Same obligations in debug and release, including integer checks, dependencies and generated cleanup. A third-party check needs a versioned proof or a different boundary. Assertions belong in independent test controls. |
| D10 and upstream exceptional IR | LLVM poison, target UB, a deliberate LLVM `unreachable` terminator and a Rust unreachable branch are distinct | Follow the approved D10 clarification. Never execute a potentially trapping host operation to implement one of these. Preserve LLVM semantics, including no-fold where specified. Keep unverified IR inspectable. |
| Construction success and interruption | D17 and the subsequent publication totality amendment | A direct call must survive all reachable sibling operations with that authority. User unwinding can preclude returning. No newly visible half-operation and no destructive rollback of earlier success. |

## Other obligations retained

D1/D2 restrict transitions. A consumed writer cannot emit again. Safe
forgetting can still abandon it. No promise depends on Drop running.
D3/D4/D6 and D12–D15 carry typed operands, relationships and projections
through the implementation. A generic downcast followed by a panic or a
default defeats the guarantee. D5 includes every operand occurrence and
reverse edge in the commit. D7/D16 separate durable owner, graph, local
availability and permission. D8 still requires independent verification
for the existing verified grade. D9 bars reentry through live traversal
or mutable internals. D11 covers the sources of all controls, including
Rust-specific adverse inputs. D17 does not establish host totality on
its own. In particular a graph can still verify after a silently skipped
instruction.

## Integrated replay

Run `python3 integrated.py` with the environment in the index. The runner
uses the isolated functions manifest and compiles the consumer against
the exact rlib chosen by Cargo's JSON output. Both that dependency and
the external consumers enable overflow checks. On Rust 1.96.0 debug was
opt 0 with assertions, release opt 3 without debug assertions. This is
the research manifest's release profile. A third checked run uses opt 1 without debug assertions, matching
the workspace optimization level while still building through the
isolated manifest. None of the runs changes panic policy.

| External program | Observed exit statuses in each of the three configurations, raw and O2 |
|---|---|
| [consumer](consumer.rs), argc 1, 2, 9, 17 | 99, 101, 115, 131 |
| [reentry](../publication/reenter.rs), same inputs | 46, 47, 54, 62 |
| [billing](../erasure/examples/billing.rs), argc 1, 2, 3, 4, library i37, custom i137 and interrupted i37 separately | 89, 94, 97, 100 in each mode |

All fifteen generated modules ran through LLVM 22.1.4 assembly, verification, use-list
order checking and execution before and after optimization. The new
consumer builds a function, folds 40 + 2, adds a repeated operand, updates
typed memory in a scoped helper, resolves an ID and returns. Each profile
rejected both obsolete method spellings with E0599 and reported
`ForeignValueId` for both foreign lookups. The unchanged reentry program
also demonstrates a hostile name conversion before publication, a user
destructor after it, a nested writer and mutation refusal during printing.
The catches are external test observations of deliberately raised
payloads. These successes do not certify every path in the linked library.
Existing names, fallible operations and erasure in the baseline are
observations of current behavior, not proposals for the new surface.
