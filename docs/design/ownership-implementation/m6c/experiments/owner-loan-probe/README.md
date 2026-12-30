# Two live graphs of the same Rust type

[Decision](../../decisions.md#same-brand-writers) ·
[Owned application](src/main.rs) · [Library model](src/lib.rs) ·
[Counterexample](weak.rs) · [Paired caller tests](check.py)

The application can return this data from a factory, store jobs in
the same collection and use separate writers at different times.

```rust
struct Job {
    graph: Graph,
    block: Block,
    saved: HashMap<u32, IntId<i64>>,
}
```

All graphs have the same Rust type. The model issues checked, distinct
owner numbers. The position in the append-only stream is stable. A
plain ID crossing a graph boundary still requires checking. Permanently
typed application data does not carry the writer's lifetime.

## Ordinary and scoped calls

```rust
fn ordinary<'p, 's>(w: &mut Writer<'p, 's>, x: Int<'p, 's, i64>) -> Result<Int<'p, 's, i64>> {
    w.int_add(x, w.parameter())
}

make_guard!(key);
let mut bound = graph.bind(key);
let mut w = bound.writer(&mut block)?;
let arg = w.parameter();
let x = ordinary(&mut w, arg)?;
let y = w.with_position(|here| ordinary(here, x))?;
let id = w.int_add(x, y)?.id();
```

The borrowed graph has one fresh identity `'s` for several successive
writers. A writer borrows the bound graph exclusively for `'p`.
The call to `ordinary` reborrows the writer briefly. The guard comes
from the caller in ordinary code. The optional closure form makes one
internally. The body below uses an ID from the earlier loan.

```rust
let next = job.graph.with_writer(&mut job.block, |w| {
    let x = w.admit(id)?;
    Ok(ordinary(w, x)?.id())
})?;
```

`with_position` here reborrows the **same fixed point**, so a proof
may return to that same writer. `with_writer` opens a **new loan**.
Only the ID can escape that loan in the example. There is no separate
suspend call. The model rechecks portable block ownership on acquiring
a writer and portable value ownership and origin on admission. The add
only reports trace storage failure.

## Additional shape control

[shapes.rs](shapes.rs) reuses the same dependency to isolate a different
question. Can the same typed helper accept both static and dynamically
established relationships? The harness also compiles this program and
its invalid variants. See the [decision](../../decisions.md#exact-operand-relationships).
This model does not combine the proof mechanisms into one writer.

## Results and limitations

Run from this directory. The baseline for comparison is
[72236564](https://github.com/r3bb1t/llvmkit/commit/72236564). Cargo
needs the locked dependency cached or registry access.

```sh
for c in 1.96.0 stable
do
    cargo +"$c" fmt --all -- --check
    cargo +"$c" clippy --locked --all-targets -- -D warnings
    python3 check.py "$c"
done
```

In these runs stable was 1.101.0. Both compilers accepted the ordinary
and scoped paths. The weak version exchanges two writers despite their
exclusive loans and invariant markers. Rust may infer equal lifetimes
for loans from independent graphs. With a fresh guard per binding:

| Attempt | Observed on both toolchains |
| --- | --- |
| Swap writers, replace a writer or mix their operands, including in a nested helper | E0716, pointing at the second guard |
| Keep a position proof across a different block, overlap writers on one graph or bind it twice during use | E0499 |
| Bind two graphs using one guard | E0382 |
| Return an available operand from a fresh scoped writer | Lifetime error |
| Admit a foreign block or value after storage | `Error::Foreign` |
| Admit a sibling's local input | `Error::OtherBlock` |

The harness compiles a corresponding legal caller for each compile
failure. The guards in the positive controls also compile. Rust-analyzer
1.101.0 inferred `Writer<'_, '_>`, `Int<'_, '_, i64>` and the escaping
`IntId<i64>` in the driver. Diagnostics about a temporary at the guard
are a usability cost.

The probe exercises a single function per owner, block parameters and
additions. It does not model deletion, multiple functions, arbitrary
dominance, PHIs, folding or terminations. The graph holds plain
storage and the owner counter requires 64-bit atomics. The
[generativity guard](https://docs.rs/generativity/1.2.1/generativity/struct.Guard.html)
depends on unsafe implementation details outside this safe Rust probe.
No production dependency is proposed. Adversarial changes to the code
that constructs the private fields are outside these caller tests.
The [D13 storage test](../d13-probe/README.md) remains necessary.
