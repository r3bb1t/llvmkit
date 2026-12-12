//! llvmkit-specific D2 and D7 construction boundary for availability proofs.
use llvmkit_ir::{Available, DynBrand, IntValueId};
use std::marker::PhantomData;

fn forge(id: IntValueId<i32, DynBrand>) -> Available<'static, IntValueId<i32, DynBrand>> {
    Available {
        id,
        point: PhantomData,
    }
}

fn main() {}
