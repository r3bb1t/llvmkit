//! Compare grouping with per-operation publication. Plain has no SSA attachment at all.
#![forbid(unsafe_code)]
use bodies::Unit;
use llvmkit_ir::{IrBuilder, IrResult, Linkage, Module};

// A builder loan never spans another visit. Typed IDs live in the consumer's Vec.
fn plain(count: usize, steps: usize) -> IrResult<String> {
    let mut m = Module::dynamic("frontend")?;
    let mut headers = Vec::new();
    let mut plan = Vec::new();
    for i in 0..count {
        let name = if i == 0 {
            "main".to_owned()
        } else {
            format!("stage{i}")
        };
        let f = m
            .layout_token()
            .globals()
            .add_typed_function::<i32, (i32,), _>(name, Linkage::External)?;
        headers.push(f);
    }
    for &f in &headers {
        let mut key = m.layout_token();
        let f = key.module().resolve(f)?;
        let block = f.append_basic_block(&mut key, "entry")?;
        plan.push((block.id(), f.params().0.id()));
    }
    eprintln!("BEGIN");
    for _ in 0..steps {
        for (i, (block, v)) in plan.iter_mut().enumerate().rev() {
            let mut key = m.layout_token();
            let b = IrBuilder::new_for::<i32>(&mut key).position_at_end_dyn(*block)?;
            *v = b.int_add(*v, 1 + (i % 2) as i32, "sum")?;
        }
    }
    for (i, (block, v)) in plan.into_iter().enumerate() {
        let mut key = m.layout_token();
        let b = IrBuilder::new_for::<i32>(&mut key).position_at_end_dyn(block)?;
        if let Some(&next) = headers.get(i + 1) {
            let call = b.call(next, (v,), "recur")?;
            let out = b.resolve(call)?.result();
            b.ret(out)?;
        } else {
            b.ret(v)?;
        }
    }
    eprintln!("END");
    m.verify_borrowed()?;
    Ok(m.to_string())
}

fn active(mode: &str, steps: usize) -> IrResult<String> {
    let mut u = Unit::new()?.with_ssa();
    let main = u.declare("main")?;
    let next = u.declare("stage1")?;
    let a = u.attach(main)?;
    let b = u.attach(next)?;
    u.scope(|g| {
        let first = g.label(a, "entry")?;
        let second = g.label(b, "entry")?;
        eprintln!("BEGIN");
        let target = g.target(next)?;
        if mode == "direct" {
            let mut x = g.block(a, first)?;
            let mut total = x.argument();
            for _ in 0..steps {
                total = x.add(total, 1)?;
            }
            let answer = x.call(target, total)?;
            x.ret(answer)?;
            let mut y = g.block(b, second)?;
            let mut total = y.argument();
            for _ in 0..steps {
                total = y.add(total, 2)?;
            }
            y.ret(total)?;
        } else {
            let (p, [left, right]) = g.split([a, b])?;
            left.at(first, |mut x| {
                right.at(second, |mut y| {
                    if mode == "group" {
                        let mut w = x.emit(p)?;
                        let mut total = w.argument();
                        for _ in 0..steps {
                            total = w.add(total, 1)?;
                        }
                        let answer = w.call(target, total)?;
                        let mut w = y.emit(p)?;
                        let mut total = w.argument();
                        for _ in 0..steps {
                            total = w.add(total, 2)?;
                        }
                        x.ret(p, answer)?;
                        y.ret(p, total)
                    } else {
                        assert_eq!(mode, "alternate");
                        let mut u = x.emit(p)?.argument();
                        let mut v = y.emit(p)?.argument();
                        for _ in 0..steps {
                            u = x.emit(p)?.add(u, 1)?;
                            v = y.emit(p)?.add(v, 2)?;
                        }
                        let answer = x.emit(p)?.call(target, u)?;
                        x.ret(p, answer)?;
                        y.ret(p, v)
                    }
                })
            })?;
        }
        eprintln!("END");
        Ok(())
    })?;
    u.audit()
}

fn main() -> IrResult<()> {
    let mode = std::env::args().nth(1).unwrap();
    let ir = match mode.as_str() {
        "plain" => plain(2, 32)?,
        "wide" => plain(64, 2)?,
        _ => active(&mode, 32)?,
    };
    println!("{ir}");
    Ok(())
}
