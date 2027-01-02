// Private harness. No current instruction or position query is exposed by this retained table.
struct ByBlock {
    tree: DominatorTree,
    key: FunctionId<Dyn, DynBrand>,
}
fn acquire(m: &Module<DynBrand, Verified>) -> IrResult<Vec<ByBlock>> {
    m.functions()
        .map(|f| {
            Ok(ByBlock {
                tree: DominatorTree::new(m.resolve(f.id())?)?,
                key: f.id(),
            })
        })
        .collect()
}
fn ask(m: &Module<DynBrand, Verified>, local: &[ByBlock], audit: bool) -> IrResult<usize> {
    let mut result = 0usize;
    for t in local {
        let f = m.resolve(t.key)?;
        let fresh = if audit {
            Some(DominatorTree::new(f)?)
        } else {
            None
        };
        for a in f.basic_blocks()? {
            for b in f.basic_blocks()? {
                let answer = t.tree.dominates_block(&a, &b);
                if let Some(full) = &fresh {
                    assert_eq!(answer, full.dominates_block(&a, &b));
                }
                result = result.rotate_left(5) ^ usize::from(answer)
            }
        }
    }
    Ok(sink(result))
}
// Same closed numeric workers. No CFG, signature or block identity writer in either pipeline.
fn pipeline(key: &str, n: usize, steps: usize, out: Option<&str>, keep: bool) -> IrResult<Trace> {
    let (_, shape) = key.split_once('_').unwrap();
    assert!(matches!(shape, "many" | "edge" | "shared"));
    let text = std::fs::read(format!(
        "{}/inputs/{}{n}.ll",
        std::env::var("P").unwrap(),
        shape
    ))
    .unwrap();
    let t0 = tick();
    let m = llvmkit_asmparser::parse_dynamic(&text).unwrap();
    let t1 = tick();
    let mut m = m.verify()?;
    let t2 = tick();
    let mut analyses = Analyses::new();
    let mut pipe = parse_module_pass_pipeline("function(instsimplify,dce)")?;
    let mut local = acquire(&m)?;
    let mut dt = local.len();
    let mut digest = ask(&m, &local, out.is_some())?;
    let before = m.as_view().experiment_counts();
    let t3 = tick();
    for _ in 0..steps {
        m = pipe.run(m, &mut analyses)?.verify()?;
        if !keep {
            local = acquire(&m)?;
            dt += local.len();
        }
        digest = digest.rotate_left(7) ^ ask(&m, &local, out.is_some())?;
    }
    let t4 = tick();
    let after = m.as_view().experiment_counts();
    assert_eq!(&after[..2], &before[..2]);
    let m = m.unverify().verify()?;
    let t5 = tick();
    let count = m.instruction_count();
    let txt = m.to_string();
    if let Some(path) = out {
        eprintln!("{} builds, digest {digest}, {before:?} -> {after:?}", dt);
        std::fs::write(path, &txt).unwrap();
    }
    let t6 = tick();
    drop((m, analyses, pipe, local, txt, text));
    let t7 = tick();
    Ok(Trace {
        count,
        uses: digest,
        bytes: dt,
        phases: [t0, t1, t2, t3, t4, t5, t6, t7],
    })
}
fn main() {
    let keep = std::env::args().next().unwrap().ends_with("blockkeep");
    timer::serve(|s, n, g, _, o| pipeline(s, n, g, o, keep).unwrap())
}
