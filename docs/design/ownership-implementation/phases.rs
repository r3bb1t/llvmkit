//! Timing controls for the flagged M5 workloads. Build against the matching
//! examples from each revision. Output is verified by the paired driver.
#[path = "../../../crates/llvmkit-ir/examples/checked-transforms/src/clone_loop.rs"]
mod clone_loop;
#[path = "../../../crates/llvmkit-ir/examples/checked-transforms/src/debug_info.rs"]
mod debug_info;
#[path = "../../../crates/llvmkit-ir/examples/lifter_session/src/main.rs"]
mod lifter;

use llvmkit_ir::{DynBrand, IrResult, Module, Verified};
use std::hint::black_box;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Output {
    Before,
    After,
}

fn drive() -> IrResult<lifter::LifterSession<DynBrand>> {
    let mut session = lifter::LifterSession::new(Module::dynamic("lifted"), lifter::PROGRAM)?;
    assert_eq!(lifter::drive(&mut session, false)?, lifter::PROGRAM.len());
    Ok(session)
}

type Owned = Module<DynBrand, Verified>;

fn verify(module: Owned, repeats: u32) -> IrResult<(Duration, Owned)> {
    let start = Instant::now();
    for _ in 0..repeats {
        black_box(&module).verify_borrowed()?;
    }
    Ok((start.elapsed(), module))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let case = args.next().ok_or("missing case")?;
    let repeats: u32 = args.next().ok_or("missing repetitions")?.parse()?;
    if repeats == 0 {
        return Err("positive repetitions required".into());
    }
    let (elapsed, module) = match case.as_str() {
        "lift-drive" => {
            black_box(drive()?);
            let start = Instant::now();
            for _ in 1..repeats {
                black_box(drive()?);
            }
            let session = black_box(drive()?);
            (start.elapsed(), session.finish()?)
        }
        "lift-verify" => verify(drive()?.finish()?, repeats)?,
        "clone-before" => {
            black_box(clone_loop::run(Output::Before)?);
            let start = Instant::now();
            for _ in 1..repeats {
                black_box(clone_loop::run(Output::Before)?);
            }
            let module = black_box(clone_loop::run(Output::Before)?);
            (start.elapsed(), module)
        }
        "clone-verify" => verify(clone_loop::run(Output::After)?, repeats)?,
        _ => return Err("unknown timing control".into()),
    };
    if args.next().as_deref() == Some("ir") {
        print!("{module}");
    } else {
        println!("{}", elapsed.as_nanos());
    }
    Ok(())
}
