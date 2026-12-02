//! The `llvmkit-tablegen` command-line entry point.
//!
//! Mirrors `llvm/utils/TableGen/Basic/TableGen.cpp`: the generator `llvmkit-ir`'s build
//! script drives, exposed for manual regeneration and for `--check`, which
//! reports a stale generated file without rewriting it.
//!
//! ```text
//! llvmkit-tablegen [--check] <generated-file>
//! llvmkit-tablegen [--check] <llvm-root> <generated-file>
//! ```

fn main() {
    llvmkit_tablegen::table_gen_main();
}
