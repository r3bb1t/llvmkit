//! An explicit block parameter retains the object even for identical inputs.
#![forbid(unsafe_code)]
use llvmkit_ir::{IntPredicate, IrBuilder, IrResult, Linkage, Module};

fn main() -> IrResult<()> {
    let mut module = Module::dynamic("explicit")?;
    let price_id = {
        let mut key = module.layout_token();
        let m = key.module();
        let f = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("main", Linkage::External)?;
        let function = m.resolve(f)?;
        let (argc,) = function.params();
        let entry = function.append_basic_block(&mut key, "entry")?;
        let (bill, (price,)) = IrBuilder::new_for::<i32>(&mut key)
            .append_block_typed::<(i32,), _, _>(function.as_function(), "bill")?;
        let original = price.id();
        let b = IrBuilder::at_end(&mut key, entry)?;
        let cond = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, argc, 1i32, "test")?;
        b.cond_br_call(cond, bill.call((42i32,)), bill.call((42i32,)))?;
        assert_eq!(m.resolve(original)?.id(), original);
        IrBuilder::at_end(&mut key, bill)?.ret(price)?;
        original
    };
    module.verify_borrowed()?;
    assert_eq!(module.resolve(price_id)?.id(), price_id);
    println!("{module}");
    Ok(())
}
