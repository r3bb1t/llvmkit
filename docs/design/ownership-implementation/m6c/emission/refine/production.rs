//! Real public API on the production dependency, no refine types.
#![forbid(unsafe_code)]
use llvmkit_ir::{IrResult, Linkage, Module};
#[derive(llvmkit_ir::IrStruct)]
pub struct Header {
    pub count: i32,
    pub offset: i64,
}
#[derive(llvmkit_ir::IrStruct)]
#[llvmkit(name = "Header")]
pub struct Other {
    pub count: i64,
    pub offset: i64,
}

type Sig = fn(i64) -> i64;
fn main() -> IrResult<()> {
    let mut module = Module::dynamic("refine")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let id = key
        .globals()
        .add_typed_function_of::<Sig, _>("measure", Linkage::External)?;
    for name in ["measure", "bad\0name", "llvm.bogus"] {
        let duplicate = key
            .globals()
            .add_typed_function_of::<Sig, _>(name, Linkage::External);
        assert!(duplicate.is_err(), "{name:?}");
    }
    let function = ir.resolve(id)?;
    let (x,) = function.params();
    let entry = function.append_basic_block(&mut key, "entry")?;
    let mut block = function.builder(&mut key).try_position_at_end(entry)?;
    block.with_position(|e|{
        e.admit_alloca::<Header>()?;
        assert!(matches!(e.admit_alloca::<Other>(),Err(llvmkit_ir::IrError::StructBodyMismatch{name}) if name=="Header"));
        e.admit_alloca::<Header>()?;
        Ok(())
    })?;
    let folded = block.int_add(40i64, 2i64, "sum")?;
    assert!(block.int_add(x, 1i64, "bad\0name").is_err());
    let a = block.int_add(x, folded, "sum")?;
    let b = block.int_add(a, 4i64, "sum")?;
    block.ret(b)?;
    let text = module.verify()?.to_string();
    assert_eq!(text.matches(" = add ").count(), 2, "{text}");
    assert!(text.contains("%sum = add i64 %0, 42"), "{text}");
    assert!(text.contains("%sum1 = add i64 %sum, 4"), "{text}");
    assert!(text.contains("ret i64 %sum1"), "{text}");
    print!("{text}");
    Ok(())
}
