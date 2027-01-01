# Which failures belong to LLVMKit?

The promise is about the **origin** of failure across a safe call,
including helpers, dependencies, generated code and destruction. A Rust
stack frame in std does not transfer responsibility for a bad argument.

| Event | Strongest honest promise |
|---|---|
| LLVMKit or a dependency acting on its behalf | No library-originated runtime panic, abort, silently omitted effect or hang as a substitute for returning. Includes debug builds, hostile safe inputs, unverified data, unwinding cleanup and stale handles. If the operation can actually refuse, say why and return that refusal at the first sufficient boundary. |
| Downstream code invoked explicitly or by a trait or destructor | Its behavior cannot be certified by LLVMKit. Allow an unwind to propagate on unwind-capable builds. Keep the graph at a valid prefix, without executing downstream code in the joint write or holding a dynamic loan it could collide with. Honor a callback's typed failure. Distinguish before vs after publication. |
| Allocation of a valid layout fails | Follow the documented target allocation policy. On the ordinary std target the default failure handler terminates. Rust permits a different policy, including panic. No claim of progress or recovery across resource exhaustion. No intentional calls to that handler to disguise input errors. Recoverable resource APIs must cover every required allocation. |
| Stack, address space or external process termination | No guarantee that the host survives. Remove unbounded recursion and predictable representation limits. A finite input that drives a recursive destructor off a normal stack or a known impossible layout is still a design problem. |
| Compiler or tool invocation | A deliberate compile-time rejection, const-evaluation failure or external test assertion differs from a runtime panic. Keep diagnostics comprehensible and preserve both compile-fail and compiling controls. |

These distinctions apply to both direct and Result APIs. A caller
panicking on a returned diagnostic is the caller's choice. A diagnostic
formatted through broken library Display code is LLVMKit's responsibility.

## Transitive checklist

| Potential route | Specific exposure and disposition |
|---|---|
| Indexing and projections | Index, slice range, UTF-8 byte boundary, split, fixed-size copy, remove, invalid shifts and mismatched iterator lengths can panic. Admit at the dynamic boundary. Prefer array destructuring, typed tuple/field witnesses, exact chunks, zipping only after length equality is known, and get with a meaningful error for new input. A shorter zip silently loses work. See function_signature.rs:1365–1377, asm_writer.rs:4016 and use_list.rs:116,138. Pass the admitted tuple or typed payload through the internal API. |
| Numeric domains | Include signed MIN / −1 and remainder, zero divisors, abs, negation, powers of two, byte-to-bit conversion, inclusive endpoint adjustments and shift count. Rust release wrapping is no proof. Use a mathematical range proof, checked operation or wider domain. Use explicit modulo only for a specified bit-vector meaning. For LLVM flags, poison, undefined and no-fold cases follow the upstream rule without executing a trapping host operation. Never use saturation to claim a layout fits. Review data_layout.rs:2248–2251 under its prescribed layout semantics before adopting it elsewhere. |
| Conversion and enums | `as` can truncate silently. Use static width relations, fixed byte decomposition or TryFrom at admission. A nonzero alignment can store the validated power of two directly and derive its logarithm, avoiding support/alignment.rs:44's reconstruction branch. Keep raw unknown enum codes separate from total matches over admitted enums. |
| Counts, names and containers | Check count, byte layout, alignment, string expansion and suffix bounds before the first irreversible effect. See [PF-1 and PF-2](capacity.md). Vec::push, collect, extend, boxed slices, HashMap entry, String formatting and infallible reserve can all grow. Prior reserve only helps when the exact capacity proof survives aliases and intervening work. try_reserve can conflate layout and resource failures. Never consume a fallible iterator through an unchecked size hint or trust an arbitrary ExactSizeIterator implementation for evidence. |
| Storage and interning | llvm_context.rs:107 holds a mutable RefCell loan of a HashMap through entry and insertion. The current append closure is private. Keep Eq, Hash, Ord, Clone and Drop closed as well. Deduplicate before spending a name or ID. For operation-owned records prepare exact storage first and transfer it without growth. A flat Vec and a segmented arena have different limits. [boxcar 0.2.14](https://docs.rs/crate/boxcar/0.2.14/source/src/vec/raw.rs) reserves an inflight index, panics on next_index_overflow and can reject an uninitialized index. Its isize bound needs a proof for nonzero live elements, reservations, holes and any push_with unwind. No client-triggered boxcar panic was shown here. Segmentation alone proves none of these. |
| Reverse registration | use_list.rs:85–90 appends a slot, increments live and may then grow a HashMap and a second Vec. The live count is bounded by well-formed storage. That fact alone cannot justify growth of the other structures. No API closes the joint write by returning a Result after the first visible mutation. Derive forward and reverse edges from one definition and prepare for duplicate occurrences. |
| Borrow and reentry | publication_cell.rs:51,68 call RefCell borrow and borrow_mut. Shared-count overflow, conflicting loans or forgotten guards are distinct. Prefer exclusive fields, split references or private copy cells. A checked try_borrow belongs at genuine contention only. Do not retain consumer-reachable guards across conversion, printing, callbacks, iterator execution or Drop. OnceCell::get_or_init can panic on reentry. A private set with ownership of an unplaced value is different. |
| Locks and counters | A poisoned guard is evidence of potential interruption. data_layout.rs:996 and the [wide root experiment](../publication/roots.rs) read through it. Require a proof that every unwinding path leaves exact state before continuing. Otherwise prevent exposure or surface recovery failure. Audit reentrant locking and allocator entry. A compromised counter cannot be reset. A fixed revision or identity can exhaust over time even with few live objects. Check once at an actual issuer or change the representation. |
| Sharing and forgetting | Rust 1.96 alloc/src/sync.rs:1941,2416 includes both an assertion and an abort path for excessive reference counts. Repeated clone or downgrade with forget can consume counts without retaining comparable storage. A large count alone does not make this impossible. Keep graph-local handles cheap and non-owning. Avoid unbounded hidden refcount changes on arbitrary calls. A user cloning an independently obtained Arc is a different boundary. |
| Formatting and error paths | Display can return fmt::Error for a failing sink. Fabricating fmt::Error for invalid IR can make format! or to_string panic even with an infallible sink. Use a checked renderer for actual data failures, propagate sink errors and never infer success from a partial write. A hostile sink may reenter. An error's own Debug, Display, source chain and Drop need the same review. |
| Recursion and cleanup | Use bounded traversal or explicit worklists for recursive types, deeply nested aggregates, cycles, use graphs, folding and deletion. An iterative walk with recursively owned intermediate data may still overflow in Drop. Inspect early returns and initialization failures including partially consumed iterators and rollback. Ensure cleanup is private, bounded, allocation-free and callback-free whenever it protects graph state. Never rely on Drop for an essential state change. |
| Build and dependencies | Audit enabled features, target width, proc macro output, const vs runtime execution and the exact lockfile. A safe Rust wrapper can call a dependency that panics. A production ban on writing unsafe code remains. Standard-library internals and dependency implementations remain external trust assumptions, subject to version review. |

## Publication order and partial success

```text
typed inputs + position
      │
      ├─ existing exact evidence ─────────────────┐
      └─ new fact → admit or report its error ───┤
                                                 ▼
                         recognized or custom fold decision
                           │                         │
                      reuse result              insert result
                           │                         │
                       no name              prepare exact records
                           │                  and all occurrences
                           │                         │
                           │                 closed exclusive write
                           │                         │
                           └─────────┬───────────────┘
                                     ▼
                           committed result visible
                                     │
                       optional user notification / Drop
```

Preparation is local to this operation, including conversion of user
input into private data. A user failure before publication preserves
earlier independent success. After publication it cannot undo success.
An error-bearing notification should identify the committed outcome.
A panicking callback may prevent the caller from receiving that outcome.
The owner must remain inspectable on reentry. Dropping a callback that
has another panicking destructor while unwinding can terminate Rust.
No safe API can guarantee survival of two arbitrary user unwinds.
Minimize exposure by borrowing names and other inputs and keeping
consumer-owned data out of records and rollback. If an initializer can
reenter through another route, reacquire facts or forbid that route
before relying on them. A raw alias, hidden context or swallowed poison
error is never evidence.

Preserve the [publication matrix](../publication/matrix.md) under these
conditions. Exact unflagged arithmetic, proven local memory access,
admitted projections and typed return can stay direct. Ordinary and
scoped helpers use the same issuer. A persistent ID presented to an
unrelated owner, fresh type/shape relationship, unresolved CFG condition,
arbitrary raw name on insertion, exhausted finite ID, target constraint,
untrusted substitution or demanded completion may need its own specific
error. Resolve each fact once for its valid lifetime. A proof that a
library cannot panic does not prove that the operation must succeed.
