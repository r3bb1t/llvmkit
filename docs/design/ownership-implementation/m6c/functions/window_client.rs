//! Compiled only against the private copy.
#![forbid(unsafe_code)]
use llvmkit_ir::{IrResult, Linkage, Module, ir_builder::window::pair};
fn main() -> IrResult<()> {
    let mut module = Module::dynamic("frontend")?;
    let mut key = module.layout_token();
    let m = key.module();
    let a = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("main", Linkage::External)?;
    let b = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("stage1", Linkage::External)?;
    let first = m.resolve(a)?.append_basic_block(&mut key, "entry")?.id();
    let second = m.resolve(b)?.append_basic_block(&mut key, "entry")?.id();
    let before = m.to_string();
    for invalid in [(a, first), (a, second), (b, first)] {
        assert!(pair(&mut key, (a, first), invalid, |_, _, _| Ok(())).is_err());
    }
    pair(&mut key, (a, first), (b, second), |_, x, y| {
        std::mem::forget((x, y));
        Ok(())
    })?;
    assert_eq!(before, m.to_string());
    eprintln!("BEGIN");
    pair(&mut key, (a, first), (b, second), |p, mut x, mut y| {
        let mut u = x.argument();
        let mut v = y.argument();
        for _ in 0..32 {
            u = x.add(p, u, 1)?;
            v = y.add(p, v, 2)?;
        }
        let answer = x.call(p, &y, u)?;
        x.ret(p, answer)?;
        y.ret(p, v)
    })?;
    eprintln!("END");
    let complete = m.to_string();
    assert!(pair(&mut key, (a, first), (b, second), |_, _, _| Ok(())).is_err());
    assert_eq!(complete, m.to_string());
    module.verify_borrowed()?;
    println!("{module}");
    Ok(())
}
