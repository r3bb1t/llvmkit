//! Downstream control with the actual step, sealing, verified parser and pass driver.
#![forbid(unsafe_code)]
#[path = "@EXAMPLE@"]
mod original;
use llvmkit_ir::{Analyses, IrError, Module};
use llvmkit_transforms::parse_module_pass_pipeline;
use original::{Cpu, LifterSession, PROGRAM, Step};
fn main() -> Result<(), IrError> {
    let mut session = LifterSession::new(Module::branded::<Cpu, _>("lifted")?, PROGRAM)?;
    for _ in 0..3 {
        if let Step::Lifted {
            addr, module_size, ..
        } = session.step()?
        {
            println!("prefix {addr:x} {module_size}")
        }
    }
    let verified = std::thread::spawn(move || -> Result<_, IrError> {
        while let Step::Lifted {
            addr, module_size, ..
        } = session.step()?
        {
            println!("resumed {addr:x} {module_size}")
        }
        session.finish()
    })
    .join()
    .unwrap()?;
    let out = std::env::var("U").unwrap();
    let input = verified.to_string();
    std::fs::write(format!("{out}/before.ll"), &input).unwrap();
    let mut p = parse_module_pass_pipeline("function(require<domtree>,instsimplify,dce)")?;
    let mut analyses = Analyses::new();
    let m = p.run(verified, &mut analyses)?.verify()?;
    m.verify_borrowed()?;
    std::fs::write(format!("{out}/after.ll"), m.to_string()).unwrap();
    let m2 = llvmkit_asmparser::parse_dynamic(input.as_bytes())
        .unwrap()
        .verify()?;
    let mut pipe = parse_module_pass_pipeline("function(instsimplify,dce)")?;
    let m2 = pipe.run(m2, &mut Analyses::new())?.verify()?;
    println!(
        "built {} reparsed {}",
        m.instruction_count(),
        m2.instruction_count()
    );
    std::fs::write(format!("{out}/reparsed.ll"), m2.to_string()).unwrap();
    Ok(())
}
