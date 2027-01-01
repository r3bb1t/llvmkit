//! Same caller with application-managed state and an explicit typed merge.
#![forbid(unsafe_code)]
use llvmkit_ir::{IntPredicate, IrBuilder, IrResult, Linkage, Module};

fn main() -> IrResult<()> {
    let bad = std::env::args().nth(1).as_deref() == Some("wrong-source");
    let mut module = Module::dynamic("explicit")?;
    {
        let mut key = module.layout_token();
        let m = key.module();
        let id = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("main", Linkage::External)?;
        let f = m.resolve(id)?;
        let (n,) = f.params();
        let entry = f.append_basic_block(&mut key, "entry")?;
        let small = f.append_basic_block(&mut key, "small")?;
        let large = f.append_basic_block(&mut key, "large")?;
        let (bill, (price,)) = IrBuilder::new_for::<i32>(&mut key)
            .append_block_typed::<(i32,), _, _>(f.as_function(), "bill")?;
        let b = IrBuilder::at_end(&mut key, entry)?;
        let base = b.int_add(n, 1i32, "base")?;
        let test = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, n, 1i32, "test")?;
        b.cond_br(test, small.id(), large.id())?;

        let b = IrBuilder::at_end(&mut key, small)?;
        let one = b.int_add(base, 1i32, "one")?;
        let left = b.int_add(one, n, "left")?;
        b.br_call(bill.call((left,)))?;

        let destination = bill.id();
        let b = IrBuilder::at_end(&mut key, bill)?;
        let result = b.int_add(price, 1i32, "bill_total")?;
        b.ret(result)?;

        let b = IrBuilder::at_end(&mut key, large)?;
        let twice = b.int_add(base, base, "twice")?;
        let right = b.int_add(twice, n, "right")?;
        let sent = if bad { left } else { right };
        b.br_call(m.resolve(destination)?.call((sent,)))?;
    }
    if bad {
        let err = module.verify_borrowed().unwrap_err();
        eprintln!("wrong source rejected by verifier: {err:?}");
    } else {
        module.verify_borrowed()?;
    }
    println!("{module}");
    Ok(())
}
