//! llvmkit-specific Pass-API-v2 honesty lock (no upstream analog): a function
//! rung cannot reach the module's **declaration** surface, so "declared
//! body-patching, then mutated the module" has no spelling.
//!
//! The thesis is a boundary, not a ban on module access. Type and constant
//! construction is preservation-*neutral* — interning a type touches the
//! context's type table, never a function or a global — so it stays reachable at
//! every rung through the read-only `FnPatch::module` view (exercised by
//! `pass_context::tests::patchbody_reaches_types_through_module_view`).
//! *Declarations* (`add_global`, `add_function_dyn`, `set_struct_body`) are
//! module-structural: a `PatchBody` pass's `done()` floor claims that everything
//! outside this function's body is preserved, and a fresh global falsifies that
//! claim while the report keeps making it.
//!
//! A module rewrite borrows `ModuleEditor::globals`. The function
//! mutator has no such permission.

use llvmkit_ir::{FnCx, FnReport, FunctionPass, IrResult, ModuleBrand, PatchBody};

struct DeclareGlobalFromPatchBody;

impl<B: ModuleBrand> FunctionPass<B> for DeclareGlobalFromPatchBody {
    type Access = PatchBody;
    type Requires = ();
    const NAME: &'static str = "declare-global-from-patch-body";

    fn run<'m, 'ctx>(&mut self, cx: FnCx<'m, '_, 'ctx, B, PatchBody, ()>) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut patch = cx.mutate();
        // The neutral half compiles: a type comes off the read-only view.
        let i32_ty = patch.module().i32_type();
        patch.globals().add_global("g", i32_ty.const_zero())?;
        Ok(patch.done())
    }
}

fn main() {}
