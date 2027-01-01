//! D7 probe of an existing universal input. No changes to analyses. See UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    DemandedBitsAnalysis, DynBrand, FunctionAnalysisManager, InstructionView, IntValue, IrBuilder,
    IrError, IrResult, Linkage, Module,
};

fn main() -> IrResult<()> {
    let mut left = Module::dynamic("left")?;
    let mut right = Module::dynamic("right")?;
    let mut a = left.layout_token();
    let mut b = right.layout_token();
    let l = a.module();
    let r = b.module();
    let lf = a
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let rf = b
        .globals()
        .add_typed_function::<i64, (i64,), _>("f", Linkage::External)?;
    let x = l.resolve(lf)?;
    let y = r.resolve(rf)?;
    let le = x.append_basic_block(&mut a, "entry")?;
    let re = y.append_basic_block(&mut b, "entry")?;
    let u = IrBuilder::at_end(&mut a, le)?;
    let v = IrBuilder::at_end(&mut b, re)?;
    let ix = u.int_add(x.params().0, 5_i32, "add")?;
    let iy = v.int_add(y.params().0, 5_i64, "add")?;
    u.ret(ix)?;
    // Same index, different width and opposite liveness.
    v.ret(y.params().0)?;
    let foreign: IntValue<'_, i64, DynBrand> = r.resolve(iy)?;
    assert!(matches!(l.resolve(iy), Err(IrError::ForeignValueId)));
    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DemandedBitsAnalysis);
    let query =
        fam.result::<DemandedBitsAnalysis, _>(a.analysis_read(), lf.as_function().as_dyn())?;
    let same = query.demanded_bits(l.resolve(ix)?.as_erased())?;
    let operand = InstructionView::try_from(foreign.as_erased())?
        .classify()
        .operand_occurrences()?
        .next()
        .unwrap();
    assert!(matches!(
        query.operand_demanded_bits(operand),
        Err(IrError::ForeignValueId)
    ));
    let answer = query.demanded_bits(foreign.as_erased())?;
    eprintln!(
        "left {:?}, right {:?}, own mask {}, foreign width {}, foreign mask {}",
        ix,
        iy,
        same.bit_width(),
        foreign.ty().bit_width(),
        answer.bit_width()
    );
    assert_ne!(l.id(), r.id());
    let mut rhs = FunctionAnalysisManager::new();
    rhs.register_pass(DemandedBitsAnalysis);
    let independent =
        rhs.result::<DemandedBitsAnalysis, _>(b.analysis_read(), rf.as_function().as_dyn())?;
    let proper = independent.demanded_bits(foreign.as_erased())?;
    assert!(!query.is_instruction_dead(l.resolve(ix)?.as_erased()));
    assert!(independent.is_instruction_dead(foreign.as_erased()));
    assert!(!query.is_instruction_dead(foreign.as_erased()));
    assert_eq!(proper.bit_width(), foreign.ty().bit_width());
    assert_eq!(answer.bit_width(), same.bit_width());
    assert_ne!(proper.bit_width(), answer.bit_width());
    eprintln!(
        "right module queried independently returned {}",
        proper.bit_width()
    );
    Ok(())
}
