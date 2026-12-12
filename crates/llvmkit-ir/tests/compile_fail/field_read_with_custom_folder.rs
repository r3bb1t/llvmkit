//! llvmkit-specific compile-fail (D10): a typed derived getter is available only
//! through llvmkit's own folders (`TrustedFolder`), whose struct folding is
//! type-correct by construction. A folder of the user's own could hand back a
//! value of another type, so `point.x(&b)` on its builder fails on
//! `TrustedFolder`'s own message; the checked `try_x` consults it and checks
//! its answer (`custom_folder_struct_reads.rs`). Upstream's
//! `IRBuilderBase::CreateExtractValue` takes any `IRBuilderFolder` and checks
//! nothing.

use llvmkit_ir::{IrBuilder, IrBuilderFolder, IrError, IrStruct, Linkage, ModuleBrand, module_new};

#[derive(IrStruct)]
struct Point {
    x: i32,
    y: i32,
}

struct MyFolder;

impl<'ctx, B: ModuleBrand + 'ctx> IrBuilderFolder<'ctx, B> for MyFolder {}

fn main() -> Result<(), IrError> {
    let mut module = module_new!("m")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (Point,), _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, MyFolder).position_at_end(entry)?;
    let (point,) = m.resolve(f)?.params();
    let _ = point.x(&b);
    Ok(())
}
