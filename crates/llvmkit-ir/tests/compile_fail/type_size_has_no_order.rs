//! Mirrors the closing comment of `TEST(VectorTypesTest, CrossComparisons)`:
//! "We can't use ordering comparisons (<,<=,>,>=) between scalable and
//! non-scalable vector sizes." `BitSize` and `ByteSize` both reject `<` with
//! E0369. A caller can compare the known minima or fixed quantities explicitly.

use llvmkit_ir::{BitSize, ByteSize};

fn main() {
    let _ = BitSize::fixed(64) < BitSize::scalable(64);
    let _ = ByteSize::fixed(8) < ByteSize::scalable(8);
}
