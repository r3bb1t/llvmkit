//! Standalone comparison against llvmkit at 7463c50b, outside the workspace.
//! This is an observation of current behavior, not a normative test.
#![forbid(unsafe_code)]
use llvmkit_ir::{Dyn, IrBuilder, IrError, Linkage, Module, NoFolder, UdivFlags};
fn main() -> Result<(), IrError> {
    let mut module = Module::dynamic("fold")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ty = m.i32_type();
    let sig = m.function_type_no_parameters(ty)?;
    for (name, fold, d) in [
        ("fold_zero", true, 0),
        ("emit_zero", false, 0),
        ("fold_exact", true, 2),
        ("emit_exact", false, 2),
    ] {
        let f = key
            .globals()
            .add_function_dyn(name, sig, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let flags = if d == 0 {
            UdivFlags::new()
        } else {
            UdivFlags::new().exact()
        };
        macro_rules! emit {
            ($builder:expr) => {{
                let b = $builder.try_position_at_end(entry)?;
                let q = b.int_udiv_with_flags(7_i32, d, flags, "q")?;
                b.ret(q)?;
            }};
        }
        if fold {
            emit!(IrBuilder::new_for::<Dyn>(&mut key));
        } else {
            emit!(IrBuilder::with_folder(&mut key, NoFolder));
        }
    }
    let verified = module.verify()?;
    println!("{verified}");
    Ok(())
}
