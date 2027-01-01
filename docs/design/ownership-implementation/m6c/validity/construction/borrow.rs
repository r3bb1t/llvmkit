//! Control based on the predecessor-free entry and terminator rule.
//! A writable loan can disappear. Each output below is owner state.
#![forbid(unsafe_code)]
use std::{
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
};
#[derive(Default, Debug, PartialEq)]
struct Parent {
    added: bool,
    returned: bool,
    drops: u8,
}
struct Writer<'m>(&'m mut Parent);
impl Drop for Writer<'_> {
    fn drop(&mut self) {
        self.0.drops += 1
    }
}
impl Writer<'_> {
    fn add(&mut self) {
        self.0.added = true
    }
    fn ret(self) {
        self.0.returned = true;
    }
}
fn build(m: &mut Parent, case: u8) {
    let mut w = Writer(m);
    w.add();
    match case {
        0 => w.ret(),
        1 => return,
        2 => mem::forget(w),
        3 => std::panic::panic_any(33_u32),
        _ => {
            let _kept = mem::ManuallyDrop::new(w);
        }
    }
}
fn main() {
    for case in 0..5 {
        let mut module = Parent::default();
        let result = catch_unwind(AssertUnwindSafe(|| build(&mut module, case)));
        if case == 3 {
            assert_eq!(result.unwrap_err().downcast_ref::<u32>(), Some(&33));
        } else {
            result.unwrap();
        }
        assert!(module.added);
        assert_eq!(module.returned, case == 0);
        assert_eq!(module.drops, u8::from(!matches!(case, 2 | 4)));
        println!("{case} {module:?}");
    }
}
