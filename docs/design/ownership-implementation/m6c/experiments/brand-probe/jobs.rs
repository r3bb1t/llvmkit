//! A downstream client of the mode experiment. D7 ownership controls.
//! LLVM's Verifier.cpp checks cross-function and cross-module IR references.
#![forbid(unsafe_code)]
use llvmkit_ir::{BrandError, BuilderError, IrError, IrResult, ModuleBrand, UniqueBrand};
use modes::{Block, Brand, Integer, Module, Reusable};
use std::collections::HashMap;

enum Lifted {}
enum Final {}
impl ModuleBrand for Lifted {}
impl UniqueBrand for Lifted {}
impl ModuleBrand for Final {}
impl UniqueBrand for Final {}

struct Job<B: Brand> {
    module: Module<B>,
    saved: HashMap<u64, (Block<B>, Integer<B>)>,
}

fn start<B: Brand>(mut module: Module<B>) -> IrResult<Job<B>> {
    let pending = module.begin("first")?;
    let mut job = Job {
        module,
        saved: HashMap::from([(0x1000, pending)]),
    };
    storable(&job);
    let first = job.module.complete(job.saved[&0x1000], None)?;
    assert!(first.admission.is_none());
    job.saved.insert(0x1000, (first.block, first.result));
    Ok(job)
}

// This is ordinary application state, independent of temporary writers.
fn visit<B: Brand>(job: &mut Job<B>) -> IrResult<()> {
    let (label, saved) = job.saved[&0x1000];
    job.module.observe_block(label)?;
    job.module.observe(saved)?;
    assert!(matches!(
        job.module.complete((label, saved), None),
        Err(IrError::Builder(BuilderError::PositionAfterTerminator))
    ));
    let pending = job.module.begin("second")?;
    let next = job.module.complete(pending, Some(saved))?;
    assert!(matches!(
        next.admission,
        Some(Err(IrError::Builder(BuilderError::OperandUnavailable)))
    ));
    job.saved.insert(0x2000, (next.block, next.result));
    job.module.observe(saved)
}

fn requires_unique<B: UniqueBrand>(_: &Module<B>) {}
fn storable<T: 'static>(_: &T) {}

fn main() -> IrResult<()> {
    let mut single = start(Module::<Lifted>::new("input")?)?;
    requires_unique(&single.module);
    assert!(matches!(
        Module::<Lifted>::new("other"),
        Err(BrandError::InUse { .. })
    ));
    let mut final_job = start(Module::<Final>::new("output")?)?;
    visit(&mut single)?;
    visit(&mut final_job)?;

    // Both labels are deliberately reused. Neither role can masquerade
    // as the other or as its registered counterpart.
    let mut jobs: Vec<Job<Reusable<Lifted>>> = ["a", "b"]
        .into_iter()
        .map(|name| start(Module::<Lifted>::reusable(name)?))
        .collect::<IrResult<_>>()?;
    storable(&jobs);
    let output = start(Module::<Final>::reusable("out")?)?;
    let (left_block, left) = jobs[0].saved[&0x1000];
    let (_, own) = jobs[1].saved[&0x1000];
    let (_, output_value) = output.saved[&0x1000];
    output.module.observe(output_value)?;
    jobs[0].module.observe_block(left_block)?;
    jobs[0].module.observe(left)?;
    jobs[1].module.observe(own)?;
    // The label alone cannot protect a plain map against a different
    // job of the same kind. Keep the actual job unmodified.
    let mut mixed = jobs[1].saved.clone();
    mixed.insert(0x1000, (left_block, left));
    assert!(matches!(
        jobs[1].module.observe(mixed[&0x1000].1),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        jobs[1].module.observe_block(left_block),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        jobs[1].module.observe(left),
        Err(IrError::ForeignValueId)
    ));
    let pending = jobs[1].module.begin("foreign")?;
    let probe = jobs[1].module.complete(pending, Some(left))?;
    assert!(matches!(
        probe.admission,
        Some(Err(IrError::ForeignValueId))
    ));
    for job in &mut jobs {
        visit(job)?;
    }

    let (_, old) = single.saved[&0x1000];
    let text = single.module.finish()?;
    let next = start(Module::<Lifted>::once("successor")?)?;
    assert!(matches!(
        next.module.observe(old),
        Err(IrError::ForeignValueId)
    ));
    assert!(text.contains("@first") && text.contains("@second"));
    let _ = next.module.finish()?;
    assert!(matches!(
        Module::<Lifted>::new("retired"),
        Err(BrandError::Retired { .. })
    ));
    // The retired registered type and Reusable<Lifted> are distinct.
    let _ = start(Module::<Lifted>::reusable("later")?)?
        .module
        .finish()?;
    let _ = final_job.module.finish()?;
    let _ = output.module.finish()?;
    for job in jobs {
        let _ = job.module.finish()?;
    }
    println!(
        "PASS simultaneous roles, stored blocks and values, owner checks, availability and verification"
    );
    Ok(())
}
