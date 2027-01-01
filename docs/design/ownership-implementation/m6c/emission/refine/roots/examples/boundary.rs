#![forbid(unsafe_code)]
use roots::*;
type Pair = fn(i64, i64) -> i64;
fn render(f: peer::Function, id: &Id<i64>) -> String {
    let Ok(mut m) = f.try_with_entry(|b| {
        let value = b.admit(id)?;
        Ok::<_, Admission>(b.ret(value))
    }) else {
        panic!("test paired the wrong ID")
    };
    m.ir().unwrap()
}
struct Local<P> {
    current: Int<P>,
    increment: Int<P>,
}
impl<P> Local<P> {
    fn step(&mut self, e: Emitter<'_, P>) {
        self.current = peer::add(e, self.current, self.increment);
    }
}
fn main() -> Result<(), Error> {
    let mut left = peer::open()?;
    let mut right = peer::open()?;
    let (mut a, x) = peer::operands(&mut left);
    let (b, y) = peer::operands(&mut right);
    assert!(matches!(
        peer::checked_add(&mut left, &a, &y),
        Err(Admission::ForeignOwner)
    ));
    // Repeatedly leave the local point. IDs must be readmitted on each external call.
    for _ in 0..5 {
        a = peer::checked_add(&mut left, &a, &x).unwrap();
    }
    // One loan for the same work. Check each external ID once.
    let summed = peer::batch(&mut right, &b, &y, 5).unwrap();
    let text = render(left, &a);
    assert_eq!(text, render(right, &summed));
    assert_eq!(text.matches(" = add i64 ").count(), 5);

    // Keep the point throughout the same work, even across unrelated construction.
    let mut owner = Module::new();
    bind_module!(root = &mut owner);
    let mut entry = root.add_function::<Pair>("same")?.entry();
    let (current, increment) = entry.params();
    let mut local = Local { current, increment };
    for _ in 0..5 {
        std::mem::forget(peer::open()?);
        local.step(entry.emitter());
    }
    entry.ret(local.current);
    std::mem::forget(Box::new(root));
    assert_eq!(owner.ir()?, text);
    let mut another = peer::open()?;
    let (fresh, second) = peer::operands(&mut another);
    assert!(matches!(
        peer::batch(&mut another, &a, &second, 1),
        Err(Admission::ForeignOwner)
    ));
    let value = peer::batch(&mut another, &fresh, &second, 5).unwrap();
    assert_eq!(render(another, &value), text);
    println!("; case shared-backend\n{text}");
    Ok(())
}
