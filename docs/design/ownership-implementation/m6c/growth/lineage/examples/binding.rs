//! A graph-local closure bit cannot make cloned variable bindings current.
#![forbid(unsafe_code)]
use llvmkit_ir::{IrResult, Linkage, Module, SsaBuilder, SsaState};

fn main() -> IrResult<()> {
    let fork = std::env::args().nth(1).as_deref() == Some("fork");
    let mut module = Module::dynamic("binding")?;
    {
        let mut key = module.layout_token();
        let m = key.module();
        let id = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("main", Linkage::External)?;
        let f = m.resolve(id)?.as_function();
        let mut state = SsaState::for_function(m, f)?;
        let mut b = SsaBuilder::for_function(&mut key, f, &mut state)?;
        let entry = b.create_block("entry")?;
        let x = b.declare_int_var::<i32, _>("price");
        b.switch_to_block(entry)?;
        b.def_int_var(x, 42i32)?;
        let mut earlier = b.state().clone();
        let before = m.to_string();
        b.def_int_var(x, 43i32)?;
        assert_eq!(before, m.to_string());
        drop(b);
        let selected = if fork { &mut earlier } else { &mut state };
        let mut writer = SsaBuilder::for_function(&mut key, f, selected)?;
        writer.switch_to_block(entry)?;
        let current = writer.use_int_var(x)?.id();
        writer.ret(current)?;
        writer.finish()?;
    }
    println!("{}", module.verify()?);
    Ok(())
}
