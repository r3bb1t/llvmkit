//! Incremental invoice compiler. One real graph per program. See UPSTREAM.md.
#![forbid(unsafe_code)]
#[path = "billing/engine.rs"]
mod engine;
#[path = "billing/laws.rs"]
mod laws;
use engine::{Batch, Program};
use laws::{Add, Fold, Policy};
use llvmkit_ir::{IrError, IrResult};

#[derive(Clone, Copy)]
enum Rules {
    Library,
    Custom,
    Wrong,
    Interrupt,
    Decline,
}

impl Policy for Rules {
    fn choose<'q>(&self, add: Add<'q>) -> Fold<'q> {
        match self {
            Self::Interrupt => std::panic::resume_unwind(Box::new("inside rule")),
            Self::Library => add
                .recognized_add_zero()
                .map_or(Fold::Decline, Fold::Recognized),
            Self::Custom if add.rhs_is_zero() => Fold::Custom(add.custom_substitution(add.lhs())),
            // Same owner, type and point. Deliberately wrong arithmetic.
            Self::Wrong if add.rhs_is_zero() => Fold::Custom(add.custom_substitution(add.rhs())),
            _ => Fold::Decline,
        }
    }
}

struct Invoice {
    code: Program,
    totals: Batch,
    done: usize,
}

impl Invoice {
    fn resume(&mut self, until: usize) -> IrResult<()> {
        self.code.visit(&mut self.totals, |out| {
            let delta = out.delta();
            while self.done < until {
                out.add(delta)?;
                self.done += 1;
            }
            Ok(())
        })
    }
}

fn interrupted(at: &'static str, action: impl FnOnce() -> IrResult<()>) {
    let event = std::panic::catch_unwind(std::panic::AssertUnwindSafe(action));
    let reason = event.expect_err("the interruption must actually occur");
    assert_eq!(reason.downcast_ref::<&str>(), Some(&at));
}

fn main() -> IrResult<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let mode = &*args[0];
    let bits = args[1].parse().unwrap();
    let late = args[2].parse().unwrap();
    let rule = match mode {
        "decline" => Rules::Decline,
        "custom" => Rules::Custom,
        "wrong" => Rules::Wrong,
        _ => Rules::Library,
    };

    let mut code = Program::start()?;
    let _edge_price = code.observe().first_incoming();
    if mode == "interrupt" {
        let before = code.snapshot();
        interrupted("inside rule", || {
            code.first_line(Rules::Interrupt).map(drop)
        });
        assert_eq!(code.snapshot(), before);
    }
    let first = code.first_line(rule)?;
    let before = code.snapshot();
    assert!(matches!(
        code.begin(&first, 37, 41),
        Err(IrError::OperandWidthMismatch { .. })
    ));
    assert!(matches!(
        code.begin(&first, 32, 32),
        Err(IrError::OperandWidthMismatch { .. })
    ));
    assert_eq!(code.snapshot(), before);
    let totals = code.begin(&first, bits, bits)?;
    let mut job = Invoice {
        code,
        totals,
        done: 0,
    };
    job.resume(1)?;
    let mut peer = Program::start()?;
    let before = peer.snapshot();
    assert!(matches!(
        peer.visit(&mut job.totals, |_| Ok(())),
        Err(IrError::ForeignValueId)
    ));
    assert_eq!(peer.snapshot(), before);
    let mut queue = vec![job];
    let mut invoice = queue.pop().unwrap();
    if mode == "interrupt" {
        interrupted("accepted step", || {
            invoice.code.visit(&mut invoice.totals, |out| {
                out.add(out.delta())?;
                invoice.done += 1;
                std::panic::resume_unwind(Box::new("accepted step"))
            })
        });
        assert_eq!(invoice.done, 2);
    }
    invoice.resume(3)?;
    assert!(invoice.code.resume_return().is_none());
    let mut closed = invoice.code.close_inputs(late)?;
    let second = closed.second_line()?;
    let closed = if mode == "interrupt" {
        // A forgotten loan cannot lose the program or issue a second late edge.
        let _lost = std::mem::ManuallyDrop::new(closed);
        invoice.code.resume_return().unwrap()
    } else {
        closed
    };
    closed.ret(&invoice.totals, second)?;
    assert!(invoice.code.resume_return().is_none());
    println!("{}", invoice.code.verified()?);
    Ok(())
}
