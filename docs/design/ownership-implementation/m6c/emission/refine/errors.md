# A real error inside a scoped callback

[Caller](examples/errors.rs) · [Controls](controls/scope.rs) ·
[One-name alternative](controls/family.rs)

```rust
type Pair = fn(i64, i64) -> i64;
fn scoped(f: FunctionBuilder<'_, Pair>, bits: u32)
    -> Result<ModuleBuilder<'_>, WidthError>
{
    f.try_with_entry(|mut b| {
        let (x, y) = b.params();
        let sum = b.int_add(x, y);
        let a = b.zext_to(sum, bits)?;
        let other = b.zext_to(y, bits)?;
        let (mut e, l, r) = b.match_width(a, other)?;
        let v = e.int_add(l, r);
        let result = e.low_word(v);
        Ok(b.ret(result))
    })
}
```

The exclusive caller uses the same statements after `let mut b =
f.entry(cx)`. The closure form needs a place for a genuine error.
Using `?` inside the original `with_entry` fails with E0277. Forcing
every direct caller to wrap an infallible computation in `Ok` adds
noise and creates an unconstrained error type. In the alternative trial
a single function takes an associated output family indexed by the
fresh lifetime. Specifying the family explicitly works. Both plain
and checked closures fail to infer it with E0283. This is a limitation
of that encoding.

Offer `try_with_entry` on the function builder. Implement `with_entry`
as its infallible specialization. Keep one set of instructions. The
outer function's declared return type infers the error in this example.
rust-analyzer still shows the higher-ranked signature when inspecting
the method itself. It displays the recovered builder as
`FunctionBuilder<'_, fn(i64, i64) -> i64>`. Returning someone else's
parent fails. An error also cannot smuggle the local point out.

## Early rejection is different from interrupted publication

Run `python3 check.py 1.96.0` or `python3 check.py stable`. A successful
extension to i129 and a failed extension to i17 both exercise ordinary
and scoped callers. In the latter, the initial add stays committed,
the failed cast emits nothing and the storage refuses to expose a
complete module. The application explicitly chooses to continue the
same open body and emit a multiply. The LLVM oracle sees the prefix and
the chosen replacement, with no invented terminator or failed cast.

`Storage::resume::<Pair>()` is a recovery control in a grammar with
one possible open body. It checks the registered Rust signature via
`TypeId`, rejects a wrong signature or closed body, and starts a **new**
visit. This is separate from instruction helpers. It is not a proposed
general lookup protocol. A production recovery by stored declaration
must preserve the exact symbol and owner. Reusing a stale operand
across recovery fails with E0499. None of this permits continuing
after a fault in the middle of publication. The earlier interruption
barrier still applies there.
