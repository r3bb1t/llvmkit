//! A late edge into an already terminated block. Run outside the workspace.
#![forbid(unsafe_code)]
use llvmkit_ir::{BuilderError, IntPredicate, IrBuilder, IrError, IrResult, Linkage, module_new};

#[derive(Clone, Copy, Debug)]
enum Case {
    Entry,
    LeftOnly,
    Bypass,
    Incoming,
    WrongIncoming,
}

fn run(case: Case) -> IrResult<()> {
    let mut module = module_new!("late")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = ir.resolve(
        key.globals()
            .add_typed_function::<i32, (i32,), _>("example", Linkage::External)?,
    )?;
    let (a,) = f.params();
    let entry = f.append_basic_block(&mut key, "entry")?;
    let left = f.append_basic_block(&mut key, "left")?;
    let right = f.append_basic_block(&mut key, "right")?;
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
    let base = b.int_add(a, 1_i32, "base")?;
    let cond = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, a, 0_i32, "cond")?;
    b.cond_br(cond, left.id(), right.id())?;

    match case {
        Case::Entry | Case::LeftOnly | Case::Bypass => {
            let join = f.append_basic_block(&mut key, "join")?;
            let label = join.id();
            let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(left)?;
            let x = b.int_add(base, 2_i32, "x")?;
            b.br(label)?;
            let mut b = IrBuilder::new_for::<i32>(&mut key).position_at_end(join)?;
            b.with_position(|p| {
                p.available_value(a.id())?;
                for id in [base, x] {
                    assert!(matches!(
                        p.available_value(id),
                        Err(IrError::Builder(BuilderError::OperandUnavailable))
                    ));
                }
                Ok(())
            })?;
            let saved = if matches!(case, Case::Entry) { base } else { x };
            let result = b.int_add(saved, 3_i32, "result")?;
            b.ret(result)?;
            let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(right)?;
            if matches!(case, Case::LeftOnly) {
                b.ret(base)?;
            } else {
                b.br(label)?;
            }
        }
        Case::Incoming | Case::WrongIncoming => {
            let (join, (value,)) = IrBuilder::new_for::<i32>(&mut key)
                .append_block_typed::<(i32,), _, _>(f.as_function(), "join")?;
            let label = join.id();
            let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(left)?;
            let x = b.int_add(base, 2_i32, "x")?;
            b.br_call(join.call((x,)))?;
            let mut b = IrBuilder::new_for::<i32>(&mut key).position_at_end(join)?;
            let result = b.with_position(|p| {
                let local = p.available_value(value.id())?;
                Ok(p.int_add(local, 3_i32)?.id())
            })?;
            b.ret(result)?;
            let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(right)?;
            let incoming = if matches!(case, Case::Incoming) {
                base
            } else {
                x
            };
            b.br_call(ir.resolve(label)?.call((incoming,)))?;
        }
    }

    println!("; {case:?}\n{module}");
    match module.verify() {
        Ok(_) => assert!(!matches!(case, Case::Bypass | Case::WrongIncoming)),
        Err(e) => {
            assert!(matches!(case, Case::Bypass | Case::WrongIncoming));
            assert!(e.to_string().contains("does not dominate"), "{e}");
            eprintln!("{case:?}: {e}");
        }
    }
    Ok(())
}

fn main() -> IrResult<()> {
    for case in [
        Case::Entry,
        Case::LeftOnly,
        Case::Bypass,
        Case::Incoming,
        Case::WrongIncoming,
    ] {
        run(case)?;
    }
    Ok(())
}
