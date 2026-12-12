use core::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::{
    Analyses, DynBrand, FunctionPhases, IrBuilder, IrError, IrResult, Linkage, Module, ModuleId,
    RecoveredModule, VerifiedRead, iterative_patch, run_function_pass_recover,
};

thread_local! {
    static INTERRUPT_MODULE: Cell<Option<ModuleId>> = const { Cell::new(None) };
}

pub(super) fn interrupt_publication(id: ModuleId) {
    INTERRUPT_MODULE.with(|armed| {
        if armed.get() == Some(id) {
            armed.set(None);
            panic!("test interrupted checked instruction publication");
        }
    });
}

/// llvmkit-specific recovery after an actual partial checked insertion.
/// The corresponding insertion hook is
/// `llvm/include/llvm/IR/IRBuilder.h::IRBuilderBase::Insert`.
#[test]
fn recovering_pass_cannot_verify_an_interrupted_publication() -> IrResult<()> {
    let mut module = Module::dynamic("interrupted-pass");
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = ir.add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let view = ir.view(function);
    let (param,) = view.params();
    let input = param.id();
    let entry = view.append_basic_block(ir, "entry");
    IrBuilder::at_end(&mut layout, entry)?.ret(param)?;
    let module = module.verify()?;
    let id = module.id();
    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, crate::PatchBody>| {
            INTERRUPT_MODULE.with(|armed| armed.set(Some(id)));
            let interrupted = catch_unwind(AssertUnwindSafe(|| {
                phases.edit(|editor| {
                    let entry = editor.function().entry_block().expect("definition");
                    let anchor = entry.placed_instructions().last().expect("return");
                    let builder = editor.builder_before(anchor)?;
                    builder.int_add(input, 1i32, "interrupted")?;
                    Ok(())
                })
            }));
            let hook_ran = INTERRUPT_MODULE.with(|armed| armed.replace(None).is_none());
            assert!(interrupted.is_err() && hook_ran);
            let error = phases
                .read(|_: VerifiedRead<'_, DynBrand>| ())
                .expect_err("the read itself must refuse the interrupted module");
            assert!(matches!(error, IrError::MutationInterrupted));
            Err(error)
        },
    );
    let failure =
        run_function_pass_recover(pass, module, function.as_function(), &mut Analyses::new())
            .expect_err("the interrupted edit cannot publish another verified read");
    assert!(matches!(*failure.cause, IrError::MutationInterrupted));
    let RecoveredModule::Interrupted(module) = failure.module else {
        panic!("interrupted storage must stay restricted");
    };
    assert_eq!(module.id(), id);
    Ok(())
}
