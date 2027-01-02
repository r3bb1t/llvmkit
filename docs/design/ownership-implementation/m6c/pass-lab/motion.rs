// Consumer control for linked placement. All operands dominate either destination.
use llvmkit_ir::iter::BlockCursor;
fn run(n: usize, r: usize, out: Option<&str>) -> IrResult<Trace> {
    let t0 = tick();
    let mut module = module_new!("move")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i = m.i32_type();
    let ty = m.function_type(i, [i.as_type()])?;
    let f = key.globals().add_function_dyn("f", ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    for j in 0..n {
        b.int_add(x, i32::try_from(j).unwrap(), "")?;
    }
    let block = b.into_insert_block();
    let t1 = tick();
    let (a, mut cursor) = BlockCursor::at_start(block).step().unwrap();
    let first = a.placed().unwrap();
    let mut group = Vec::new();
    for _ in 1..n {
        let (i, c) = cursor.step().unwrap();
        group.push(i);
        cursor = c;
    }
    let block = cursor.into_block();
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(block)?
        .ret(x)?;
    let t2 = tick();
    let t3 = tick();
    assert_eq!(r, 1);
    for mover in group {
        mover.move_before(&mut key, first)?;
    }
    let t4 = tick();
    let m = module.verify()?;
    let t5 = tick();
    let count = m.instruction_count();
    let text = m.to_string();
    let bytes = text.len();
    if let Some(o) = out {
        std::fs::write(o, &text).unwrap()
    }
    let t6 = tick();
    drop((m, text));
    let t7 = tick();
    Ok(Trace {
        count,
        uses: 0,
        bytes,
        phases: [t0, t1, t2, t3, t4, t5, t6, t7],
    })
}
fn main() {
    timer::serve(|_, n, r, _, o| run(n, r, o).unwrap())
}
