//! Independent in-memory occurrence checks. No formatting roundtrip.
#![forbid(unsafe_code)]
use llvmkit_ir::*;
fn exercise(n: usize, irregular: bool) -> IrResult<()> {
    let mut m = module_new!("audit")?;
    let mut k = m.layout_token();
    let ir = k.module();
    let fun = k
        .globals()
        .add_typed_function::<i64, (i64, i64), _>("audit", Linkage::External)?;
    let f = ir.resolve(fun)?;
    let (x, y) = f.params();
    let bb = f.append_basic_block(&mut k, "entry")?;
    let b = f.builder(&mut k).position_at_end(bb)?;
    let mut expected = Vec::new();
    for i in 0..n {
        let lhs = usize::from(irregular && i >= 64 && i % 5 == 1);
        let rhs = usize::from(!(irregular && i >= 64 && i % 3 == 0));
        let z = b.int_add([x, y][lhs], [x, y][rhs], "")?;
        expected.push((z, lhs, rhs));
    }
    let assert_edges = |live: &[bool]| -> IrResult<()> {
        for (def, param) in [x, y].into_iter().enumerate() {
            let mut observed = param.as_erased().users()?;
            for ((id, l, r), &alive) in expected.iter().zip(live).rev() {
                if alive {
                    for role in [*r, *l] {
                        if role == def {
                            let user = observed.next().expect("registered user");
                            assert_eq!(user.to_erased(), ir.resolve(*id)?.as_erased());
                            let mut edges = user.classify().operand_occurrences()?;
                            for (index, tag) in [(*l, OperandRole::Left), (*r, OperandRole::Right)]
                            {
                                let e = edges.next().unwrap();
                                assert_eq!(e.role(), tag);
                                assert_eq!(e.erased_operand(), [x, y][index].as_erased());
                            }
                            assert!(edges.next().is_none());
                        }
                    }
                }
            }
            assert!(observed.next().is_none());
        }
        Ok(())
    };
    let mut live = vec![true; n];
    assert_edges(&live)?;
    let mut cursor = iter::BlockCursor::at_start(b.into_insert_block());
    for (j, flag) in live.iter_mut().enumerate() {
        let (def, next) = cursor.step().unwrap();
        cursor = next;
        if j % 4 != 3 {
            def.erase_from_parent(&mut k)?;
            *flag = false;
            assert!(ir.resolve(expected[j].0).is_err());
        }
    }
    assert_edges(&live)?;
    let b = f.builder(&mut k).position_at_end(cursor.into_block())?;
    b.ret(y)?;
    m.verify()?;
    Ok(())
}
fn main() -> IrResult<()> {
    for n in [2, 31, 32, 33, 57, 65, 257, 4096, 32768] {
        for irregular in [false, true] {
            exercise(n, irregular)?;
            println!("users {n} irregular {irregular} roles multiplicity order retirement OK")
        }
    }
    Ok(())
}
