#![forbid(unsafe_code)]
mod render;
use consumer::*;
use graph::*;
use std::collections::VecDeque;
fn run(depth: u64, as_ir: bool) -> Result<()> {
    make_guard!(key);
    let (mut f, mut entry) = Function::new(key)?;
    let a = f.arg();
    let b = entry.int_add(&mut f, a, a)?;
    let cond = entry.builder(&mut f).icmp_gt(a, 0)?;
    let (mut left, right) = entry.cond_br_new(&mut f, cond)?;
    let changed = left.int_add(&mut f, a, b)?;
    let lc = Inputs {
        rax: changed,
        rbx: left.operand(b),
        flags: Flags {
            bit: left.operand(cond),
        },
    };
    let rc = Inputs {
        rax: a,
        rbx: b,
        flags: Flags { bit: cond },
    };
    let mut q = VecDeque::from([
        (Job::new(left.bind(lc.parts()), 0, true), changed.id()),
        (Job::new(right.bind(rc.parts()), 0, false), a.id()),
    ]);
    let mut done = VecDeque::new();
    let mut visits = 0;
    while let Some((mut job, expected)) = q.pop_front() {
        let address = job.address;
        let taken = job.taken;
        job.note.push_str("user data");
        let (mut ir, mut cpu) = job.builder(&mut f);
        assert_eq!(cpu.rax.get().id(), expected);
        assert_eq!(cpu.rbx.get().id(), b.id());
        let next = update(&mut ir, &mut cpu)?;
        let flag = cpu.flags.bit.get().id();
        assert!(f.observe(next).is_some());
        // Later scoped visit. No address, string or application type in graph.
        let saved = job.with_builder(&mut f, |ir, mut cpu| {
            assert_eq!(cpu.rax.get().id(), next);
            assert_eq!(cpu.flags.bit.get().id(), flag);
            update(ir, &mut cpu)
        })?;
        visits += 1;
        if taken && address < depth {
            let (end, cpu) = job.terminator(&mut f);
            assert_eq!(cpu.rax.id(), saved);
            let condition = cpu.flags.bit;
            let fields = cpu.parts();
            let [yes, no] = end.cond_br_new(condition, fields, fields)?;
            q.push_back((Job::new(yes, address + 1, true), saved));
            q.push_back((Job::new(no, address + 1, false), saved));
        } else {
            done.push_back((job, saved))
        }
    }
    assert_eq!(visits, 2 * (depth + 1));
    let mut returns = 0;
    while let Some((job, saved)) = done.pop_back() {
        assert_eq!(job.note, "user data");
        let (end, cpu) = job.terminator(&mut f);
        assert_eq!(cpu.rax.id(), saved);
        end.ret(cpu.rax)?;
        returns += 1;
    }
    assert_eq!(returns, depth + 2);
    assert_eq!(f.checks(), 0);
    let events = f.finish()?;
    if as_ir {
        print!("{}", render::render(&events));
        return Ok(());
    }
    println!(
        "depth={depth} visits={visits} returns={returns} events={} availability checks=0",
        events.len()
    );
    Ok(())
}
fn main() -> Result<()> {
    let _native = Cpu::<Concrete> {
        rax: 4,
        rbx: 1,
        flags: Flags { bit: false },
    };
    if let Some(n) = std::env::args().nth(1) {
        return run(n.parse().map_err(|_| Error::Unfinished)?, true);
    }
    for depth in [0, 1, 16, 256] {
        run(depth, false)?;
    }
    Ok(())
}
