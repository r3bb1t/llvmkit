#![forbid(unsafe_code)]
use position_probe::{
    Admission, Available, Event, Function, Guard, Open, ValueId, Writer, make_guard,
};
use std::collections::{HashMap, TryReserveError};
use std::error::Error;
type Test<T> = Result<T, Box<dyn Error>>;
type Word<'p, 'f> = Available<'p, 'f, i64>;
type Saved<'f> = ValueId<'f, i64>;
fn twice<'p, 'f>(w: &mut Writer<'p, 'f>, x: Word<'p, 'f>) -> Result<Word<'p, 'f>, TryReserveError> {
    w.int_add(x, x)
}
fn triple<'p, 'f>(
    w: &mut Writer<'p, 'f>,
    x: Word<'p, 'f>,
) -> Result<Word<'p, 'f>, TryReserveError> {
    let y = twice(w, x)?;
    w.int_add(y, x)
}
struct Lifter<'f> {
    f: Function<'f>,
    todo: HashMap<usize, Open<'f>>,
    regs: HashMap<&'static str, Saved<'f>>,
}
fn make<'f>(guard: Guard<'f>) -> Test<Lifter<'f>> {
    let (f, entry) = Function::new(guard)?;
    let arg = f.arg();
    Ok(Lifter {
        f,
        todo: HashMap::from([(0, entry)]),
        regs: HashMap::from([("rax", arg)]),
    })
}
impl<'f> Lifter<'f> {
    // No position closure, macro, or fresh guard here.
    fn ordinary(mut self, n: usize) -> Test<()> {
        for pc in 0..n {
            let (mut child, label, input) = self.f.block()?;
            let saved = *self.regs.get("rax").ok_or("register absent")?;
            let previous = self.todo.get_mut(&pc).ok_or("block absent")?;
            let mut w = previous.writer(&mut self.f);
            let x = w
                .available(saved)
                .map_err(|_| "unavailable previous value")?;
            let y = triple(&mut w, x)?;
            let sum = w.int_add(x, y)?.id();
            self.regs.insert("rax", sum);
            // Child can already use its typed input. Switch back to the predecessor afterwards.
            let mut cw = child.writer(&mut self.f);
            let p = cw.available(input).map_err(|_| "missing block parameter")?;
            let next = twice(&mut cw, p)?.id();
            let prev = self.todo.remove(&pc).ok_or("lost predecessor")?;
            let mut closing = prev.begin(&mut self.f);
            let outgoing = closing
                .body()
                .available(*self.regs.get("rax").ok_or("missing rax")?)
                .map_err(|_| "resumption failed")?;
            closing.branch(label, outgoing).map_err(|(_, e)| e)?;
            self.todo.insert(pc + 1, child);
            self.regs.insert("rax", next);
        }
        let mut last = self
            .todo
            .remove(&n)
            .ok_or("missing final")?
            .begin(&mut self.f);
        let x = last
            .body()
            .available(*self.regs.get("rax").ok_or("missing result")?)
            .map_err(|_| "missing return value")?;
        last.ret(x).map_err(|(_, e)| e)?;
        assert_eq!(self.f.checks(), 3 * n + 1);
        assert_eq!(self.f.trace().len(), 6 * n + 3);
        assert!(self.todo.is_empty());
        println!(
            "PASS {n} runtime successors, {} events, {} explicit admissions",
            self.f.trace().len(),
            self.f.checks()
        );
        Ok(())
    }
}
fn diamond() -> Test<()> {
    make_guard!(key);
    let (mut f, entry) = Function::new(key)?;
    let (mut left, l, l_in) = f.block()?;
    let (right, r, r_in) = f.block()?;
    let (join, j, j_in) = f.block()?;
    let mut entry = entry.begin(&mut f);
    let arg = entry.body().arg();
    let common = twice(entry.body(), arg)?;
    let root_id = common.id();
    entry.split(l, r, common).map_err(|(_, e)| e)?;
    let mut w = left.writer(&mut f);
    let x = w.available(l_in).map_err(|_| "left param")?;
    let x = twice(&mut w, x)?;
    let saved = x.id();
    let checks = f.checks();
    let before = f.trace().len();
    let mut right = right.begin(&mut f);
    let w = right.body();
    assert_eq!(w.available(saved), Err(Admission::NoEvidence));
    assert_eq!(w.trace().len(), before);
    let root = w
        .available(root_id)
        .map_err(|_| "entry should dominate right")?;
    let rx = w.available(r_in).map_err(|_| "right param")?;
    let value = w.int_add(root, rx)?;
    right.branch(j, value).map_err(|(_, e)| e)?;
    let mut left = left.begin(&mut f);
    let lx = left
        .body()
        .available(saved)
        .map_err(|_| "left resumption")?;
    left.branch(j, lx).map_err(|(_, e)| e)?;
    assert_eq!(f.checks(), checks + 4);
    let mut join = join.begin(&mut f);
    let w = join.body();
    assert_eq!(w.available(saved), Err(Admission::NoEvidence));
    let merged = w.available(j_in).map_err(|_| "join param")?;
    let result = triple(w, merged)?;
    join.ret(result).map_err(|(_, e)| e)?;
    assert!(matches!(f.trace().last(), Some(Event::Ret { .. })));
    println!(
        "PASS diamond: left ID refused at right and join, admitted again at left; common and merged values work"
    );
    Ok(())
}
fn scoped(n: usize) -> Test<()> {
    make_guard!(key);
    let (mut f, mut entry) = Function::new(key)?;
    let id = f.arg();
    let mut w = entry.writer(&mut f);
    let mut current = w.available(id).map_err(|_| "arg")?;
    for _ in 0..n {
        current = triple(&mut w, current)?;
    }
    let snapshot = w.trace().len();
    let saved = w.with_value(current, |inner, x| -> Result<_, TryReserveError> {
        let v = triple(inner, x)?;
        Ok(v.id())
    })?;
    assert_eq!(w.trace().len(), snapshot + 2);
    // Outer proofs stay available because the nested writer can only append at the same end.
    let from_scope = w.with_result(current, |inner, x| twice(inner, x))?;
    let old = w.int_add(current, from_scope)?;
    assert_eq!(w.trace().len(), snapshot + 4);
    let old_id = old.id();
    assert_eq!(f.checks(), 1);
    let mut last = entry.begin(&mut f);
    let w = last.body();
    let x = w.available(saved).map_err(|_| "scoped result")?;
    let y = w.available(old_id).map_err(|_| "ordinary result")?;
    let answer = w.int_add(x, y)?;
    last.ret(answer).map_err(|(_, e)| e)?;
    assert_eq!(f.checks(), 3);
    println!(
        "PASS one admission for {} adds before resumption, ordinary and scoped helpers",
        2 * n + 4
    );
    Ok(())
}
fn main() -> Test<()> {
    diamond()?;
    scoped(1000)?;
    for arg in std::env::args().skip(1) {
        let n = arg.parse()?;
        make_guard!(key);
        make(key)?.ordinary(n)?;
    }
    println!(
        "Bytes on this target: ID {}, Available {}, Guard {}",
        size_of::<Saved<'_>>(),
        size_of::<Word<'_, '_>>(),
        size_of::<Guard<'_>>()
    );
    Ok(())
}
