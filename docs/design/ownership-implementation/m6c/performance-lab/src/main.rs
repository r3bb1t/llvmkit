//! Timing harness. Assertions and unwraps are test failures, never proposed production code.
#![forbid(unsafe_code)]
mod timer;
use llvmkit_ir::{Dyn, IntDyn, IntValue, IrBuilder, IrResult, Linkage, Module};
use std::hint::black_box;
use timer::{Trace, serve, tick};

fn bench(shape: &str, n: usize, groups: usize, chunk: usize, out: Option<&str>) -> IrResult<Trace> {
    let t0 = tick();
    let mut m = Module::dynamic("perf")?;
    let mut layout = m.layout_token();
    let ir = layout.module();
    let ty = ir.i64_type();
    let sig = ir.function_type(ty, [ty.as_type(), ty.as_type()])?;
    let mut pending = Vec::new();
    for j in 0..groups {
        let key = layout
            .globals()
            .add_function_dyn(&format!("f{j}"), sig, Linkage::External)?;
        let f = ir.resolve(key)?;
        let bb = f.append_basic_block(&mut layout, "entry")?;
        let x: IntValue<'_, i64, _> = f.param(0)?.try_into()?;
        let y: IntValue<'_, i64, _> = f.param(1)?.try_into()?;
        pending.push((f, Some(bb), x.id(), y.id(), x.id(), y.id()));
    }
    let t1 = tick();
    for start in (0..n).step_by(chunk) {
        let end = (start + chunk).min(n);
        for (f, place, x, y, a, v) in &mut pending {
            let bb = place.take().unwrap();
            let mut b = IrBuilder::new_for::<Dyn>(&mut layout).try_position_at_end(bb)?;
            match shape {
                "protected" => {
                    *v = b.with_position(|p| {
                        let lhs = p.available_value(*x)?;
                        let mut r = p.available_value(*v)?;
                        for _ in start..end {
                            r = p.int_add(lhs, r)?;
                        }
                        Ok(r.id())
                    })?
                }
                "dynamic" => {
                    let l = IntValue::<IntDyn, _>::try_from(b.resolve(*x)?.as_erased())?.id();
                    let r = IntValue::<IntDyn, _>::try_from(b.resolve(*v)?.as_erased())?.id();
                    let value = b.with_position(|p| {
                        let mut pair =
                            p.admit_integer_pair(p.available_value(l)?, p.available_value(r)?)?;
                        for _ in start..end {
                            pair = p.int_add_pair(pair)?;
                        }
                        Ok(pair.rhs().id())
                    })?;
                    *v = IntValue::<i64, _>::try_from(b.resolve(value)?.as_erased())?.id();
                }
                "bounded" => {
                    for _ in start..end {
                        let z = b.int_add(*a, *v, "")?;
                        *a = *v;
                        *v = z;
                    }
                }
                "repeat" => {
                    for _ in start..end {
                        *v = b.int_add(*v, *v, "")?;
                    }
                }
                "independent" => {
                    for _ in start..end {
                        *v = b.int_add(*x, *y, "")?;
                    }
                }
                "literal" => {
                    for i in start..end {
                        *v = b.int_add(*v, (i + 1) as i64, "")?;
                    }
                }
                "fold" => {
                    for i in start..end {
                        *v = b.int_add((i + 1) as i64, 7i64, "")?;
                    }
                }
                "named" => {
                    for _ in start..end {
                        *v = b.int_add(*x, *v, "v")?;
                    }
                }
                "high" | "blocks" => {
                    for _ in start..end {
                        *v = b.int_add(*x, *v, "")?;
                    }
                }
                _ => panic!("unsupported benchmark"),
            }
            if shape == "blocks" && end < n {
                let old = b.into_insert_block();
                let next = f.append_basic_block(&mut layout, &format!("b{end}"))?;
                IrBuilder::new_for::<Dyn>(&mut layout)
                    .try_position_at_end(old)?
                    .br(&next)?;
                *place = Some(next);
            } else {
                *place = Some(b.into_insert_block());
            }
        }
    }
    let t2 = tick();
    for (_, place, _, _, _, v) in &mut pending {
        IrBuilder::new_for::<Dyn>(&mut layout)
            .try_position_at_end(place.take().unwrap())?
            .ret(*v)?;
    }
    let t3 = tick();
    let mut uses = 0;
    for (f, ..) in &pending {
        uses += f.param(0)?.as_erased().num_uses()?;
    }
    drop(pending);
    let count = m.instruction_count()?;
    let t4 = tick();
    let verified = m.verify()?;
    let t5 = tick();
    let s = black_box(verified.to_string());
    let bytes = s.len();
    let t6 = tick();
    if let Some(path) = out {
        std::fs::write(path, &s).unwrap();
    }
    drop(s);
    drop(verified);
    let t7 = tick();
    Ok(Trace {
        phases: [t0, t1, t2, t3, t4, t5, t6, t7],
        count,
        uses,
        bytes,
    })
}
fn main() {
    serve(|s, n, g, c, o| bench(s, n, g, c, o).unwrap());
}
