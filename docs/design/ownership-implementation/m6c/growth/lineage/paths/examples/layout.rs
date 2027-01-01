//! External layout and operation controls. No production ABI assertions.
#![forbid(unsafe_code)]
use lineage::{AtBlock, Definition, Graph, Label, Plain, Var};
use llvmkit_ir::{DynBrand, IrResult, Module, SsaState, ssa_builder::lab_sizes};
use std::mem::size_of;

fn transferable<T: Send + 'static>() {}

fn main() -> IrResult<()> {
    transferable::<Graph>();
    transferable::<(Label, Var, Definition, AtBlock)>();
    eprintln!(
        "bare {} active {} module {} state {} var {} label {} capture {} admitted {} payloads {:?}",
        size_of::<Plain>(),
        size_of::<Graph>(),
        size_of::<Module<DynBrand>>(),
        size_of::<SsaState<DynBrand>>(),
        size_of::<Var>(),
        size_of::<Label>(),
        size_of::<Definition>(),
        size_of::<AtBlock>(),
        lab_sizes()
    );
    let mode = std::env::args().nth(1).unwrap();
    println!("{}", Plain::measure(&mode)?);
    Ok(())
}
