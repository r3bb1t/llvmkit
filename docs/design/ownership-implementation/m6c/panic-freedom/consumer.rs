//! Both public lookup surfaces and both production builder loan forms.
#![forbid(unsafe_code)]
use llvmkit_ir::{IrError, IrResult, Linkage, Module};

fn main() -> IrResult<()> {
    let foreign = Module::dynamic("other")?;
    let mut module = Module::dynamic("cost")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let id = layout
        .globals()
        .add_typed_function_of::<fn(i32) -> i32, _>("main", Linkage::External)?;
    let f = ir.resolve(id)?;
    let (n,) = f.params();
    let key = n.id();
    assert!(matches!(foreign.resolve(key), Err(IrError::ForeignValueId)));
    assert!(matches!(
        foreign.as_view().resolve(key),
        Err(IrError::ForeignValueId)
    ));
    assert!(foreign.try_view(key).is_none());
    assert!(foreign.as_view().try_view(key).is_none());
    let entry = f.append_basic_block(&mut layout, "entry")?;
    let mut block = f.builder(&mut layout).try_position_at_end(entry)?;
    let k = block.int_add(40_i32, 2_i32, "folded")?;
    let cost = block.int_add(n, k, "cost")?;
    let total = block.int_add(cost, cost, "total")?;
    let extra = block.with_position(|emit| {
        let schema = emit.admit_alloca::<i32>()?;
        let location = emit.alloca(schema)?;
        emit.store(1_i32, location)?;
        for _ in 0..3 {
            let previous = emit.load(location)?;
            let next = emit.int_add(previous, 4_i32)?;
            emit.store(next, location)?;
        }
        Ok(emit.load(location)?.id())
    })?;
    let amount = block.int_add(total, ir.resolve(extra)?.erase_nominal(), "amount")?;
    block.ret(amount)?;
    assert!(module.resolve(key).is_ok());
    assert!(module.as_view().resolve(key).is_ok());
    let text = module.verify()?.to_string();
    assert!(!text.contains("folded"));
    assert!(text.contains("add i32 %cost, %cost"));
    assert_eq!(text.matches("load i32").count(), 4);
    assert_eq!(text.matches("store i32").count(), 4);
    print!("{text}");
    Ok(())
}
