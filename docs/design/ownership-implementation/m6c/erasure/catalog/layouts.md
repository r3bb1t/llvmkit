# How much code should the operation list generate?

[Catalog](README.md) · [Fixture generator](variants.py) · [Experimental build script](build_variant.rs)

```sh
python3 variants.py faults
python3 variants.py editor
python3 variants.py timings
```

Rust 1.96.0, rust-analyzer ac68faa, Linux x86-64, four CPU quota. All
variants start from the same operations, implement the same twenty regular
methods and run the same [external caller](examples/client.rs) before
fault injection or inspection. All share the seven private operator forms,
the observer, both validators and five handwritten property-bearing methods.
Only the opcode wiring and ordinary method definitions vary.

| Input seen by Rust | Opcode wiring | Public methods | Go to definition on int_add |
|---|---|---|---|
| Plain | Explicit types, impls, match arms | Handwritten | ir_builder.rs method |
| Hybrid | Private macro_rules inventory | Handwritten | ir_builder.rs method |
| Macro | Same inventory | macro_rules expansion | instruction.rs row **and** ir_builder.rs invocation |
| Generated | build.rs from ops.def | include! in a separate impl | target/debug/build/…/out/methods.rs |

The plain case materializes repetitive items once while preparing each
fixture, before timing. This approximates a handwritten source layout,
without claiming to measure maintenance effort. The macro fixture maps
each family to its bound and return in a small selector macro. The build
script reads rows expanded to include the bound and return. Fixture setup
derives these from the same family lines. No source scanning, downloaded
tables or Python would be needed for the recommended production hybrid.

## Consumer and maintainer evidence

The same LSP client opened each downstream example with Cargo build scripts
enabled. All twenty methods completed, internal emit was absent, each found
two external int_add references, and all reported zero client error
diagnostics. Hover rendered the same documented Integer bound and inferred
Operand<'_, i32> for sum and Operand<'_, bool> for test. This measures
one editor configuration. In the generated case the build script had run.

Mixing i32 and f32 produced E0308 on line 15, using two floats with int_add
produced E0277 naming Integer on line 15, and supplying Exact for Wrap
produced E0308 on line 23. The primary span was always in client.rs.
For the two regular-method failures the secondary spans pointed to real
methods in plain and hybrid, macro sites in two files for macro, and
methods.rs under OUT_DIR for generated.

Now change just the family assignment for Sub from Wrapping to Floating,
including its derived bound. **Plain and hybrid reject the library** at
the handwritten wrapper (E0277). Macro and generated build successfully,
silently changing which callers compile. Adding an independent int_sub(i32,
i32) client rejects both. An independent client per operation can also
protect generated surfaces. Handwritten methods provide this check at the
point where the public promise is made, plus a stable source destination.
None of the four can infer the intent behind two type-compatible opcodes.

## Compilation evidence

Five rotating rounds, fresh target per crate and round. Median and
[min,max] wall milliseconds for cargo +1.96.0 check --locked --example
client, immediate no-op, then an edit from Sub Wrapping to Sub Simple
(a compilable change to the private flag and hook policy). No incremental
setting was disabled. Times include Cargo startup, build-script compilation
and execution where relevant. Source preparation is outside the clock.

| Layout | Fresh target | Unchanged | Rule edit |
|---|---:|---:|---:|
| Plain | 531 [372,791] | 41 [36,49] | 211 [169,364] |
| Hybrid | 424 [339,881] | 45 [40,76] | 252 [170,446] |
| Macro | 395 [284,462] | 38 [28,44] | 269 [197,593] |
| Generated | 1139 [916,1795] | 47 [31,66] | 606 [583,864] |

An earlier run overlapped editor work. Its fresh/edit medians were
632/265, 422/193, 427/321 and 1856/725 ms respectively. Differences
among the first three are too noisy to rank. The extra standalone build
script has a visible cost here. LLVMKit already compiles an intrinsic build
script, so this cannot estimate the marginal cost of extending it. This
tiny fixture measures neither monomorphization across the full crate nor
release code generation. Recheck real edit fan-out before expanding scope.

**Recommendation.** Use the hybrid for repetitive private wiring. Keep
public methods as ordinary Rust signatures and small typed delegations.
Do not add a build-time compiler for twenty regular operations. A checked-in
expansion with a freshness check could preserve navigation if future volume
warrants generation. That variant was not measured.
