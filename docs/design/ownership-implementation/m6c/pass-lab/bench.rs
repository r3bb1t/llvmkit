//! Independent measurement driver. Panicking assertions belong to this external test oracle.
#![forbid(unsafe_code)]
#[path = "../performance-lab/src/timer.rs"]
mod timer;
use llvmkit_ir::analysis::{
    demanded_bits::DemandedBitsAnalysis,
    value_tracking::{ValueTrackingQuery, compute_known_bits},
};
use llvmkit_ir::*;
use llvmkit_transforms::{InstSimplifyPass, dce, parse_module_pass_pipeline};
use std::cell::Cell;
use std::hint::black_box as sink;
use std::rc::Rc;
use timer::{Trace, tick};
fn query(
    m: &Module<DynBrand, Verified>,
    task: &str,
    reps: usize,
    fam: &mut FunctionAnalysisManager<DynBrand>,
) -> IrResult<usize> {
    let mut sum = 0usize;
    for f in m.functions() {
        let fun = m.resolve(f.id())?;
        for _ in 0..reps {
            match task {
                "alias" => {
                    let alias = AAResults::with_basic_aa(&m.verified_read(), f.id())?;
                    sum += evaluate_aliases(alias)?.alias_count(AliasResult::No) as usize;
                }
                "dom" => {
                    sink(DominatorTree::new(fun)?);
                    sum += 1
                }
                "tree" => {
                    let dt = DominatorTree::new(fun)?;
                    for a in fun.basic_blocks()? {
                        for b in fun.basic_blocks()? {
                            sum += dt.dominates_block(&a, b) as usize;
                        }
                    }
                }
                "cfg" | "reach" => {
                    let cfg = FunctionCfg::new(fun)?;
                    if task == "reach" {
                        let mut visited = std::collections::HashSet::new();
                        let mut pending = Vec::new();
                        if let Some(bb) = fun.basic_blocks()?.next() {
                            pending.push(bb.id());
                        }
                        while let Some(k) = pending.pop() {
                            if visited.insert(k) {
                                pending.extend(cfg.successors(k));
                            }
                        }
                        sum += visited.len();
                    } else {
                        for b in fun.basic_blocks()? {
                            for x in cfg.successors(&b) {
                                sink(x);
                                sum += 1;
                            }
                            for x in cfg.predecessors(b) {
                                sink(x);
                                sum += 1;
                            }
                        }
                    }
                }
                "phi" => {
                    for b in fun.basic_blocks()? {
                        for i in b.instructions()? {
                            if let Classified::Inst(InstructionKind::Phi(p)) = i.classify() {
                                for edge in p.incomings() {
                                    sink(edge);
                                    sum += 1;
                                }
                            }
                        }
                    }
                }
                "warm" | "cold" | "keep" | "expire" => {
                    sink(fam.result::<DominatorTreeAnalysis, _>(m.analysis_read(), f)?);
                    sum += 1;
                    if task == "keep" {
                        fam.invalidate(f, &PreservedAnalyses::all())?;
                    }
                    if task == "expire" {
                        fam.invalidate(f, &PreservedAnalyses::none())?;
                    }
                }
                "mssa" | "hotmem" | "expmem" => {
                    sink(fam.result::<MemorySsaAnalysis, _>(m.analysis_read(), f)?);
                    sum += 1;
                    if task == "expmem" {
                        fam.invalidate(f, &PreservedAnalyses::none())?;
                    }
                }
                "known" | "demand" => {
                    let layout = m.data_layout();
                    let q = ValueTrackingQuery::new(&layout);
                    let dem = if task == "demand" {
                        Some(fam.result::<DemandedBitsAnalysis, _>(m.analysis_read(), f)?)
                    } else {
                        None
                    };
                    for b in fun.basic_blocks()? {
                        for i in b.instructions()? {
                            if let Classified::Inst(InstructionKind::And(_)) = i.classify() {
                                let v = i.to_erased();
                                let bits = if let Some(d) = dem {
                                    d.demanded_bits(v)?.try_zext_u64()
                                } else {
                                    compute_known_bits(v, &q)?.zero_mask().try_zext_u64()
                                };
                                sum = sum.rotate_left(7) ^ bits.unwrap() as usize;
                            }
                        }
                    }
                }
                "users" => {
                    for u in fun.param(0)?.as_erased().users()? {
                        sink(u.classify());
                        sum += 1;
                    }
                }
                _ => {
                    for b in fun.basic_blocks()? {
                        if task == "blocks" {
                            sink(b.id());
                            sum += 1;
                            continue;
                        }
                        for i in b.instructions()? {
                            match task {
                                "scan" => {
                                    sink(i.opcode());
                                    sum += 1;
                                }
                                "class" => {
                                    sink(i.classify());
                                    sum += 1;
                                }
                                "resolve" => {
                                    sink(m.resolve(i.to_erased().id())?);
                                    sum += 1;
                                }
                                "fixed" | "roles" => match i.classify() {
                                    Classified::Inst(InstructionKind::Add(
                                        ScalarOrVector::Scalar(add),
                                    )) if task == "fixed" => {
                                        let p = add.operands();
                                        sink(p.lhs());
                                        sink(p.rhs());
                                        sum += 2;
                                    }
                                    other => {
                                        for o in other.operand_occurrences()? {
                                            sink(o.role());
                                            sum += 1;
                                        }
                                    }
                                },
                                _ => panic!("test {task}"),
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(sum)
}
fn run(key: &str, n: usize, reps: usize, out: Option<&str>) -> IrResult<Trace> {
    let (task, shape) = key.split_once('_').unwrap();
    let text = std::fs::read(format!(
        "{}/inputs/{shape}{n}.ll",
        std::env::var("P").unwrap()
    ))
    .unwrap();
    let t0 = tick();
    let m = llvmkit_asmparser::parse_dynamic(&text).unwrap();
    let t1 = tick();
    let m = m.verify()?;
    let t2 = tick();
    let mut a = Analyses::new();
    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DominatorTreeAnalysis);
    fam.register_pass(DemandedBitsAnalysis);
    fam.register_pass(MemorySsaAnalysis);
    let runs = Rc::new(Cell::new(0usize));
    if task == "instrument" {
        let callbacks = PassInstrumentationCallbacks::new();
        let c = runs.clone();
        callbacks.register_before_pass_callback(move |_, _| {
            c.set(c.get() + 1);
            true
        });
        a.set_function_instrumentation(callbacks);
    }
    if task == "warm" || task == "keep" || task == "hotmem" {
        query(&m, task, 1, &mut fam)?;
    }
    let program = match task {
        "dce" => "function(dce)",
        "simp" => "function(instsimplify)",
        "pipe" | "static" => "function(instsimplify,dce)",
        "dompipe" => "function(require<domtree>,instsimplify,dce,require<domtree>)",
        "vermem" => "function(verify<memoryssa>)",
        "noop" | "instrument" | "typed" => "function(no-op-function)",
        "module" => "no-op-module",
        "nest" => "module(function(no-op-function,no-op-function),no-op-module)",
        "long" => {
            "function(no-op-function,no-op-function,no-op-function,no-op-function,no-op-function,no-op-function,no-op-function,no-op-function)"
        }
        _ => "",
    };
    let mut pipeline = (!program.is_empty() && task != "typed" && task != "static")
        .then(|| parse_module_pass_pipeline(program))
        .transpose()?;
    let mut simple = module_pipeline((for_each_function(function_pipeline((no_op_function::<
        DynBrand,
    >(),))),));
    let mut combined = module_pipeline((for_each_function(function_pipeline((
        InstSimplifyPass,
        dce::<DynBrand>(),
    ))),));
    let t3 = tick();
    let (m, uses) = if task == "typed" {
        (simple.run(m, &mut a)?.unverify(), 0)
    } else if task == "static" {
        (combined.run(m, &mut a)?, 0)
    } else if let Some(p) = pipeline.as_mut() {
        (p.run(m, &mut a)?, runs.get())
    } else {
        let h = query(&m, task, reps, &mut fam)?;
        (m.unverify(), h)
    };
    let t4 = tick();
    let m = m.verify()?;
    let t5 = tick();
    let count = m.instruction_count();
    let txt = m.to_string();
    if let Some(path) = out {
        std::fs::write(path, &txt).unwrap();
    }
    let bytes = sink(txt.len());
    let t6 = tick();
    drop((m, a, fam, pipeline, txt, text));
    let t7 = tick();
    Ok(Trace {
        count,
        uses,
        bytes,
        phases: [t0, t1, t2, t3, t4, t5, t6, t7],
    })
}
fn main() {
    timer::serve(|s, n, g, _, out| run(s, n, g, out).unwrap())
}
