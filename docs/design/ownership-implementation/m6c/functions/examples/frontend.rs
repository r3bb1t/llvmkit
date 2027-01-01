//! Header pass, generated wrappers, two suspended definitions and a late edge.
#![forbid(unsafe_code)]
use bodies::{Active, Body, Bound, Data, Global, Label, Symbol, Target, Unit, Var, bind_unit};
use llvmkit_ir::IrResult;

#[derive(Clone, Copy)]
struct Function {
    body: Body,
    callee: Symbol,
    delta: i32,
    base: i32,
    result: Var,
    partial: Var,
    entry: Label,
    stop: Label,
    step: Label,
    join: Label,
}

fn prepare(
    u: &mut Unit<Active>,
    body: Body,
    callee: Symbol,
    delta: i32,
    base: i32,
) -> IrResult<Function> {
    u.scope(|g| {
        Ok(Function {
            body,
            callee,
            delta,
            base,
            result: g.variable(body, "result")?,
            partial: g.variable(body, "partial")?,
            entry: g.label(body, "entry")?,
            stop: g.label(body, "stop")?,
            step: g.label(body, "step")?,
            join: g.label(body, "join")?,
        })
    })
}

// Each visit can end before a terminator. Only typed application data escapes.
fn visit<'r>(
    g: &mut Bound<'_, 'r>,
    f: Function,
    callee: Target<'r>,
    rate: Data<'r>,
    phase: usize,
) -> IrResult<()> {
    match phase {
        0 => {
            g.block(f.body, f.entry)?.if_zero(f.stop, f.step)?;
            g.seal(f.body, f.stop)?;
            g.seal(f.body, f.step)
        }
        1 => {
            let mut step = g.block(f.body, f.step)?;
            let n = step.argument();
            let less = step.add(n, -1)?;
            let recursive = step.call(callee, less)?;
            step.set(f.partial, recursive)
        }
        2 => {
            let mut stop = g.block(f.body, f.stop)?;
            let loaded = stop.load(rate)?;
            let price = stop.add(loaded, f.base)?;
            stop.set(f.result, price)?;
            stop.br(f.join)
        }
        3 => {
            let mut join = g.block(f.body, f.join)?;
            let answer = join.read(f.result)?;
            join.ret(answer)
        }
        4 => {
            let mut step = g.block(f.body, f.step)?;
            let recursive = step.read(f.partial)?;
            let total = step.add(recursive, f.delta)?;
            step.set(f.result, total)?;
            step.br(f.join)?;
            g.seal(f.body, f.join)
        }
        _ => panic!("test driver requested a nonexistent phase"),
    }
}

struct Compilation {
    ir: Unit<Active>,
    rate: Global,
    funcs: [Function; 2],
    progress: [usize; 2],
}

impl Compilation {
    fn advance(&mut self, i: usize) -> IrResult<()> {
        bind_unit!(g = &mut self.ir);
        let f = self.funcs[i];
        let target = g.target(f.callee)?;
        let rate = g.data(self.rate)?;
        visit(&mut g, f, target, rate, self.progress[i])?;
        self.progress[i] += 1;
        Ok(())
    }
}

fn main() -> IrResult<()> {
    let order = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "ABABABABAB".into());
    let wrong = std::env::args().nth(2).as_deref() == Some("wrong");
    let mut plain = Unit::new()?;
    let a = plain.declare("even")?;
    let b = plain.declare("odd")?;
    let _external = plain.declare("external_hook")?;
    let rate = plain.constant("rate", 7)?;
    assert!(plain.same_signature(a, b)?);
    assert_ne!(a, b);
    let mut next = a;
    for (name, bias) in [("charge", 2), ("invoice", 3), ("main", 1)] {
        next = plain.wrapper(name, next, bias)?;
    }
    assert_eq!(plain.calls_to(a)?, 1);
    let mut ir = plain.with_ssa();
    let first = ir.attach(a)?;
    assert!(ir.attach(a).is_err());
    assert!(ir.attach(next).is_err());
    assert!(ir.audit().is_err());
    let one = prepare(&mut ir, first, if wrong { a } else { b }, 2, 0)?;
    let second = ir.attach(b)?;
    let two = prepare(&mut ir, second, a, 5, 1)?;
    let mut c = Compilation {
        ir,
        rate,
        funcs: [one, two],
        progress: [0, 0],
    };

    if order == "batch" {
        c.ir.scope(|g| {
            let ta = g.target(one.callee)?;
            let tb = g.target(two.callee)?;
            let shared = g.data(rate)?;
            for phase in 0..5 {
                visit(g, one, ta, shared, phase)?;
                visit(g, two, tb, shared, phase)?;
            }
            Ok(())
        })?;
    } else {
        for (index, side) in order.bytes().enumerate() {
            let i = match side {
                b'A' => 0,
                b'B' => 1,
                _ => panic!("invalid schedule"),
            };
            c.advance(i)?;
            if index == 3 {
                // A real ownership move while both functions can be pending.
                c = std::thread::spawn(move || {
                    let _ = c.ir.declare("late_external")?;
                    Ok::<_, llvmkit_ir::IrError>(c)
                })
                .join()
                .unwrap()?;
            }
        }
        assert_eq!(c.progress, [5, 5]);
    }
    assert_eq!(c.ir.loads_of(rate)?, 2);
    assert_eq!(c.ir.literal_uses(-1)?, 2);
    assert_eq!(c.ir.calls_to(a)?, if wrong { 3 } else { 2 });
    assert_eq!(c.ir.calls_to(b)?, if wrong { 0 } else { 1 });
    println!("{}", c.ir.audit()?);
    Ok(())
}
