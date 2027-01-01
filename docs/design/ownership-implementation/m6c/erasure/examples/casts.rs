//! Signature adapter over the existing implementation. See UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    ConstantFolder, DynBrand, FloatDyn, FloatValue, FloatValueId, IntDyn, IntType, IntValue,
    IntValueId, IrBuilder, IrError, IrResult, Linkage, Module, PointerValueId, PositionedAtEnd,
    Space, StaticIntWidth,
};
type Block<'k, 'm> = IrBuilder<'k, 'm, DynBrand, ConstantFolder, PositionedAtEnd, i32>;
type Int<W> = IntValueId<W, DynBrand>;
type Ptr<const A: u32> = PointerValueId<Space<A>, DynBrand>;

// The old builder loses D. Its extra checks and conversions remain real.
fn checked_trunc<'m, D: StaticIntWidth>(
    b: &Block<'_, 'm>,
    x: Int<IntDyn>,
    to: IntType<'m, D, DynBrand>,
) -> IrResult<Int<D>>
where
    IntValue<'m, D, DynBrand>: TryFrom<IntValue<'m, IntDyn, DynBrand>, Error = IrError>,
{
    let raw = b.trunc_dyn(x, to.as_dyn(), "narrow")?;
    Ok(IntValue::<'m, D, DynBrand>::try_from(b.resolve(raw)?)?.id())
}

fn static_trunc<'m, S: StaticIntWidth, D: StaticIntWidth>(
    b: &Block<'_, 'm>,
    x: Int<S>,
    to: IntType<'m, D, DynBrand>,
) -> IrResult<Int<D>>
where
    IntValue<'m, D, DynBrand>: TryFrom<IntValue<'m, IntDyn, DynBrand>, Error = IrError>,
{
    const {
        assert!(
            S::STATIC_BITS > D::STATIC_BITS,
            "trunc requires fewer destination bits"
        );
    }
    checked_trunc(b, x.as_dyn(), to)
}

fn to_single<'m>(
    b: &Block<'_, 'm>,
    x: FloatValueId<FloatDyn, DynBrand>,
    m: &'m Module<DynBrand>,
) -> IrResult<FloatValueId<f32, DynBrand>> {
    let id = b.fp_trunc_dyn(x, m.f32_type().as_dyn(), "single")?;
    let one: FloatValue<'_, f32, _> = b.resolve(id)?.try_into()?;
    Ok(one.id())
}

fn change_space<'m, const A: u32, const B: u32>(
    b: &Block<'_, 'm>,
    x: Ptr<A>,
    to: llvmkit_ir::PointerType<'m, Space<B>, DynBrand>,
) -> IrResult<Ptr<B>> {
    const {
        assert!(A != B, "addrspacecast requires distinct address spaces");
    }
    b.addrspace_cast(x, to, "changed")
}

// Type equality can be checked even when ordering arbitrary consts cannot.
// Local only. Both operand families are sealed by the underlying crate.
trait Bits {
    type Width;
}
impl<const N: u32> Bits for llvmkit_ir::Width<N> {
    type Width = Self;
}
impl Bits for i32 {
    type Width = llvmkit_ir::Width<32>;
}
impl Bits for i64 {
    type Width = llvmkit_ir::Width<64>;
}
impl Bits for f32 {
    type Width = llvmkit_ir::Width<32>;
}
impl Bits for f64 {
    type Width = llvmkit_ir::Width<64>;
}

fn reinterpret<'m, S, D>(
    b: &Block<'_, 'm>,
    x: Int<S>,
    to: llvmkit_ir::FloatType<'m, D, DynBrand>,
) -> IrResult<FloatValueId<D, DynBrand>>
where
    S: StaticIntWidth + Bits,
    D: llvmkit_ir::StaticFloatKind + Bits<Width = S::Width>,
{
    b.bitcast_int_to_fp(x, to, "fp")
}

fn main() -> IrResult<()> {
    let mut module = Module::dynamic("casts")?;
    {
        let mut key = module.layout_token();
        let m = key.module();
        let f = key
            .globals()
            .add_typed_function::<i32, (i64, f64), _>("casts", Linkage::External)?;
        let f = m.resolve(f)?;
        let (integer, float) = f.params();
        let entry = f.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::at_end(&mut key, entry)?;
        let x = integer.id();
        let y = float.id();

        let narrow = b.trunc(x, m.i32_type(), "standard")?;
        let small = checked_trunc(&b, x.as_dyn(), m.i8_type())?;
        let exact = static_trunc(&b, x, m.int_type_n::<37>())?;
        let low = static_trunc(&b, exact, m.i32_type())?;
        let single = to_single(&b, y.as_dyn(), m)?;
        let standard = b.fp_trunc(y, m.f32_type(), "standard_fp")?;
        let bits = b.bitcast_fp_to_int(single, m.i32_type(), "bits")?;
        let float_bits = reinterpret(&b, narrow, m.f32_type())?;
        let arbitrary = static_trunc(&b, x, m.int_type_n::<32>())?;
        let _also = reinterpret(&b, arbitrary, m.f32_type())?;
        let _wide = b.fp_ext(standard, m.f64_type(), "wide")?;
        let _known = b.fp_to_ui(float_bits.as_dyn(), m.i32_type(), "known")?;
        let p = b.int_to_ptr(x, m.ptr_type_in::<3>(), "p")?;
        let a = m.ptr_type_in::<3>().as_type();
        let z = m.ptr_type_in::<5>().as_type();
        assert!(!llvmkit_ir::cast_is_valid(
            llvmkit_ir::CastOpcode::AddrSpaceCast,
            a,
            a
        ));
        assert!(llvmkit_ir::cast_is_valid(
            llvmkit_ir::CastOpcode::AddrSpaceCast,
            a,
            z
        ));
        let changed = change_space(&b, p, m.ptr_type_in::<5>())?;
        let _address = b.ptr_to_int(changed, m.i64_type(), "address")?;
        let byte = b.zext(small, m.i32_type(), "byte")?;
        let sum = b.int_add(low, byte, "sum")?;
        let result = b.int_xor(sum, bits, "result")?;
        assert!(matches!(
            checked_trunc(&b, small.as_dyn(), m.i8_type()),
            Err(IrError::OperandWidthMismatch { .. })
        ));
        b.ret(result)?;
    }
    println!("; case casts\n{}", module.verify()?);
    Ok(())
}
