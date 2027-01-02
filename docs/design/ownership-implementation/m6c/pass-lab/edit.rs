// Private adapters to the legacy production API. No new public representations.
struct Mutate(String);
impl FunctionPass<DynBrand> for Mutate {
    type Access = PatchBody;
    type Requires = ();
    const NAME: &'static str = "probe";
    fn run<'m, 'ctx>(
        &mut self,
        cx: FnCx<'m, '_, 'ctx, DynBrand, PatchBody, ()>,
    ) -> IrResult<FnReport<DynBrand>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut p = cx.mutate();
        let f = p.function();
        let a = p.module().resolve(f.id())?;
        let x = IntValue::<IntDyn, _, _>::try_from(a.param(0)?)?;
        let mut it = f.entry_block()?.unwrap().instructions()?;
        let eq = it.next().unwrap();
        match self.0.as_str() {
            "rauw" => p.replace_all_uses(&eq, x)?,
            "one" | "each" => {
                for i in it {
                    if i.clone().as_non_terminator().is_none() {
                        break;
                    }
                    let old = i.classify().operand_target(OperandRole::Left)?;
                    p.replace_operand_erased(&old, x.as_erased().id())?;
                    if self.0 == "one" {
                        break;
                    }
                }
            }
            "insert" => {
                let end = it.last().unwrap().placed().unwrap();
                p.builder_before(end)?.int_add(x, x, "extra")?;
            }
            "refuse" => {
                let old = it
                    .next()
                    .unwrap()
                    .classify()
                    .operand_target(OperandRole::Left)?;
                p.replace_operand_erased(&old, x.as_erased().id())?;
                p.replace_operand_erased(&old, x.as_erased().id())?;
                panic!("stale target was accepted")
            }
            _ => panic!("task"),
        }
        Ok(p.done())
    }
}
fn edit(task: &str, n: usize, repeat: usize, out: Option<&str>) -> IrResult<Trace> {
    let t0 = tick();
    let m = llvmkit_asmparser::parse_dynamic(
        std::fs::read(format!("{}/inputs/edit{n}.ll", std::env::var("P").unwrap())).unwrap(),
    )
    .unwrap();
    let t1 = tick();
    let m = m.verify()?;
    let t2 = tick();
    let [f, h] = ["f0", "f1"].map(|name| m.function_dyn(name).unwrap());
    let mut a = Analyses::new();
    a.register_cfg_analysis(DominatorTreeAnalysis);
    let events = Rc::new(Cell::new(0));
    let observer = PassInstrumentationCallbacks::new();
    let c = events.clone();
    observer.register_before_analysis_callback(move |_| c.set(c.get() + 1));
    a.set_function_instrumentation(observer);
    for u in [f, h] {
        sink(a.function_result::<DominatorTreeAnalysis, _>(m.analysis_read(), u)?);
    }
    assert_eq!(events.get(), 2);
    let t3 = tick();
    let mut m = match task {
        "split" => run_function_pass(SplitEntryPass, m, f, &mut a)?,
        "meta" => {
            let ret = m
                .resolve(f)?
                .basic_blocks()?
                .next()
                .unwrap()
                .instructions()?
                .last()
                .unwrap()
                .to_erased()
                .id();
            let mut m = m.unverify();
            let mut k = m.layout_token();
            let id = k.metadata_node(MetadataKind::Tuple {
                distinct: true,
                operands: vec![],
            })?;
            k.set_instruction_metadata(ret, MetadataAttachmentKind::Custom("trace".into()), id)?;
            m
        }
        "refuse" => {
            let err = run_function_pass_recover(Mutate(task.into()), m, f, &mut a)
                .err()
                .unwrap();
            match err.module {
                llvmkit_ir::pass_manager::RecoveredModule::Modified(m) => m,
                _ => panic!("prefix lost"),
            }
        }
        _ => run_function_pass(Mutate(task.into()), m, f, &mut a)?,
    };
    let t4 = tick();
    let mut hit = 0;
    {
        let key = m.layout_token();
        for (i, u) in [f, h].into_iter().enumerate() {
            if let Some(tree) = a
                .function_manager()
                .cached_result::<DominatorTreeAnalysis, _>(key.analysis_read(), u)
            {
                let fun = key.module().resolve(u)?;
                let all = fun.basic_blocks()?.collect::<Vec<_>>();
                let fresh = DominatorTree::new(fun)?;
                for x in &all {
                    for y in &all {
                        assert_eq!(tree.dominates_block(x, y), fresh.dominates_block(x, y));
                    }
                }
                hit |= 1 << i;
            }
        }
    }
    let m = m.verify()?;
    let t5 = tick();
    for _ in 0..repeat {
        for u in [f, h] {
            sink(a.function_result::<DominatorTreeAnalysis, _>(m.analysis_read(), u)?);
        }
    }
    let txt = m.to_string();
    let bytes = txt.len();
    let count = m.instruction_count();
    if let Some(path) = out {
        std::fs::write(path, &txt).unwrap();
        eprintln!(
            "{task} pre-verify hit mask {hit} total provider starts {}",
            events.get()
        );
    }
    let t6 = tick();
    let uses = events.get() * 4 + hit;
    drop((txt, m, a));
    let t7 = tick();
    Ok(Trace {
        count,
        uses,
        bytes,
        phases: [t0, t1, t2, t3, t4, t5, t6, t7],
    })
}
fn main() {
    timer::serve(|task, n, r, _, out| edit(task, n, r, out).unwrap())
}
