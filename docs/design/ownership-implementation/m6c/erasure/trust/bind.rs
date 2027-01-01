// Inserted in a copy of ir_builder.rs before its impl.
// Only supports the regular handwritten forwarders of this experiment.
macro_rules! expected {
    ($($op:ident $family:ident $name:ident;)+) => {
        mod method {
            $(
                pub(super) mod $name {
                    pub(crate) type Selected = crate::instruction::$op;
                }
            )+
        }
    };
}
operations!(expected);

// Capture the original method token for navigation. Reject any other call.
macro_rules! emitter_only {
    (emit) => {};
}

macro_rules! bind {
    ($(
        $(#[$attr:meta])*
        pub fn $name:ident<$ty:ident: $bound:ident> $params:tt -> $out:ty {
            $b:ident.$call:ident::<$op:ident, $t:ident> $args:tt
        }
    )+) => {
        $(
            $(#[$attr])*
            pub fn $name<$ty: $bound> $params -> $out {
                let _: method::$name::Selected = $op;
                emitter_only!($call);
                $b.$call::<$op, $t> $args
            }
        )+
    };
}
