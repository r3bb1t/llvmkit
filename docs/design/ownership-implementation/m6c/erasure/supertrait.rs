//! External caller of private.rs, without importing the supertrait.
#![forbid(unsafe_code)]
fn leak<T: issuer::Public>(x: T) -> u64 {
    x.raw()
}
fn main() {
    assert_eq!(leak(-1_i64), 1)
}
