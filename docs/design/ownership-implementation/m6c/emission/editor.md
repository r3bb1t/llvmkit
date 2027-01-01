# What the caller sees

Run `python3 editor.py` with rust-analyzer 1.96.0 and the matching
Rust sources installed. The client opens the separate lab Cargo
workspace, waits for indexing, opens each caller, then issues actual
`textDocument/hover` and `textDocument/completion` requests. Full
responses for each hover and method labels for each completion are
printed. It asserts presence and exclusion on selected receivers.
This samples editor behavior, which is version sensitive. File
watcher warnings appeared on the cloud host. LSP requests completed.

## Inference

Selected inferred types in this trial, with layout details omitted.

| Caller and expression | Rust-analyzer hover |
| --- | --- |
| completion · loop output | `ModuleBuilder<'_>` |
| completion · first arm of sequential split | `Block<'_, Block<'_, ModuleBuilder<'_>>>` |
| completion · second arm | `Block<'_, ModuleBuilder<'_>>` |
| application · scoped entry | `Block<'_, ModuleBuilder<'_, Origin<'_>>>` |
| application · backend-independent evaluate and subsequent add | `Value<'_, i64>` |
| arithmetic · `int_add(4, x)` with i64 x | `Value<'_, i64>` |
| arithmetic · `int_add(4, 5)` without expected type | `Value<'_, i32>` |
| arithmetic · extension | `Value<'_, Width<137>>` |
| arithmetic · generic vector minimum | `Value<'_, Vector<i64, ScalableLen<4>>>` |
| memory · projected field and explicit access | `Address<'_, i64>` and `Address<'_, i64, Interpreted>` |
| memory · load, increment, readmitted ID | `Value<'_, i64>` |
| width · independent and checked | `Value<'_, Runtime>` and `Value<'_, ExactWidth<'_>>` |
| flow · target | `Callee<'_, fn(i64, i64) -> i64>` |

Source forms are in the [arithmetic](lab/examples/arithmetic.rs) and
[application](lab/examples/application.rs) examples. Rust infers a
literal's type from either operand or an expected result. Keep suffixes
when the width matters, especially in standalone constant expressions.
An already typed i32 never widens itself to i64. The i32 example observes
fixture serialization to check inference. Its lack of folding is a lab
limitation.

## Lookup

The relevant part of the addition hover is readable.

```rust
impl<'id, C, Sig> Block<'id, C, Sig>
pub fn int_add<T>(&mut self, x: impl Operand<'id, T>, y: impl Operand<'id, T>) -> Value<'id, T>
where T: Arithmetic
```

The hover also resolves T to i64 at the probe. The receiver offers
`int_add`, `int_add_named`, `int_add_with`, memory operations and
`ret`. No special extension trait import was necessary beyond the
example's normal imports. The closed block offers no writing methods.
The flow entry offers `switch` and `cond_br`, its arm offers `br`, and the
join offers `parameter`. That distinction comes from receiver types.
Completion cannot predict operand legality before an operand is
supplied. It also gives no assurance about the ranking of an eventual
full instruction inventory.

For a [mixed-signature caller](lab/examples/signatures.rs) the entry
hover includes `Block<'_, ModuleBuilder<'_>, fn(i64, i64) -> i64>`.
The returned values hover as `Value<'_, i64>` or `Value<'_, f64>`.
Completion offers only `ret_void` on the void sink and only `ret`
on the FP body. The return hover uses the actual signature projection
`pub fn ret(self, value: Value<'id, S::Ret>) -> C`. Generic
helpers can propagate C. The switch hover includes `Closed<'a, 'm, Start>`
and `Result<..., (Self, DuplicateCase)>`. The nested arm type and the
scope origin also show through. Prefer independent visits for general
control flow. Check cases before consuming the block when the table is
dynamic. This leaves a shorter steady-state switch signature. Keep
scope provenance in the inferred parent even when hidden in prose.

## Diagnostics from rustc

Compare the arithmetic controls at `2301ca76` and `1bb2bb07` with
`python3 run.py 1.96.0`. Run `python3 run.py stable` for a second compiler.
The runner requires the expected diagnostic code and a relevant substring.

| Misuse | Result |
| --- | --- |
| i32 operand in i64 addition | E0277 changed from a missing `Operand<'_, i64>` implementation to “expected an operand of shape `i64`, found `i32`” |
| ID as a local operand | E0277 “expected an operand of shape `i64`, found `Id<i64>`” |
| Wrong mask | E0277 includes “expected i1 or the matching vector mask”. The inferred target still printed as `_` here. |
| Use after ret or musttail return | E0382 use of moved value |
| Two different guards | E0716 temporary value dropped while borrowed, often at the guard macro |
| Save checked width from callback | E0521 borrowed data escapes outside of closure |
| Static zext in the wrong direction | E0080 during compilation of an instantiated call |

`#[diagnostic::on_unimplemented]` on the small public relations helps
with shape errors. It cannot rewrite a lifetime error. Document E0716
near the root constructors with a direct remedy. Retain a typed ID,
then admit it at its actual next use site. A different function's
local result has no such admission. Name the operation and source
role in dynamic errors.

## Application and failure

The application owns its program. Its generic `step` edits ordinary
state through methods. `Program::evaluate` uses that helper over wrapping
native arithmetic and the exact same block type used by direct code.
Only the backend adapter names the block's lifetime. Timeless state
belongs in the program or in the [saved ID example](lab/examples/memory.rs).
The native assertion tests its calculation. The independent reader
checks emitted structure. There is no machine execution comparison here.

The application injects a panic **after** an add. Its panic hook is
expected to print. The caller catches it, observes the retained prefix
and cannot recover a completed module. The completion example forgets a
wrapper with a real destructor. The flow example returns from a callback
with a block still open. Neither publishes a complete graph. None
of these tests proves safe interruption inside a multi-record write.
