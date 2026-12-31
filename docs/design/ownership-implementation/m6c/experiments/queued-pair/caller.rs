#![forbid(unsafe_code)]
use graph::{Active, Builder, Event, Function, Result, ValueId, bridge::Slot, make_guard};
use queue::Pending;
use std::collections::VecDeque;

fn double<'w, 'f>(
    builder: &mut Builder<'w, 'f, Active<'w>>,
    slot: &mut Slot<'w, 'f>,
) -> Result<ValueId<'f, i64>> {
    let value = slot.get();
    let next = builder.int_add(value, value)?;
    slot.set(next);
    Ok(next.id())
}

fn main() -> Result<()> {
    make_guard!(key);
    let (mut f, mut entry) = Function::new(key)?;
    let input = f.arg();
    let condition = entry.builder(&mut f).icmp_gt(input, 0)?;
    let (mut left, right) = entry.cond_br_new(&mut f, condition)?;
    let x = left.int_add(&mut f, input, input)?;
    let y = right.operand(input);
    let mut a = Pending::new(left, x);
    let mut b = Pending::new(right, y);
    let saved = {
        let (mut ir, mut field) = a.builder(&mut f);
        assert_eq!(field.get().id(), x.id());
        double(&mut ir, &mut field)?
    };
    assert!(matches!(f.observe(saved), Some(Event::Add { .. })));
    b.with_builder(&mut f, |(mut ir, mut field)| {
        assert_eq!(field.get().id(), input.id());
        double(&mut ir, &mut field)
    })?;
    let mut work = VecDeque::from([b, a]);
    let mut current = work.pop_back().unwrap();
    current.with_builder(&mut f, |(mut ir, mut field)| {
        assert_eq!(field.get().id(), saved);
        double(&mut ir, &mut field)
    })?;
    for _ in 0..std::env::args().nth(1).unwrap().parse::<usize>().unwrap() {
        let [first, second] = current.fork(&mut f)?;
        work.push_back(second);
        current = first;
    }
    work.push_back(current);
    for mut item in work {
        let (mut ir, mut field) = item.builder(&mut f);
        double(&mut ir, &mut field)?;
        item.ret(&mut f)?;
    }
    assert_eq!(f.checks(), 0);
    let trace = f.finish()?;
    audit(&trace);
    println!("{} events, no dynamic operand admission", trace.len());
    Ok(())
}

// Independent check of the emitted trace. Refuse an add, comparison or
// return that uses a value from a different branch or a future event.
fn audit(trace: &[Event]) {
    for (i, event) in trace.iter().enumerate() {
        let check = |mut at: usize, slot: usize| {
            assert!(slot < i);
            let source = match trace[slot] {
                Event::Entry => 0,
                Event::Add { at, .. } | Event::Greater { at, .. } => at,
                _ => panic!("missing definition"),
            };
            while source != at {
                let Event::Child { parent } = trace[at] else {
                    panic!("wrong path")
                };
                assert!(parent < at);
                at = parent;
            }
        };
        match *event {
            Event::Add { at, lhs, rhs } => {
                check(at, lhs);
                check(at, rhs);
            }
            Event::Greater { at, x, .. } | Event::Return { at, value: x } => check(at, x),
            Event::Branch { at, condition, .. } => check(at, condition),
            Event::Entry | Event::Child { .. } => {}
        }
    }
}
