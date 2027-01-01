//! Real LLVMKit consumers. See ../UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{IrBuilder, IrResult, Linkage, Module, NoFolder};

fn main() -> IrResult<()> {
    let mut module = Module::dynamic("dispatch")?;
    {
        let mut key = module.layout_token();
        let m = key.module();
        let fun = key
            .globals()
            .add_typed_function::<i32, (i32, i32), _>("common_sub_operand", Linkage::External)?;
        let f = m.resolve(fun)?;
        let (x, y) = f.params();
        let entry = f.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::at_end(&mut key, entry)?;
        let diff = b.int_sub(x, y, "Z")?;
        let sum = b.int_add(diff, y, "Q")?;
        b.ret(sum)?;
    }
    {
        let mut key = module.layout_token();
        let m = key.module();
        let fun = key
            .globals()
            .add_typed_function::<i32, (), _>("named", Linkage::External)?;
        let entry = m.resolve(fun)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::with_folder(&mut key, NoFolder).try_position_at_end(entry)?;
        let sum = b.int_add::<i32, _, _, _>(1i32, 2i32, "add")?;
        assert_eq!(b.resolve(sum)?.name().as_deref(), Some("add"));
        b.ret(sum)?;
    }
    println!("{}", module.verify()?);
    Ok(())
}
