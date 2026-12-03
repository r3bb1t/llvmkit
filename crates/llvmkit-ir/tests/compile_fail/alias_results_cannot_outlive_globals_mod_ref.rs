//! llvmkit-specific lifetime check for a function query borrowing a module
//! result. LLVM's outer analysis proxy expresses the dependency at runtime.

use llvmkit_ir::{AAResults, DynBrand, GlobalsModRefRead, IrResult};

fn retain<'function, 'scope>(
    alias: AAResults<'function, DynBrand>,
    globals: &'scope GlobalsModRefRead<'scope, DynBrand>,
) -> IrResult<AAResults<'function, DynBrand>> {
    alias.with_globals_mod_ref(globals)
}

fn main() {}
