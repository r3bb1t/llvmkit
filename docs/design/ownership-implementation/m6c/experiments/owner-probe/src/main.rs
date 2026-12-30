#![forbid(unsafe_code)]
use owner_probe::{Arithmetic, Event, Function, Guard, Label, Open, Value, make_guard};
use std::collections::{HashMap, TryReserveError};
use std::error::Error;

type Test<T> = Result<T, Box<dyn Error>>;
type Word<'f> = Value<'f, i64>;
type Address = usize;
struct Lifter<'f> {
    function: Function<'f, i64>,
    pending: HashMap<Address, Open<'f>>,
    registers: HashMap<&'static str, Word<'f>>,
}

fn make<'f>(guard: Guard<'f>) -> Test<Lifter<'f>> {
    let (function, entry) = Function::new(guard)?;
    let argument = function.arg();
    Ok(Lifter {
        function,
        pending: HashMap::from([(0, entry)]),
        registers: HashMap::from([("rax", argument)]),
    })
}
fn twice<'f>(w: &mut Arithmetic<'_, 'f>, x: Word<'f>) -> Result<Word<'f>, TryReserveError> {
    w.int_add(x, x)
}
fn arithmetic_helper<'f>(
    w: &mut Arithmetic<'_, 'f>,
    x: Word<'f>,
) -> Result<Word<'f>, TryReserveError> {
    let intermediate = twice(w, x)?;
    w.int_add(intermediate, x)
}
impl<'f> Lifter<'f> {
    fn discover(&mut self, pc: Address) -> Test<(Label<'f, i64>, Word<'f>)> {
        let (open, label, incoming) = self.function.block()?;
        self.pending.insert(pc, open);
        Ok((label, incoming))
    }
    fn take(&mut self, pc: Address) -> Test<Open<'f>> {
        Ok(self.pending.remove(&pc).ok_or("missing block")?)
    }
    fn step(&mut self, pc: Address, next: Address) -> Test<()> {
        let (dest, incoming) = self.discover(next)?;
        let x = *self.registers.get("rax").ok_or("missing rax")?;
        // Loan A. Two immediate emissions in a nested ordinary helper.
        let a = self.pending.get_mut(&pc).ok_or("missing source")?;
        let prior = self.function.events().len();
        let sum = arithmetic_helper(&mut a.writer(&mut self.function), x)?;
        self.registers.insert("rax", sum);
        assert_eq!(self.function.events().len(), prior + 2);
        // Loan B. This block uses its own typed parameter. Its predecessor is connected later.
        let b = self.pending.get_mut(&next).ok_or("missing target")?;
        let local = twice(&mut b.writer(&mut self.function), incoming)?;
        // Loan A again, first scoped and then ordinary, retaining an ID across both.
        let old = *self.registers.get("rax").ok_or("missing rax")?;
        let a = self.pending.get_mut(&pc).ok_or("missing source")?;
        let saved = a.with_writer(&mut self.function, |w| twice(w, old))?;
        let outgoing = a.writer(&mut self.function).int_add(saved, old)?;
        let a = self.take(pc)?;
        a.branch(&mut self.function)
            .to(dest, outgoing)
            .map_err(|(_, err)| err)?;
        self.registers.insert("rax", local);
        Ok(())
    }
    fn run(mut self, count: usize) -> Test<usize> {
        for pc in 0..count {
            self.step(pc, pc + 1)?;
        }
        let ret = self.take(count)?;
        let value = *self.registers.get("rax").ok_or("missing rax")?;
        ret.returning(&mut self.function)
            .value(value)
            .map_err(|(_, err)| err)?;
        assert!(self.pending.is_empty());
        let events = self.function.events();
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, Event::Add { .. }))
                .count(),
            5 * count
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, Event::Branch { .. }))
                .count(),
            count
        );
        assert_eq!(events.len(), 3 + 7 * count);
        Ok(events.len())
    }
}
fn unrelated_constraints() -> Test<()> {
    make_guard!(key);
    let (mut f, mut entry) = Function::<bool>::new(key)?;
    let (next, label, param) = f.block::<i32>()?;
    let arg = f.arg();
    let _wide = arithmetic_helper(&mut entry.writer(&mut f), arg)?;
    let narrow = f.constant32(3)?;
    entry
        .branch(&mut f)
        .to(label, narrow)
        .map_err(|(_, err)| err)?;
    let mut next = next;
    let _narrow = next.writer(&mut f).int_add(param, param)?;
    let yes = f.flag(true)?;
    next.returning(&mut f).value(yes).map_err(|(_, err)| err)?;
    Ok(())
}
fn ordinary_only() -> Test<()> {
    make_guard!(first);
    make_guard!(second);
    let mut a = make(first)?;
    let mut b = make(second)?;
    let mut block_a = a.take(0)?;
    let mut block_b = b.take(0)?;
    let x = a.function.arg();
    let y = b.function.arg();
    let saved = twice(&mut block_a.writer(&mut a.function), x)?;
    let other = twice(&mut block_b.writer(&mut b.function), y)?;
    let result = arithmetic_helper(&mut block_a.writer(&mut a.function), saved)?;
    block_a
        .returning(&mut a.function)
        .value(result)
        .map_err(|(_, err)| err)?;
    block_b
        .returning(&mut b.function)
        .value(other)
        .map_err(|(_, err)| err)?;
    assert_eq!(a.function.events().len(), 6);
    assert_eq!(b.function.events().len(), 4);
    Ok(())
}
fn main() -> Test<()> {
    ordinary_only()?;
    unrelated_constraints()?;
    println!("PASS two live lifters from one factory, ordinary helpers only");
    println!("PASS independent i64 arithmetic, i32 branch input, bool return");
    for arg in std::env::args().skip(1) {
        let n = arg.parse::<usize>()?;
        make_guard!(key);
        let count = make(key)?.run(n)?;
        println!("PASS {n} discovered successors, {count} trace events");
    }
    println!(
        "Bytes on this target: owner {}, open {}, label {}, typed value {}, usize {}",
        size_of::<Guard<'_>>(),
        size_of::<Open<'_>>(),
        size_of::<Label<'_, i64>>(),
        size_of::<Word<'_>>(),
        size_of::<usize>()
    );
    Ok(())
}
