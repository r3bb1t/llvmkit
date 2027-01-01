//! Compare a pre-seal snapshot, a fresh ordinary branch and a switch case.
//! Deliberately uses raw production builders outside the restricted facade.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    IntPredicate, IrBuilder, IrError, IrResult, Linkage, Module, SsaBuilder, SsaState,
};

fn main() -> IrResult<()> {
    let kind = std::env::args().nth(1).unwrap();
    let protected = std::env::args().nth(2).as_deref() == Some("graph");
    let mut module = Module::dynamic("authority")?;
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
        let x = b.declare_int_var::<i32, _>("price");
        b.switch_to_block(entry)?;
        b.def_int_var(x, 42i32)?;
        let first = b
            .ins()?
            .int_cmp::<i32, _, _, _>(IntPredicate::Eq, argc, 1i32, "first")?;
        b.cond_br(first, join, other)?;
        b.switch_to_block(join)?;
        let p = b.use_int_var(x)?.id();
        b.ret(p)?;
        let mut old = b.state().clone();
        b.seal_block(join)?;
        assert!(matches!(m.resolve(p), Err(IrError::ErasedValueId)));
        drop(b);
        let before;
        let edge = match kind.as_str() {
            "stale" => {
                let mut stale = SsaBuilder::for_function(&mut key, f, &mut old)?;
                stale.switch_to_block(other)?;
                stale.def_int_var(x, 43i32)?;
                before = m.to_string();
                stale.br(join)
            }
            "plain" => {
                let out = IrBuilder::new_for::<i32>(&mut key).position_at_end_dyn(other.id())?;
                before = m.to_string();
                out.br(join.id()).map(|_| ())
            }
            "case" => {
                let fallback = m.resolve(id)?.append_basic_block(&mut key, "fallback")?;
                let label = fallback.id();
                IrBuilder::at_end(&mut key, fallback)?.ret(43i32)?;
                let out = IrBuilder::new_for::<i32>(&mut key).position_at_end_dyn(other.id())?;
                let (_, open) = out.switch::<i32, _, _, _>(argc, label, "")?;
                before = m.to_string();
                open.add_case(2i32, join.id()).map(|s| {
                    s.finish();
                })
            }
            _ => panic!("test driver supplies the mode"),
        };
        if protected {
            assert!(matches!(edge, Err(IrError::SsaBranchToSealedBlock { .. })));
            assert_eq!(before, m.to_string());
            if kind != "case" {
                // Explicit alternative supplied by the caller after rejection.
                let mut current = SsaBuilder::for_function(&mut key, f, &mut state)?;
                current.switch_to_block(other)?;
                current.ret(43i32)?;
                current.finish()?;
            }
        } else {
            edge?;
            assert_ne!(before, m.to_string());
        }
    }
    // Raw module verification, intentionally independent of SSA completion.
    println!("{}", module.verify()?);
    Ok(())
}
