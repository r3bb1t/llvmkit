use catalog::{
    Builder, Disjoint, Exact, Family, Fast, Hook, Integer, Opcode, Operand, Property, Sign, Type,
    Wrap, scope,
};

fn twice<'g, T: Integer>(b: &mut Builder<'g>, x: Operand<'g, T>) -> Operand<'g, T> {
    b.int_add(x, x)
}

fn main() {
    scope(|b| {
        let x = b.parameter::<i32>();
        let y = b.parameter::<i32>();
        let f = b.parameter::<f32>();
        let sum = b.int_add(x, y);
        let test = b.int_eq(sum, x);
        let _again = twice(b, y);
        let obs = b.observe(test).unwrap();
        assert_eq!(obs.opcode, Opcode::ICmp);
        assert_eq!(obs.result, Type::I1);
        assert_eq!(obs.family, Family::Integer);
        assert_eq!(b.occurrences(y), 3);
        let wrap = b.int_add_with(x, y, Wrap { nsw: true });
        assert_eq!(b.last_hook(), Some(Hook::NoWrap));
        assert_eq!(b.observe(wrap).unwrap().flags, Property::Wrap);
        let _q = b.udiv_with(x, y, Exact { exact: true });
        assert_eq!(b.last_hook(), Some(Hook::Exact));
        let _or = b.or_with(x, y, Disjoint { disjoint: true });
        assert_eq!(b.last_hook(), Some(Hook::Plain));
        let _cmp = b.int_eq_with(x, y, Sign { samesign: true });
        assert_eq!(b.last_hook(), Some(Hook::Cmp));
        let _fp = b.fp_add_with(f, f, Fast { nnan: true });
        assert_eq!(b.last_hook(), Some(Hook::FastMath));
        assert!(b.shared_check() && b.independent_check());
    });
}
