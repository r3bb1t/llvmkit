#![forbid(unsafe_code)]
//! Copied to build.rs in the OUT_DIR variant only.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=ops.def");
    let mut names = String::new();
    let mut items = String::new();
    let mut cases = String::new();
    let mut methods = String::new();
    for line in include_str!("ops.def").lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        let &[op, family, name, bound, result] = fields.as_slice() else {
            panic!("bad experiment row {line}")
        };
        names += &format!("{op},\n");
        items += &format!(
            "pub(crate) struct {op};\nimpl sealed::Known for {op} {{}}\n\
            impl Operation for {op} {{type Class={family};const CODE:Opcode=Opcode::{op};}}\n"
        );
        cases += &format!("Self::{op} => <{op} as Operation>::Class::CONTRACT,\n");
        methods += &format!(
            "/// Emit {op} with matching operands.\n\
             pub fn {name}<T: {bound}>(&mut self, x: Operand<'g,T>, y: Operand<'g,T>) -> Operand<'g,{result}> {{\n\
             self.emit::<{op},T>(x,y,Default::default())\n}}\n"
        );
    }
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(
        dir.join("instruction.rs"),
        format!(
            "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\n\
            pub enum Opcode {{\n{names}}}\n{items}\n\
            impl Opcode {{pub(crate) fn contract(self)->Contract {{match self {{\n{cases}}}}}}}\n"
        ),
    )
    .unwrap();
    fs::write(
        dir.join("methods.rs"),
        format!("impl<'g> Builder<'g> {{\n{methods}}}\n"),
    )
    .unwrap();
}
