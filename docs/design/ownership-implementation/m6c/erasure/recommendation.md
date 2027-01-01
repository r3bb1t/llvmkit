# Remove the universal operand, keep generic algorithms

**Recommend removing public Value and resolvable ValueId, including
post-classification erasure.** Keep typed value families, exact dynamic
relations, and generic access to the graph through narrowly defined
questions. Preserve an inert owner-tagged key for equality and hashing.
Keep general Type observation with a separate contract for use.

[Proposed text](doctrine.md) · [Migration matrix](migration.md) ·
[Symbol inventory](surface.md) · [Reproduction](README.md)

## The distinction that matters

A value can be known in several independent ways. An add result might
be a scalar i32, the right operand of a subtraction, defined by an
instruction and available at one insertion point. A folded result could
instead be a constant or earlier definition. Asking which instruction
defines it does not require forgetting its type.

```text
typed result ──── id() ───────────► typed persistent definition
     │                                  │
     │                         new visit, admit missing facts
     │                                  ▼
     └── local operation ◄───── available operand at this point

classified occurrence ── role ─────► left / right / incoming(pred, ordinal)
                      ├─ user ─────► instruction observation
                      ├─ definition ► optional instruction ID
                      ├─ global ───► optional direct global
                      └─ key ──────► compare / hash    [no inverse]
```

The key has deliberately less information than the original. This is the
part of the initial hypothesis I would change. Preserving the strongest
facts means retaining the ability to keep them and never making the
caller discard them to do ordinary work. Requiring every answer to carry
every fact would rule out cheap questions such as “have I seen this node?”
A projection leaves the original intact. A recording API should accept
the rich input directly, avoiding a forced round trip through a weak one.

### Where to draw the line

* **Prohibit** any generally reusable erased operand or resolvable
  arbitrary-value identity. Include a common enum, opaque wrapper,
  universal visitor result, trait object, hidden supertrait method,
  `owner.lookup(key)` or pair of conversions that recreates the same
  capability. A public generic parameter that actually retains the
  caller's type is different.
* **Keep** observations like InstructionView, Constant, GlobalValue
  and typed PHI families when they carry a useful restricted semantic
  contract. An operation-specific observation never automatically gains
  data-operand status. A void instruction can be queued and counted.
  It cannot be added to an integer. Do not make “data” a blanket catch-all.
* **Keep** category-preserving widening as an explicit projection.
  IntDyn can refer to a particular i137. It cannot assert that another
  IntDyn has the same width. A fixed typed pair, exact binder or checked
  row can. Treat dropping an application layout separately. Pointer
  address space, vector form and exact IR identity survive.
* **Keep** open traits for supplying untrusted input or observing a
  defined domain. Use narrow sealed capabilities for facts the library
  relies on. An associated type ties a result to its producer only if
  the implementation establishes it. Verify the projection, including
  concrete impls, before trusting it.
* **Keep** real heterogeneity where the grammar or algorithm needs it.
  A signature, a metadata record or a worklist may span many shapes.
  Bind order, exact descriptors and related payloads in their owner.
  Offer a typed visitor or an operation on the whole relation. Never
  require a pass to switch over unrelated opcodes just to traverse uses.

## What writing the code feels like

### Local and stored computation

From [frontend.rs](examples/frontend.rs), using the approved emitter.

```rust
let mut b = module.add_function::<Sig>(name)?.entry();
let (x, y) = b.params();
let z = recurrence(&mut b, x, y, 2);
b.ret(z);
```

```rust
let old = b.admit(locals.get(Total))?;
let (mut wide, x, y) = b.admit_pair(locals.get(Factors))?;
let product = recurrence(&mut wide, x, y, n);
let low = wide.low_word(product);
let next = recurrence(b, old, low, n);
locals.set(Total, b.id(next));
```

The same algorithm accepts a statically known width and a dynamically
established exact width. A stored relationship needs its actual endpoints,
not a saved boolean that “those widths once matched.” The old lab's
generic `Value<P,T>` is a typed operand. A family name such as `Int<P,W>`
is clearer for public signatures. The D3 prohibition concerns the universal
carrier in production, not this type parameterization.

### Generic work

From the [backward slice](examples/graph.rs), after releasing the writer.

```rust
while let Some(id) = pending.pop() {
    let node = id.observe(owner)?;
    for use_site in edges(node.classify())? {
        *frequency.entry(use_site.resolved_key()).or_default() += 1;
        if let Some(next) = use_site.definition() && definitions.insert(next) {
            pending.push(next);
        }
    }
}
```

The order-sensitive DCE helper and the typed branch are in
[graph.md](graph.md). In the recommended API the existing classified
method supplies those occurrences directly. Only the compatibility
adapter needs the old handles in this example. The adapter proves a
consumer can be written without those handles. It does not establish
that the production public surface is closed.

### Where the hypothesis meets a real limit

A serializer can number nodes by identity, then read each node through
its defining role. A reverse index can count occurrences. A worklist
can be heterogeneous over instructions. None needs a universal operand.

A generic deferred substitution table, by contrast, needs to preserve
arbitrary **payloads**, including future operands whose families the
caller did not know when building the table. An equality key cannot
recover those. A table offering “give me any saved object and let me
reinterpret it later” is the forbidden facility itself. Preserve the
algorithm by letting the owner retain *both sides* of an admitted
substitution with their exact relation. Let callers visit a classified
entry or ask the owner to apply it at a current target. Recheck changed
premises. For source-language types outside LLVMKit the application
chooses its own sum, keyed columns or extension storage.

That general substitution interface is a design requirement to prototype
before deleting the old editing routes. The experiments cover typed
columns, runtime argument packets and scheduling. They do not prove
a replacement for every future plugin. If a real client needs arbitrary
payload round trips, require a compiling counterexample and design
the missing role first. A weaker library-wide contract should require
stronger evidence than an inconvenience in one port.

## One authoritative representation

Keep typed operation records and the existing structural registration
principle. Use a compact owner-local endpoint for indexing where the
arena must represent heterogeneous relations. There is no demonstrated
need for a raw semantic Value in an arithmetic helper. Neither is a
uniform slot mathematically necessary for every possible implementation.
It is a sensible physical coordinate for the existing graph.

| Layer | Retained information | Permitted reduction |
| --- | --- | --- |
| Issue and fold | Exact inputs, ownership, availability, properties and result contract | Produce the typed result, or commit the matching operation |
| Store | Authoritative opcode and role fields, identity, exact type reference, relevant relation | Store family- or role-indexed cells. No duplicate semantic graph. |
| Register and traverse | One exhaustive role walk plus the existing successor channel | Project owner-local slots solely for index maintenance, numbering and other structural consumers |
| Observe | Classified role, actual typed user, endpoints and relationship where known | Ask for the minimal fact. Resolve global wrappers explicitly. |
| Resume or edit | Typed identities, same-object relations and applicable current authority | Reacquire only current premises. Refuse owner, function, shape or stale-target contradictions before mutation. |

Never expose a correlated `raw_slot + caller_chosen_T` constructor.
Use a private issuer whose inputs justify the result. Classification of
untrusted input checks the missing fact before returning a strong type.
Keep the D5 walk authoritative, including order and duplicates. Route
semantic access and registration through the same fields. Do not derive
typed operands by rescanning a separately maintained untyped graph.
A closed instruction enum belongs to the grammar. A giant value enum
would introduce a second, unrelated classification axis.

The [issuer tests](internal.md) show why moving an erased payload behind
private fields is insufficient. An opaque closure protects a particular
relationship even inside the module. Its cost makes it a selective
technique. The [measurements](measurements.md) favor typed IDs for
persistent worklists. The [foreign mask reproducer](owner-and-type.md)
shows why a local slot must remain tied to its admitted owner regardless
of what the public type is called.

## Implementation order if approved

1. Preserve the D7 reproducer and correct the foreign lookup contract
   independently. Lock shared and reissued brands, liveness and
   function-local premises. Do not wait for wholesale API removal.
2. Add downstream closure tests for forbidden compositions. Define
   typed observations, direct global projections, instruction IDs and
   the exact limits of identity-only keys. Migrate scheduling, source
   locations and counts.
3. Establish one internally typed instruction and fold path through
   registration, observation and a typed edit target. Run the same
   representation-level splice, order, owner and failure controls.
4. Carry typed static signatures and owner-bound runtime schemas through
   calls, block arguments, PHIs, constants, aggregates and SSA state.
   Test unverified observations with missing relationships separately.
5. Close matcher, metadata, extension and deferred rewrite consumers,
   including a genuinely heterogeneous substitution client. Then remove
   public universal carriers and their trait and conversion routes
   together. Regenerate the signature inventory and rerun the compiler,
   upstream, D5 and D17 checks before claiming coverage.

## Decision for discussion

Should heterogeneous equality and hashing be available as a public,
non-resolvable key? I recommend **yes**. This lets an ordinary
HashMap or HashSet work across families with no special collection API.
If even that projection is disallowed, owner-managed maps can keep the
key private, but arbitrary downstream graph algorithms then need extra
collection or visitor interfaces. A typed instruction ID is still the
right queue element either way.

I would keep exact Type observations and restrict their use as described
[separately](owner-and-type.md). These recommendations leave publication,
optimizers, parser design and M7 untouched.
