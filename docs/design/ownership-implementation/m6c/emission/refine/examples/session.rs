//! Retain the result of an operation across ordinary and scoped visits.
#![forbid(unsafe_code)]
use refine::*;
type Pair = fn(i64, i64) -> i64;
#[derive(Default)]
struct State {
    sum: Option<Id<i64>>,
}
impl State {
    fn record(&mut self, sum: Id<i64>) {
        self.sum = Some(sum);
    }
}
fn main() {
    let mut first = Storage::default();
    let mut second = Storage::default();
    let mut cx = Context::try_current().unwrap();
    let mut state = State::default();
    let constant;
    {
        let (mut a, mut b) = cx.split();
        let mut left = first
            .module()
            .unwrap()
            .add_function::<Pair>("mix")
            .unwrap()
            .entry(&mut a);
        let mut right = second
            .module()
            .unwrap()
            .add_function::<Pair>("mix")
            .unwrap()
            .entry(&mut b);
        let (x, y) = left.params();
        let sum = left.int_add(x, y);
        state.record(left.id(sum));
        let folded = left.int_mul(6i64, 7i64);
        constant = left.id(folded);
        let (x, y) = right.params();
        let local = right.int_add(x, y);
        assert!(matches!(
            right.admit(state.sum.as_ref().unwrap()),
            Err(Admission::ForeignOwner)
        ));
        assert!(matches!(
            right.admit(&constant),
            Err(Admission::ForeignOwner)
        ));
        let m = right.ret(local);
        println!("; case other-owner\n{}", m.ir());
        // Simulate a lost writer without relying on Drop for correctness.
        let _abandoned = std::mem::ManuallyDrop::new(left);
    }
    assert!(matches!(first.module(), Err(Error::Incomplete)));
    let m = first.resume::<Pair>().unwrap().with_entry(|mut entry| {
        let saved = entry.admit(state.sum.as_ref().unwrap()).unwrap();
        let total = entry.int_mul(saved, 2i64);
        entry.ret(total)
    });
    let f = m.add_function::<Pair>("later").unwrap();
    let mut b = f.entry(&mut cx);
    assert!(matches!(
        b.admit(state.sum.as_ref().unwrap()),
        Err(Admission::WrongFunction)
    ));
    let c = b.admit(&constant).unwrap();
    assert_eq!(c.as_constant_int(), Some(42));
    let result = b.int_add(b.params().0, c);
    let text = b.ret(result).ir();
    assert!(text.contains("mul i64 %v0, 2"));
    assert!(text.contains("add i64 %x, 42"));
    println!("; case persisted\n{text}");
}
