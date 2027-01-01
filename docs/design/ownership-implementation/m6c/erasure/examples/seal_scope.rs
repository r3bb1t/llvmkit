//! LLVMKit-specific state-fork control. See ../UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{IntPredicate, IrError, IrResult, Linkage, Module, SsaBuilder, SsaState};

fn main() -> IrResult<()> {
    let fork = std::env::args().nth(1).as_deref() == Some("fork");
    let mut module = Module::dynamic("scope")?;
    {
        let mut key = module.layout_token();
        let m = key.module();
        let id = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("main", Linkage::External)?;
        let (argc,) = m.resolve(id)?.params();
        let f = m.resolve(id)?.as_function();
        let mut state = SsaState::for_function(m, f)?;
        let mut b = SsaBuilder::for_function(&mut key, f, &mut state)?;
        let entry = b.create_block("entry")?;
        let other = b.create_block("other")?;
        let join = b.create_block("join")?;
        let rate = b.declare_int_var::<i32, _>("rate");
        b.switch_to_block(entry)?;
        b.def_int_var(rate, 42i32)?;
        let first = b
            .ins()?
            .int_cmp::<i32, _, _, _>(IntPredicate::Eq, argc, 1i32, "first")?;
        b.cond_br(first, join, other)?;
        b.switch_to_block(join)?;
        let p = b.use_int_var(rate)?.id();
        b.ret(p)?;
        if fork {
            let mut older = b.state().clone();
            b.seal_block(join)?;
            assert!(m.try_view(p).is_none());
            b.switch_to_block(other)?;
            b.def_int_var(rate, 43i32)?;
            assert!(matches!(
                b.br(join),
                Err(IrError::SsaBranchToSealedBlock { .. })
            ));
            drop(b);
            let mut stale = SsaBuilder::for_function(&mut key, f, &mut older)?;
            stale.switch_to_block(other)?;
            stale.def_int_var(rate, 43i32)?;
            stale.br(join)?;
            assert!(matches!(stale.finish(), Err(IrError::ErasedValueId)));
            let current = SsaBuilder::for_function(&mut key, f, &mut state)?;
            assert!(matches!(
                current.finish(),
                Err(IrError::SsaPredecessorsChanged)
            ));
        } else {
            b.switch_to_block(other)?;
            b.def_int_var(rate, 43i32)?;
            b.br(join)?;
            b.seal_block(join)?;
            assert!(m.try_view(p).is_some());
            b.finish()?;
        }
    }
    println!("{}", module.verify()?);
    Ok(())
}
