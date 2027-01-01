//! Production comparison. One deliberately unsound custom rule. See UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    BinaryOpcode, ConstantFolder, DynBrand, FoldWriter, IntValue, IntWidth, IrBuilder,
    IrBuilderFolder, IrResult, Linkage, Module, OverflowFlags,
};

struct AlwaysLeft;

impl<'m> IrBuilderFolder<'m, DynBrand> for AlwaysLeft {
    fn fold_int_bin_op_no_wrap<W: IntWidth>(
        &self,
        _: FoldWriter<'_, DynBrand>,
        _: BinaryOpcode,
        left: IntValue<'m, W, DynBrand>,
        _: IntValue<'m, W, DynBrand>,
        _: OverflowFlags,
    ) -> IrResult<Option<IntValue<'m, W, DynBrand>>> {
        Ok(Some(left))
    }
}

fn sample(
    case: &str,
    folder: impl for<'m> IrBuilderFolder<'m, DynBrand>,
    step: i8,
    misroute: bool,
    reused: bool,
) -> IrResult<()> {
    let mut module = Module::dynamic("issuer")?;
    {
        let mut key = module.layout_token();
        let m = key.module();
        let f = key
            .globals()
            .add_typed_function::<i8, (i64, i8), _>("low_plus", Linkage::External)?;
        let f = m.resolve(f)?;
        let (source, other) = f.params();
        let entry = f.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::with_folder(&mut key, folder).try_position_at_end(entry)?;
        let low = b.trunc(source, m.i8_type(), "low")?;
        let sum = b.int_add(low, step, "sum")?;
        assert_eq!(sum == low, reused);
        let returned = if misroute { other.id() } else { sum };
        b.ret(returned)?;
        assert_eq!(m.resolve(sum)?.id(), sum);
    }
    println!("; case {case}\n{}", module.verify()?);
    Ok(())
}

fn main() -> IrResult<()> {
    sample("addition", ConstantFolder, 1, false, false)?;
    sample("misroute", ConstantFolder, 1, true, false)?;
    sample("legal_reuse", AlwaysLeft, 0, false, true)?;
    sample("bad_rule", AlwaysLeft, 1, false, true)
}
