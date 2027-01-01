//! Run one intentionally bad control per process. No catching in the controls.
#![forbid(unsafe_code)]
use std::cell::RefCell;
use std::hint::black_box;

fn main() {
    let v = RefCell::new(1);
    let arg = std::env::args().nth(1).unwrap();
    match arg.as_str() {
        "capacity" => {
            black_box(controls::capacity(usize::MAX));
        }
        "overflow" => {
            black_box(controls::overflow(usize::MAX));
        }
        "divide" => {
            black_box(controls::divide(i32::MIN, -1));
        }
        "index" => {
            black_box(controls::indirect_index(&[], 0));
        }
        "borrow" => {
            let _loan = v.borrow_mut();
            black_box(controls::reborrow(&v));
        }
        "drop" => {
            let _loan = v.borrow();
            controls::destructor(&v);
        }
        "callback" => {
            controls::callback(|| panic!("user callback"));
        }
        "conversion" => {
            controls::conversion(256);
        }
        "assertion" => controls::assertion(false),
        "admitted" => {
            assert!(Vec::<u8>::new().try_reserve(usize::MAX).is_err());
            assert_eq!(controls::admitted(&[], 0), None);
            assert_eq!(controls::admitted(&[i32::MAX], 0), None);
            assert_eq!(controls::proven(usize::MAX), usize::MAX);
            assert_eq!(controls::admitted(&[42], 0), Some(43));
            assert_eq!(controls::proven(1), 2);
        }
        _ => panic!("missing test"),
    }
}
