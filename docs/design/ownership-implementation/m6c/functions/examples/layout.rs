//! Illustrative layouts, not an ABI guarantee or a total allocation counter.
#![forbid(unsafe_code)]
use bodies::{Active, Block, Body, Bound, Local, Point, Publisher, Symbol, Target, Unit, Word};
use llvmkit_ir::{DynBrand as B, IntValueId, IrResult, LayoutToken, Module, SsaState};
use std::mem::size_of;

fn movable<T: Send + 'static>() {}

fn main() -> IrResult<()> {
    movable::<Unit>();
    movable::<Unit<Active>>();
    movable::<(Body, Symbol)>();
    type State = SsaState<B>;
    macro_rules! report {
        ($($ty:ty),+) => {$(println!("{} {}",stringify!($ty),size_of::<$ty>());)+}
    }
    report!(Module<B>,Unit,Unit<Active>,Active,State,Symbol,Body,Option<State>,
        Option<Box<State>>, (Symbol,Option<State>), (Symbol,Option<Box<State>>),
        Bound,Publisher,LayoutToken<B>,Local,Point,Block,Target,IntValueId<i32,B>,Word);
    assert_eq!(size_of::<Module<B>>(), size_of::<Unit>());
    assert_eq!(size_of::<Word>(), size_of::<IntValueId<i32, B>>());
    let mut plain = Unit::new()?;
    let functions = (0..256)
        .map(|i| plain.declare(&format!("f{i}")))
        .collect::<IrResult<Vec<_>>>()?;
    let mut unit = plain.with_ssa();
    assert_eq!(unit.rows().1, 0);
    for &f in &functions {
        unit.attach(f)?;
        let (used, reserved, stride) = unit.rows();
        if matches!(used, 1 | 2 | 4 | 5 | 16 | 64 | 256) {
            println!(
                "rows {used} stride {stride} reserved {reserved} bytes {}",
                reserved * stride
            );
        }
    }
    Ok(())
}
