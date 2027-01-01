# Consumer API investigation

Independent research on [3f43565b](https://github.com/r3bb1t/llvmkit/tree/3f43565b).
The [consolidated specification](../architecture.md) remains in force.
Only this isolated study changes. No production or M7 work.

## Replay

From this directory use Rust 1.96.0 with rust-analyzer, rust-src and rustfmt,
Python 3.12 and LLVM 22.1.4. Keep the Cargo registry available. Use an
executable temporary directory and a fresh Cargo target outside this tree.
Do not disable assertions. Set LLVM_AS, LLVM_OPT, LLVM_LLI and LLVM_USELISTORDER
if tools do not have the `-22` suffix. The execution oracle uses little-endian
x86-64 Linux. See [provenance](UPSTREAM.md).

```sh
export RUSTUP_TOOLCHAIN=1.96.0 PYTHONDONTWRITEBYTECODE=1
python3 production_lsp.py
python3 oracle.py
```

## Checkpoints

* [Workspace navigation](evidence/production.txt) uses the existing M6C
  JSON-RPC driver. rust-analyzer reported watcher and cyclic dev-dependency
  warnings. Counts include tests and are navigation observations only.
  Field projection exposes owner, mode, capability and result projection.
  `typed_load` takes three type arguments and `zext` four, even though
  inference can supply some of them. A spelling change cannot remove
  a mathematical distinction enforced by trait selection.
* [LLVM controls](oracle.py) passed. Distinct unnamed definitions can be
  emitted immediately. Even a statically legal exact name can collide with
  another definition or a data symbol. A declaration followed by a definition
  needs one shared object. Printing both at the same name fails. An alias
  byte store changed the following i32 read from 0 to 7, raw and optimized.
  Its typed access interpretation survived. Its memory contents did not.
