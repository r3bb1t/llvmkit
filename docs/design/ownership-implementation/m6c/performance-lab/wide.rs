//! Unmodified production public frontend. Test-only assertions.
#![forbid(unsafe_code)]
mod timer;
use llvmkit_ir::*;
use std::hint::black_box;
use timer::{Trace, serve, tick};

#[derive(IrStruct)]
struct Inner {
    mark: i32,
    count: i64,
}
#[derive(IrStruct)]
struct Outer {
    before: i64,
    inner: Inner,
}

fn bench(s: &str, n: usize, out: Option<&str>) -> IrResult<Trace> {
    let t0 = tick();
    let mut m = module_new!("perf")?;
    let mut k = m.layout_token();
    let ir = k.module();
    let ty = ir.i64_type();
    let (t1, t2, t3);
    let uses;
    if s == "fp" {
        let f = k
            .globals()
            .add_typed_function::<f64, (f64, f64), _>("f0", Linkage::External)?;
        let f = ir.resolve(f)?;
        let bb = f.append_basic_block(&mut k, "entry")?;
        let (x, y) = f.params();
        let mut v = y.id();
        t1 = tick();
        let b = f.builder(&mut k).position_at_end(bb)?;
        for _ in 0..n {
            v = b.fp_add::<f64, _, _, _>(x, v, "")?;
        }
        t2 = tick();
        b.ret(v)?;
        t3 = tick();
        uses = x.as_erased().num_uses()?;
    } else {
        let f = k
            .globals()
            .add_typed_function::<i64, (i64, i64), _>("f0", Linkage::External)?;
        let f = ir.resolve(f)?;
        let bb = f.append_basic_block(&mut k, "entry")?;
        let (x, y) = f.params();
        let mut v = y.id();
        let mut callee = None;
        if s == "call" {
            let fun = k
                .globals()
                .add_typed_function::<i64, (i64, i64), _>("helper", Linkage::External)?;
            let ff = ir.resolve(fun)?;
            let body = ff.append_basic_block(&mut k, "entry")?;
            let (a, d) = ff.params();
            let b = ff.builder(&mut k).position_at_end(body)?;
            let r = b.int_add(a, d, "")?;
            b.ret(r)?;
            callee = Some(fun);
        }
        let zero = if s == "aggregate" {
            Some(
                ir.array_type_n::<i64, 256>()
                    .const_array(k.constants(), [ty.const_zero(); 256])?,
            )
        } else {
            None
        };
        let mut killed = Vec::new();
        t1 = tick();
        if s == "cfg" {
            let builder = IrBuilder::new_for::<i64>(&mut k);
            let (mut dest, (mut p,)) =
                builder.append_block_typed::<(i64,), _, _>(f.as_function(), "")?;
            f.builder(&mut k)
                .position_at_end(bb)?
                .br_call(dest.call((y,)))?;
            for _ in 1..n {
                let b = IrBuilder::new_for::<i64>(&mut k);
                let (next, (q,)) = b.append_block_typed::<(i64,), _, _>(f.as_function(), "")?;
                f.builder(&mut k)
                    .position_at_end(dest)?
                    .br_call(next.call((p,)))?;
                dest = next;
                p = q;
            }
            t2 = tick();
            f.builder(&mut k).position_at_end(dest)?.ret(p)?;
        } else if s == "switch" {
            let d = f.append_basic_block(&mut k, "exit")?;
            let b = f.builder(&mut k).position_at_end(bb)?;
            let (_, mut sw) = b.switch(x, d.id(), "")?;
            for j in 0..n {
                sw = sw.add_case(ty.const_int(j as i64), d.id())?;
            }
            sw.finish();
            t2 = tick();
            f.builder(&mut k).position_at_end(d)?.ret(y)?;
        } else {
            let b = f.builder(&mut k).position_at_end(bb)?;
            match s {
                "cmp" => {
                    for _ in 0..n {
                        let bit = b.icmp_eq::<i64, _, _, _>(x, v, "")?;
                        v = b.zext(bit, ty, "")?;
                    }
                }
                "cast" => {
                    for _ in 0..n {
                        let z = b.trunc(v, ir.i32_type(), "")?;
                        v = b.zext(z, ty, "")?;
                    }
                }
                "memory" => {
                    let p = b.typed_alloca::<i64, _>("")?.id();
                    for _ in 0..n {
                        b.typed_store(v, p)?;
                        v = b.typed_load(p, "")?.erase_nominal().id();
                    }
                }
                "gep" => {
                    let p = b.typed_alloca::<Outer, _>("")?.id();
                    for _ in 0..n {
                        let inner = b.field_gep(p, OuterFields::INNER, "")?;
                        let ptr = b.field_gep(inner.id(), InnerFields::COUNT, "")?.id();
                        b.typed_store(v, ptr)?;
                        v = b.typed_load(ptr, "")?.erase_nominal().id();
                    }
                }
                "call" => {
                    for _ in 0..n {
                        let r = b.call(callee.unwrap(), (x, b.resolve(v)?), "")?;
                        v = b.resolve(r)?.result().id();
                    }
                }
                "edit" => {
                    for _ in 0..n {
                        let r = b.int_add(x, y, "")?;
                        killed.push(r);
                        v = b.int_add(v, r, "")?;
                    }
                }
                "aggregate" => {
                    let p = b.typed_alloca::<[i64; 256], _>("")?;
                    b.store(zero.unwrap(), p.as_pointer_value())?;
                    let p = p.id();
                    for _ in 0..n {
                        b.typed_store(b.typed_load(p, "")?, p)?;
                    }
                }
                _ => panic!("harness case"),
            }
            t2 = tick();
            let mut cursor = iter::BlockCursor::at_start(b.into_insert_block());
            for _ in &killed {
                let (i, next) = cursor.step().unwrap();
                cursor = next.step().unwrap().1;
                i.replace_all_uses_with(&mut k, x)?;
            }
            cursor = iter::BlockCursor::at_start(cursor.into_block());
            for id in killed {
                let (i, next) = cursor.step().unwrap();
                cursor = next.step().unwrap().1;
                i.erase_from_parent(&mut k)?;
                assert!(ir.resolve(id).is_err());
            }
            f.builder(&mut k)
                .position_at_end(cursor.into_block())?
                .ret(v)?;
        }
        t3 = tick();
        uses = x.as_erased().num_uses()?;
        if s == "edit" {
            let mut edges = 0;
            for bb in f.as_function().basic_blocks()? {
                for i in bb.instructions()? {
                    black_box(i.classify());
                    edges += 1;
                }
            }
            assert_eq!(edges, n + 1);
            assert_eq!(x.as_erased().users()?.map(black_box).count(), n);
        }
    }
    let count = m.instruction_count()?;
    let t4 = tick();
    let checked = m.verify()?;
    let t5 = tick();
    let txt = black_box(checked.to_string());
    let bytes = txt.len();
    let t6 = tick();
    if let Some(path) = out {
        std::fs::write(path, &txt).unwrap()
    }
    drop(txt);
    drop(checked);
    let t7 = tick();
    Ok(Trace {
        phases: [t0, t1, t2, t3, t4, t5, t6, t7],
        count,
        uses,
        bytes,
    })
}
fn main() {
    serve(|s, n, _, _, out| bench(s, n, out).unwrap())
}
