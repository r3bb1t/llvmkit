//! Separate LLVMKit oracle for emitted text. Never executes IR.
#![forbid(unsafe_code)]
use llvmkit_asmparser::parse_dynamic;
use std::io::{self, Read};
fn main() {
    let mut text = String::new();
    io::stdin().read_to_string(&mut text).unwrap();
    let mut n = 0u32;
    for chunk in text.split("; case ").skip(1) {
        let (label, ir) = chunk.split_once('\n').unwrap();
        let m = parse_dynamic(ir).unwrap_or_else(|e| panic!("{label} {e:?}\n{ir}"));
        m.verify_borrowed()
            .unwrap_or_else(|e| panic!("{label} {e:?}\n{ir}"));
        n += 1;
    }
    println!("Parsed and verified {n} modules");
}
