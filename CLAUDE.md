# CLAUDE.md

Read [AGENTS.md](AGENTS.md) before working in this repository. It defines
the binding type-safety doctrines, code conventions, upstream porting rules,
provenance requirements, and CI commands.

llvmkit is an independent, pure-Rust reimplementation of LLVM with the
long-term goal of a complete replacement. The repository tracks LLVM 22.1.4.
Use `orig_cpp/llvm-project-llvmorg-22.1.4/llvm/` as a read-only semantic reference.
Keep the build and runtime independent of LLVM.

For M6 work read the [D1–D18 specification](docs/design/ownership-implementation/m6c/architecture.md).
D18 is mandatory. Distinguish current APIs from the proposed migration.
Await approval before production changes. M7 remains paused.

## Working in the repository

- Open the [porting skill](.claude/skills/porting-from-orig-cpp/SKILL.md) before
  reading upstream to make a behavioral change. Read the upstream header and
  implementation together. Cite the file and symbol, and preserve the
  assertions of ported tests. Register test provenance in [UPSTREAM.md](UPSTREAM.md).
- Read the current Rust signature before calling it. Start with the
  [handle model](AGENTS.md#the-handle-model--read-this-before-writing-new-api)
  for IDs, borrowing views, capability, and module branding.
- Author new passes with typed handler parameters. Use the
  [pass and analysis guide](docs/pass-authoring.md) for read-only,
  inspect-then-edit, and iterative handlers, textual pipelines, and the
  underlying traits. Use the current registry for the passes a pipeline can
  name.
- Use [the backlog](docs/future-work.md) for unimplemented features and
  [the divergence ledger](docs/divergences.md) for observed differences.
  Recheck dated evidence before making a claim about the current tree.
- Separate a fixture's pipeline output from printer output. Read its upstream
  `RUN` line before using its `CHECK` directives as an oracle. In particular,
  `llvm-as | llvm-dis` can change summary index content through the bitcode
  writer. In textual IR, the printer derives `^N` summary numbers rather
  than storing them as identity.

## Local checks

Use Rust 1.96.0 explicitly. Run targeted checks while editing and use the
[CI workflow](.github/workflows/ci.yml) for the full check matrix.

```sh
cargo +1.96.0 fmt --all -- --check
cargo +1.96.0 check --workspace --bins
cargo +1.96.0 clippy --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo +1.96.0 doc --workspace --no-deps --all-features
```

Compile-fail diagnostics are pinned to this toolchain. Rerun on the pin
before touching a `.stderr` fixture. Add a fixture to its trybuild driver
to make it run. Leave incremental build settings and existing caches alone.

The [documentation index](docs/README.md) lists the current user guides,
test ledgers, and historical design records.
