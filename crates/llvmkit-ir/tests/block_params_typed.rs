//! Typed block-parameter schema (`append_block_typed`): a block declared with
//! a [`FunctionParamList`]-shaped parameter tuple is stamped with that tuple as
//! its `Params` marker and hands back *typed* parameter handles sourced from the
//! block's leading head-phis — the block-argument analog of a typed function's
//! `params()`. The erased [`IrBuilder::append_block_with_params`] keeps
//! producing the parameter-erased `Vec<Value>` form, unchanged.

use llvmkit_ir::{
    BasicBlock, BasicBlockLabel, BlockId, BlockParamsDyn, FloatValue, IntValue, IrBuilder, IrError,
    IrStruct, Linkage, PointerValue, Ptr, ReadOnly, Space, Unterminated, Value, module_new,
};

/// `append_block_typed::<(i32, Ptr)>` returns a `BasicBlock<…, (i32, Ptr)>` and
/// a typed `(IntValue<'_, i32>, PointerValue<'_>)` tuple. The explicit binding
/// annotation is the compile-time assertion that the block carries the tuple as
/// its `Params` marker and the handles are the schema's per-position `Value`
/// types; the runtime `ty()` checks (and the printed head-phis) prove those
/// handles are the block's leading head-phis, typed i32 / ptr in order.
#[test]
fn append_block_typed_yields_typed_params_from_head_phis() -> Result<(), IrError> {
    let mut module = module_new!("block_params_typed")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?
        .as_function();

    let b = IrBuilder::new_for::<()>(&mut key);

    // Compile-time assertion: the returned block is stamped with the
    // `(i32, Ptr)` schema and the values are that schema's typed handles.
    // Split into per-binding annotations so each named type stays simple.
    let (head, params) = b.append_block_typed::<(i32, Ptr), _, _>(m.resolve(f)?, "head")?;
    let head: BasicBlock<'_, (), Unterminated, _, (i32, Ptr)> = head;
    let (p0, p1): (
        IntValue<'_, i32, _>,
        PointerValue<'_, llvmkit_ir::Space<0>, _>,
    ) = params;

    // Runtime: each handle's IR type matches its schema position, and both
    // are sourced from the freshly built head-phis.
    assert_eq!(p0.as_erased().ty(), i32_ty.as_type());
    assert_eq!(p1.as_erased().ty(), ptr_ty.as_type());

    // Compile-time assertion: the typed block's id threads `Params`, so a
    // typed branch target keeps its `(i32, Ptr)` promise, and viewing it
    // hands back the equally typed label.
    let id: BlockId<(), _, (i32, Ptr)> = head.id();
    let label: BasicBlockLabel<'_, (), _, (i32, Ptr)> = m.resolve(id)?;
    assert_eq!(label.to_erased().name().as_deref(), Some("head"));

    // The parameters are the block's *leading head-phis*: they print as
    // `phi i32` / `phi ptr` at the block head, in declaration order.
    let text = format!("{m}");
    let i32_pos = text.find("phi i32").expect("i32 head-phi printed");
    let ptr_pos = text.find("phi ptr").expect("ptr head-phi printed");
    assert!(
        i32_pos < ptr_pos,
        "head-phis must print in schema order (i32 before ptr), got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific. Exercise the widest signature tuple through typed
/// construction, branch seeding, and a fresh verified label.
#[test]
fn wide_typed_block_parameters_survive_id_resolution_and_branching() -> Result<(), IrError> {
    #[derive(IrStruct)]
    #[allow(dead_code)]
    struct Packet {
        count: i32,
    }

    type Params = (
        i32,
        i32,
        i32,
        i32,
        i32,
        i32,
        i32,
        i32,
        i32,
        i32,
        i32,
        i32,
        i64,
        Ptr<3>,
        f32,
        Packet,
    );

    let mut module = module_new!("wide_block_parameters")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let function = key
        .globals()
        .add_typed_function::<(), (Packet,), _>("f", Linkage::External)?;
    let (packet,) = ir.resolve(function)?.params();
    let function = ir.resolve(function.as_function())?;
    let entry = function.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::new_for::<()>(&mut key);
    let (head, params) = builder.append_block_typed::<Params, _, _>(function, "head")?;
    let head: BasicBlock<'_, (), Unterminated, _, Params> = head;
    let integer: IntValue<'_, i64, _> = params.12;
    let pointer: PointerValue<'_, Space<3>, _> = params.13;
    let float: FloatValue<'_, f32, _> = params.14;
    let aggregate: PacketValue<'_, _> = params.15;
    assert_eq!(integer.ty(), ir.i64_type());
    assert_eq!(pointer.ty(), ir.ptr_type_in::<3>());
    assert_eq!(float.ty(), ir.f32_type());
    assert_eq!(aggregate.as_erased().ty(), packet.as_erased().ty());

    let id: BlockId<(), _, Params> = head.id();
    let label: BasicBlockLabel<'_, (), _, Params> = ir.resolve(id)?;
    let edge = label.call((
        0i32,
        1i32,
        2i32,
        3i32,
        4i32,
        5i32,
        6i32,
        7i32,
        8i32,
        9i32,
        10i32,
        11i32,
        17i64,
        ir.ptr_type_in::<3>().const_null(),
        1f32,
        packet,
    ));
    builder.try_position_at_end(entry)?.br_call(edge)?;
    IrBuilder::at_end(&mut key, head)?.ret_void()?;

    let module = module.verify()?;
    let label: BasicBlockLabel<'_, (), _, Params, ReadOnly> = module.resolve(id)?;
    assert_eq!(label.id(), id);
    let text = module.to_string();
    assert_eq!(text.matches(" = phi ").count(), 16);
    assert!(text.contains("phi i64 [ 17, %entry ]"));
    assert!(text.contains("phi ptr addrspace(3) [ null, %entry ]"));
    assert!(text.contains("phi %Packet [ %0, %entry ]"));
    Ok(())
}

/// The typed constructor is additive: the erased
/// [`IrBuilder::append_block_with_params`] still returns the parameter-erased
/// block (`Params` defaulting to [`BlockParamsDyn`]) paired with a
/// `Vec<Value>` of untyped head-phi results — unchanged by this slice.
#[test]
fn append_block_with_params_stays_erased() -> Result<(), IrError> {
    let mut module = module_new!("block_params_erased")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?
        .as_function();

    let b = IrBuilder::new_for::<()>(&mut key);

    // Compile-time assertion: the erased sibling yields a `BlockParamsDyn`
    // block and an untyped `Vec<Value>`, exactly as before.
    let (erased, params): (
        BasicBlock<'_, (), Unterminated, _, BlockParamsDyn>,
        Vec<Value<'_, _>>,
    ) = b.append_block_with_params(m.resolve(f)?, &[i32_ty.as_type()], "erased")?;

    assert_eq!(params.len(), 1);
    assert_eq!(params[0].ty(), i32_ty.as_type());
    assert_eq!(erased.to_erased().name().as_deref(), Some("erased"));
    Ok(())
}

/// A zero-parameter typed block (`()`) is the arity-0 typed inhabitant: it is a
/// distinct `Params` marker from `BlockParamsDyn`, carries no head-phis, and
/// returns the unit value tuple.
#[test]
fn append_block_typed_unit_params() -> Result<(), IrError> {
    let mut module = module_new!("block_params_unit")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?
        .as_function();

    let b = IrBuilder::new_for::<()>(&mut key);

    let (head, ()): (BasicBlock<'_, (), Unterminated, _, ()>, ()) =
        b.append_block_typed::<(), _, _>(m.resolve(f)?, "head")?;

    // No head-phis were materialised.
    assert_eq!(head.instruction_count()?, 0);
    let id: BlockId<(), _, ()> = head.id();
    let label: BasicBlockLabel<'_, (), _, ()> = m.resolve(id)?;
    assert_eq!(label.to_erased().name().as_deref(), Some("head"));
    Ok(())
}
