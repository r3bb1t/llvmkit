//! Separate validators from checks on the original request.
use catalog::{Hook, Opcode, Property, Type, Wrap, scope};

fn main() {
    scope(|b| {
        let x = b.parameter::<i32>();
        let y = b.parameter::<i32>();
        let sum = b.int_add(x, y);
        let hook = b.last_hook();
        let wrapped = b.int_add_with(x, y, Wrap { nsw: true });
        let cmp = b.int_eq(sum, x);
        let a = b.observe(sum).unwrap();
        let c = b.observe(cmp).unwrap();
        let w = b.observe(wrapped).unwrap();
        let request = a.opcode == Opcode::Add
            && hook == Some(Hook::NoWrap)
            && w.flags == Property::Wrap
            && c.result == Type::I1
            && b.occurrences(y) == 2;
        println!("{} {} {}", b.shared_check(), b.independent_check(), request);
    });
}
