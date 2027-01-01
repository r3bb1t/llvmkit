//! External regression control. The rejected layouts cannot request memory.
#![forbid(unsafe_code)]
use llvmkit_ir::{ShuffleMaskElem, create_interleave_mask, create_replicated_mask};
use std::alloc::Layout;
use std::hint::black_box;

fn main() {
    let a = black_box(u32::MAX);
    let b = black_box(u32::MAX);
    let count = u64::from(a) * u64::from(b);
    let n = usize::try_from(count).unwrap();
    assert!(Layout::array::<ShuffleMaskElem>(n).is_err());
    match std::env::args().nth(1).as_deref() {
        Some("replicate") => {
            black_box(create_replicated_mask(a, b));
        }
        Some("interleave") => {
            black_box(create_interleave_mask(a, b));
        }
        _ => panic!("missing case"),
    }
}
