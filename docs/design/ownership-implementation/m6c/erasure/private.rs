//! Rust-only counterexample. An unnameable supertrait can still expose a method.
#![forbid(unsafe_code)]
mod private {
    pub trait Seal {
        fn raw(self) -> u64;
    }
    impl Seal for i64 {
        fn raw(self) -> u64 {
            self.unsigned_abs()
        }
    }
}
pub trait Public: private::Seal + Sized {}
impl Public for i64 {}
