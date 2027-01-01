# What must a function's caller name?

[Consumer](lab/examples/completion.rs) · [Model](lab/src/construction.rs) ·
[Rejected programs](controls/ownership.rs) · [Previous failure](../validity/construction/sum.md)

## An ordinary loop

```rust
fn build_function(module: ModuleBuilder<'_>, d: Declaration) -> ModuleBuilder<'_> {
    make_guard!(function);
    let f = module.add_function(d, function);
    end(f.append_block(), 4)
}

for declaration in declarations {
    module = build_function(module, declaration);
}
```

The anonymous lifetime borrows durable storage. It does not count functions.
There is no First, Next, or associated step type. The runnable version
branches in Rust between building a straight function and building a
conditional. Its Batch struct owns application inputs. A method borrowing
both the batch and module must name the module lifetime to disambiguate
what the result borrows. The declaration owns its data.

For the common macro-free version use ordinary imperative code inside
one function-opening callback. Callers of the helper see exactly the
same signature as above.

```rust
fn build_function(module: ModuleBuilder<'_>, d: Declaration) -> ModuleBuilder<'_> {
    module.define(d, |f| end(f.append_block(), 4))
}
```

A body callback must return the **same** module. In the lab the surrounding
builder has a defaulted origin parameter. The callback temporarily sees a
fresh invariant origin in that parameter. The implementation recovers the
outer access only from the returned object. Returning a different storage's
module fails. This parameter is visible to users who inspect the inferred
closure type. It never accumulates in the loop.

## Vary the signature within the same loop

The [mixed caller](lab/examples/signatures.rs) chooses a direct sum,
a scoped floating negation or a void sink. The module type remains
identical on all paths. The body carries S, the current signature.
C still means the actual parent. Neither accumulates across the loop.
The typed sum takes exactly two arguments. No placeholder condition
is needed. Reusing the real LLVMKit `FunctionSignature::Ret` makes
the following helper work for both non-void paths.

```rust
fn return_value<'v, C, S: FunctionSignature>(
    b: Block<'v, C, S>, v: Value<'v, S::Ret>
) -> C where S::Ret: Shape {
    b.ret(v)
}
```

This is how much machinery a helper generic over **both** signature
and destination sees. A helper doing ordinary math can simply take
`&mut Block<'v, C, S>` with no bounds on C or S. A helper for a known
signature can write that signature in place of S. The example's
`Shape` bound covers its numeric results. The final API needs the
actual admitted return family including aggregates. The lab's default
signature is only shorthand for earlier fixed fixtures. Never guess a
user function's signature. Matching on a runtime enum selects code
with a known Rust type. A wholly unknown imported signature still
needs checked admission.

### Remove a redundant decision inside the writer

The initial mixed prototype reproduced the type spelling in every
return. It also allowed an internal signature registration to supply
a separate argument and result spelling. The current version projects
the header from `FunctionSignature::Params` and `FunctionSignature::Ret`.
The only stored payload of a non-void return is the operand. Printing
uses the function's existing header type. In this model `ret` sets one
slot and returns the parent. There is no type formatting or allocation
in the terminal operation. This does not discharge use registration
or the production publisher.

## One terminator spelling

```rust
fn end<C>(mut b: Block<'_, C>, n: i64) -> C {
    let (x, y, _) = b.params();
    let sum = b.int_add(x, y);
    let adjusted = b.with(|w| adjust(w, sum, n));
    b.ret(adjusted)
}
```

| Input to the helper | What C actually contains |
| --- | --- |
| Sole entry | Module builder ready for another definition |
| First arm of the sequential conditional trial | The other open block |
| Last arm | The module builder |
| Block from the dynamic collection | The closed block with read access |

The caller writes `let right = end(left, 2);` and `end(right, 3)`.
This fixed split deliberately fixes the order. Its internal block type
nests once and grows with static nesting depth. A poor general interface
for large graphs. Prefer two independently selectable body loans for
ordinary free-order CFGs. The dynamic collection illustrates local
closure only. Its separate fixture bodies do not establish global
completion or arbitrary dominance.

Alternatives considered include a `Terminates::Output` association,
explicit `ret_to_module` versus `ret_block`, and unit returns everywhere.
An associated type makes generic return bounds more involved. Separate
spellings make a caller choose which enclosing state is valid. Always
returning unit loses the sole writer's proof. Prefer a single consuming
`ret` with the actual next object inferred. Helpers doing arithmetic can
borrow the receiver and leave the final line to the caller. Use an
associated return only for a backend-independent trait with genuinely
different implementors.

## Identity choices

* The explicit guard in this lab uses the previous guard experiment's
  dependency. The macro creates a fresh identity at the declaration
  site. Its dependency uses unsafe internally. This is a research
  comparison, with no new production dependency proposed. The guards
  for both arms are real friction. A macro per emitted instruction is
  unnecessary.
* A higher-ranked callback has generativity without a caller macro.
  The current lab shares the guard-based opening internally. A binder
  can also construct its own private lifetime as in the previous
  [scoped model](../validity/construction/sum.rs).
* Rerun `python3 check.py 1.96.0` and `python3 check.py stable` under
  [context-probe](../experiments/context-probe/README.md) at `038fed9e`.
  A borrowed unique context works without a macro. Reusing a name requires
  an exclusive claim, taken once per active context. Worker-local evidence
  cannot leave its worker. Both unrestricted roots and allowing transport
  of that evidence accepted a foreign operand in the weakened controls.
  That cost is justified only when the application already owns such a
  context. A freely repeatable context constructor would defeat it.
* Returning the same mutable loan from the prior experiment allowed
  accidental identity reuse. A function-local integer counter stored
  in a value cannot express static inequality. Dynamic admission at a
  mixed store remains honest. Do not put this check in every operation.

## Scope

From this directory run `python3 run.py 1.96.0` and `python3 run.py stable`
against source `038fed9e`. The lab compiles as a separate Cargo workspace.
The example runs as a different crate. The driver compiles each negative
control separately against its actual rlib, then uses the existing
LLVMKit reader to parse and verify the emitted fixture. Run
`cargo +1.96.0 run --locked --manifest-path lab/Cargo.toml --example completion -- 64`
to see a larger generated example. External parsing here is an oracle.

Signature, labels, function names and parameter roles in this experiment
are fixture data. The split's condition belongs to the function, and
arguments are projected afresh at each arm. Body selection uses private
function pointers to actual disjoint fields. The text rows, raw operand
issuer and formatting are a trace model. They do not close D13, D5 or
publication safety. The first operand adapter used open `Into` as a control. The
[arithmetic trial](arithmetic.md) replaced this with a sealed relation.
The module entry check only recovers a store after access has been lost.
Calling `ret` directly gives the module back without invoking it. An
abandoned builder leaves its prefix visible and blocks re-entry as a
completed graph.
