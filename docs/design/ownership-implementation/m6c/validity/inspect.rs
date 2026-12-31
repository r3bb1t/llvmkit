//! Parse and verify in separate steps. No IR execution.
#![forbid(unsafe_code)]
use llvmkit_asmparser::parse_dynamic;
use std::io::{self, Read};
fn main() {
    let mut text = String::new();
    io::stdin().read_to_string(&mut text).unwrap();
    for part in text.split("; case ").skip(1) {
        let (case, ir) = part.split_once('\n').unwrap();
        match parse_dynamic(ir) {
            Err(e) => println!("{case} parse {e:?}"),
            Ok(m) => match m.verify_borrowed() {
                Err(e) => println!("{case} verify {e:?}"),
                Ok(()) => {
                    println!("{case} accepted");
                    eprintln!("; case {case}\n{m}");
                }
            },
        }
    }
}
