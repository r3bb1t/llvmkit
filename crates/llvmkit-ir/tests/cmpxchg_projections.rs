use llvmkit_ir::{
    AtomicCmpXchgConfig, CmpXchgFailureOrdering, CmpXchgOperands, CmpXchgSuccessOrdering, DynBrand,
    IntValueId, IrBuilder, IrError, IrResult, Linkage, Module, ProducesValue, Ptr, SyncScope,
    VerifierRule, address_space,
};

/// llvmkit-specific projections of the operands and literal result structure
/// in `llvm/lib/IR/Instructions.cpp::AtomicCmpXchgInst::AtomicCmpXchgInst`
/// and `ExtractValueInst::init`.
#[test]
fn cmpxchg_projects_exact_operand_pairs_and_boolean_result() -> IrResult<()> {
    let mut module = Module::dynamic("cmpxchg")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<bool, (Ptr<5>, Ptr<3>, Ptr<3>), _>("exchange", Linkage::External)?;
    let function = ir.resolve(f)?;
    let (address, compare, replacement) = function.params();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let config = AtomicCmpXchgConfig::new(
        CmpXchgSuccessOrdering::Monotonic,
        CmpXchgFailureOrdering::Monotonic,
        SyncScope::System,
    );
    let zero = ir.i32_type().const_int(0_i32);
    let one = ir.i32_type().const_int(1_i32);
    let before = ir.to_string();
    assert!(matches!(
        builder.atomic_cmpxchg(
            address,
            zero,
            ir.i64_type().const_int(1_i64),
            config.clone(),
            "incompatible",
        ),
        Err(IrError::TypeIdentityMismatch { .. })
    ));
    assert_eq!(ir.to_string(), before);
    let integer = builder.atomic_cmpxchg(address, zero, one, config.clone(), "integer")?;
    let integer = ir.as_view().resolve(integer)?;
    let CmpXchgOperands::Integer(pair) = integer.operands() else {
        panic!("expected scalar integer operands");
    };
    assert_eq!(pair.compare().as_erased().id(), zero.as_erased().id());
    assert_eq!(pair.replacement().as_erased().id(), one.as_erased().id());
    assert_eq!(pair.compare().ty().as_type(), integer.access_type());
    assert_eq!(pair.replacement().ty().as_type(), integer.access_type());

    let pointer = builder.atomic_cmpxchg(address, compare, replacement, config, "pointer")?;
    let pointer = ir.as_view().resolve(pointer)?;
    let CmpXchgOperands::Pointer(pair) = pointer.operands() else {
        panic!("expected scalar pointer operands");
    };
    assert_eq!(pointer.pointer().ty().address_space(), address_space::<5>());
    assert_eq!(pair.compare().ty().address_space(), address_space::<3>());
    assert_eq!(pair.replacement().ty().as_type(), pointer.access_type());
    assert_eq!(pair.compare().id(), compare.id().as_dyn());
    assert_eq!(pair.replacement().id(), replacement.id().as_dyn());
    assert_eq!(
        ProducesValue::result(pointer).as_erased().id(),
        pointer.to_erased().id()
    );

    let success: IntValueId<bool, DynBrand> = builder.extract_cmpxchg_success(pointer)?;
    let old = ir
        .as_view()
        .resolve(builder.extract_cmpxchg_old(pointer)?)?;
    assert_eq!(old.access_type(), pointer.access_type());
    let text = ir.to_string();
    assert!(
        text.contains("%3 = extractvalue { ptr addrspace(3), i1 } %pointer, 1"),
        "{text}"
    );
    assert!(
        text.contains("%4 = extractvalue { ptr addrspace(3), i1 } %pointer, 0"),
        "{text}"
    );
    builder.ret(success)?;
    module.verify_borrowed()
}

/// llvmkit-specific preservation of operands in incomplete IR before
/// `llvm/lib/IR/Verifier.cpp::Verifier::visitAtomicCmpXchgInst` admits the
/// word category. `llvm/lib/AsmParser/LLParser.cpp::LLParser::parseCmpXchg`
/// accepts same-type first-class operands for later verification.
#[test]
fn unverified_cmpxchg_retains_ineligible_operand_relationship() -> IrResult<()> {
    let mut module = Module::dynamic("unverified")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<(), (Ptr,), _>("exchange", Linkage::External)?;
    let function = ir.resolve(f)?;
    let (address,) = function.params();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let float_ty = ir.f32_type();
    let exchange = builder.atomic_cmpxchg(
        address,
        float_ty.const_float(0.0),
        float_ty.const_float(1.0),
        AtomicCmpXchgConfig::new(
            CmpXchgSuccessOrdering::SequentiallyConsistent,
            CmpXchgFailureOrdering::SequentiallyConsistent,
            SyncScope::System,
        ),
        "unverified",
    )?;
    let exchange = builder.resolve(exchange)?;
    let CmpXchgOperands::Ineligible(pair) = exchange.operands() else {
        panic!("expected ineligible floating-point operands");
    };
    assert_eq!(pair.compare().ty(), float_ty.as_type());
    assert_eq!(pair.replacement().ty(), exchange.access_type());
    builder.ret_void()?;
    assert!(
        matches!(
            module.verify_borrowed(),
            Err(IrError::VerifierFailure {
                rule: VerifierRule::AtomicCmpXchgInvalidOperandType,
                ..
            })
        ),
        "LLVM requires scalar integer or pointer compare-exchange operands"
    );
    Ok(())
}
