//! Real LLVMKit caller. The producer branches to a finished body or a
//! continuation. Choose what to do with an earlier side path last.
#![forbid(unsafe_code)]
use llvmkit_ir::{IntPredicate, IrBuilder, IrResult, Linkage, module_new};

// Application-owned and deliberately not Clone.
struct State<V> {
    locals: Box<[V]>,
}

impl<V: Copy> State<V> {
    fn get(&self) -> V {
        self.locals[0]
    }

    fn set(&mut self, value: V) {
        self.locals[0] = value;
    }
}

#[derive(Clone, Copy, Debug)]
enum Case {
    Parameter,
    Direct,
    NoBypass,
    BypassContinuation,
}

fn run(case: Case) -> IrResult<()> {
    let mut module = module_new!("mixed")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = ir.resolve(
        key.globals()
            .add_typed_function::<i32, (i32,), _>("example", Linkage::External)?,
    )?;
    let (a,) = f.params();
    let entry = f.append_basic_block(&mut key, "entry")?;
    let producer = f.append_basic_block(&mut key, "producer")?;
    let side = f.append_basic_block(&mut key, "side")?;
    let blocks = IrBuilder::new_for::<i32>(&mut key);
    let (join, (param,)) = blocks.append_block_typed::<(i32,), _, _>(f.as_function(), "join")?;
    let (next, ()) = blocks.append_block_typed::<(), _, _>(f.as_function(), "next")?;
    let label = join.id();
    let continuation = next.id();

    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
    let choose = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, a, 0_i32, "choose")?;
    b.cond_br(choose, side.id(), producer.id())?;
    let (producer, x) = {
        let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(producer)?;
        let x = b.int_add(a, 1_i32, "x")?;
        (b.into_insert_block(), x)
    };
    let state = State {
        locals: Box::new([x]),
    };

    // Finish the join before attaching any of its inputs.
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(join)?;
    if matches!(case, Case::Direct | Case::NoBypass) {
        b.ret(x)?;
    } else {
        b.ret(param)?;
    }

    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(producer)?;
    let stop = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, a, 1_i32, "stop")?;
    b.cond_br_call(stop, ir.resolve(label)?.call((state.get(),)), next.call(()))?;

    // Only the continuation needs the complete state.
    let mut moved = state;
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(next)?;
    moved.set(b.int_add(moved.get(), 2_i32, "y")?);
    b.br_call(ir.resolve(label)?.call((moved.get(),)))?;

    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(side)?;
    match case {
        Case::NoBypass => b.ret(a)?,
        Case::BypassContinuation => b.br(continuation)?,
        Case::Direct | Case::Parameter => b.br_call(ir.resolve(label)?.call((a,)))?,
    };

    println!("; {case:?}\n{module}");
    match module.verify() {
        Ok(_) => assert!(matches!(case, Case::Parameter | Case::NoBypass)),
        Err(error) => {
            assert!(matches!(case, Case::Direct | Case::BypassContinuation));
            assert!(error.to_string().contains("does not dominate"), "{error}");
            eprintln!("{case:?}: {error}");
        }
    }
    Ok(())
}

fn main() -> IrResult<()> {
    for case in [
        Case::Parameter,
        Case::Direct,
        Case::NoBypass,
        Case::BypassContinuation,
    ] {
        run(case)?;
    }
    Ok(())
}
