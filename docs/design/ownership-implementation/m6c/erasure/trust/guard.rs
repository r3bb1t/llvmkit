// Inserted in an isolated ir_builder.rs. Production would use cfg(test).
// The inventory already gives the public name, operation and private family.
macro_rules! inputs {
    (Floating) => {
        f32
    };
    (FloatTest) => {
        f32
    };
    ($other:ident) => {
        i32
    };
}
macro_rules! guard {
    ($($op:ident $family:ident $name:ident;)+) => {
        pub fn guard() {
            $(
                scope(|b| {
                    let x = b.parameter::<inputs!($family)>();
                    let y = b.parameter::<inputs!($family)>();
                    let result = b.$name(x, y);
                    let Entry::Instruction(row) = &b.entries[result.0] else {
                        panic!("expected insertion")
                    };
                    assert_eq!(b.entries.len(), 3);
                    assert_eq!(row.op, Opcode::$op, "{}", stringify!($name));
                    assert_eq!(row.args, [x.0, y.0], "{}", stringify!($name));
                    assert_eq!(b.recorded, Some((Opcode::$op,[x.0,y.0])), "{}", stringify!($name));
                    assert!(b.independent_check());
                });
            )+
        }
    };
}
operations!(guard);
