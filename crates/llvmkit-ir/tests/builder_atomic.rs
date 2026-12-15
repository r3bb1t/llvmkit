//! Atomic op coverage: `fence`, `cmpxchg`, `atomicrmw`.
//!
//! Every test cites its upstream source per Doctrine D11.

use llvmkit_ir::{
    AtomicCmpXchgConfig, AtomicRmwBinOp, AtomicRmwConfig, AtomicRmwOrdering, AtomicRmwValues,
    CmpXchgFailureOrdering, CmpXchgSuccessOrdering, DataLayout, Dyn, FenceOrdering, IrBuilder,
    IrError, Linkage, PointerValue, SyncScope, VectorType, VerifierRule, lanes, module_new,
};

// --------------------------------------------------------------------------
// fence
// --------------------------------------------------------------------------

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics` (the `fence` family):
/// `fence acquire`, `fence release`, `fence acq_rel`. Locks the
/// canonical print form for the four valid system-scope orderings.
#[test]
fn fence_system_scope_orderings() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("instructions.atomics", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let fence = b.fence(FenceOrdering::Acquire, SyncScope::System, "")?;
    assert_eq!(fence.ordering(), FenceOrdering::Acquire);
    let _ = b.fence(FenceOrdering::Release, SyncScope::System, "")?;
    let _ = b.fence(FenceOrdering::AcquireRelease, SyncScope::System, "")?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(text.contains("fence acquire\n"), "got:\n{text}");
    assert!(text.contains("fence release\n"), "got:\n{text}");
    assert!(text.contains("fence acq_rel\n"), "got:\n{text}");
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics` (the syncscoped `fence`):
/// `fence syncscope("singlethread") seq_cst`. Locks the singlethread
/// scope qualifier print form.
#[test]
fn fence_singlethread_seq_cst() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let _ = b.fence(
        FenceOrdering::SequentiallyConsistent,
        SyncScope::SingleThread,
        "",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("fence syncscope(\"singlethread\") seq_cst\n"),
        "got:\n{text}"
    );
    Ok(())
}

// --------------------------------------------------------------------------
// cmpxchg
// --------------------------------------------------------------------------

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics` (`%cmpxchg_no_align.0`):
/// `cmpxchg ptr %word, i32 0, i32 4 monotonic monotonic`.
#[test]
fn cmpxchg_no_align_monotonic_monotonic() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let zero = i32_ty.const_int(0_i32);
    let four = i32_ty.const_int(4_i32);
    let _ = b.atomic_cmpxchg(
        word,
        zero,
        four,
        AtomicCmpXchgConfig::new(
            CmpXchgSuccessOrdering::Monotonic,
            CmpXchgFailureOrdering::Monotonic,
            SyncScope::System,
        ),
        "cmpxchg_no_align.0",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("%cmpxchg_no_align.0 = cmpxchg ptr %0, i32 0, i32 4 monotonic monotonic\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics` (`%cmpxchg_no_align.7`):
/// `cmpxchg weak volatile ptr %word, i32 0, i32 11 syncscope("singlethread") seq_cst monotonic`.
/// Locks the full flag + scope print form.
#[test]
fn cmpxchg_weak_volatile_singlethread() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let zero = i32_ty.const_int(0_i32);
    let eleven = i32_ty.const_int(11_i32);
    let _ = b.atomic_cmpxchg(
        word,
        zero,
        eleven,
        AtomicCmpXchgConfig::new(
            CmpXchgSuccessOrdering::SequentiallyConsistent,
            CmpXchgFailureOrdering::Monotonic,
            SyncScope::SingleThread,
        )
        .weak()
        .volatile(),
        "cx",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains(
            "%cx = cmpxchg weak volatile ptr %0, i32 0, i32 11 syncscope(\"singlethread\") seq_cst monotonic\n"
        ),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific positive control for the independent orderings in
/// `llvm/include/llvm/IR/Instructions.h::AtomicCmpXchgInst::isValidSuccessOrdering`
/// and `AtomicCmpXchgInst::isValidFailureOrdering`.
#[test]
fn cmpxchg_accepts_failure_ordering_stronger_than_success() -> Result<(), IrError> {
    let mut module = module_new!("cmpxchg")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<(), (llvmkit_ir::Ptr,), _>("exchange", Linkage::External)?;
    let function = ir.resolve(f)?;
    let address = function.params().0;
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let i32_ty = ir.i32_type();
    let exchange = builder.atomic_cmpxchg(
        address,
        i32_ty.const_int(0_i32),
        i32_ty.const_int(4_i32),
        AtomicCmpXchgConfig::new(
            CmpXchgSuccessOrdering::Monotonic,
            CmpXchgFailureOrdering::SequentiallyConsistent,
            SyncScope::System,
        ),
        "result",
    )?;
    let exchange = builder.resolve(exchange)?;
    assert_eq!(
        exchange.success_ordering(),
        CmpXchgSuccessOrdering::Monotonic
    );
    assert_eq!(
        exchange.failure_ordering(),
        CmpXchgFailureOrdering::SequentiallyConsistent
    );
    builder.ret_void()?;
    assert!(ir.to_string().contains("i32 0, i32 4 monotonic seq_cst\n"));
    module.verify_borrowed()
}

// --------------------------------------------------------------------------
// atomicrmw
// --------------------------------------------------------------------------

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics`
/// (`%atomicrmw_no_align.xchg`):
/// `atomicrmw xchg ptr %word, i32 12 monotonic`.
#[test]
fn atomicrmw_xchg_monotonic() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let twelve = i32_ty.const_int(12_i32);
    let rmw = b.atomicrmw(
        AtomicRmwBinOp::Xchg,
        word,
        twelve,
        llvmkit_ir::AtomicRmwConfig::new(AtomicRmwOrdering::Monotonic, SyncScope::System),
        "atomicrmw_no_align.xchg",
    )?;
    assert_eq!(b.resolve(rmw)?.ordering(), AtomicRmwOrdering::Monotonic);
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("%atomicrmw_no_align.xchg = atomicrmw xchg ptr %0, i32 12 monotonic\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics`
/// (`%atomicrmw_no_align.min`):
/// `atomicrmw volatile min ptr %word, i32 20 monotonic`.
#[test]
fn atomicrmw_volatile_min_monotonic() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let twenty = i32_ty.const_int(20_i32);
    let _ = b.atomicrmw(
        AtomicRmwBinOp::Min,
        word,
        twenty,
        llvmkit_ir::AtomicRmwConfig::new(AtomicRmwOrdering::Monotonic, SyncScope::System)
            .volatile(),
        "amin",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("%amin = atomicrmw volatile min ptr %0, i32 20 monotonic\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics`
/// (`%atomicrmw_no_align.umax`):
/// `atomicrmw umax ptr %word, i32 21 syncscope("singlethread") monotonic`.
#[test]
fn atomicrmw_umax_singlethread() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let twenty_one = i32_ty.const_int(21_i32);
    let _ = b.atomicrmw(
        AtomicRmwBinOp::Umax,
        word,
        twenty_one,
        llvmkit_ir::AtomicRmwConfig::new(AtomicRmwOrdering::Monotonic, SyncScope::SingleThread),
        "u",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("%u = atomicrmw umax ptr %0, i32 21 syncscope(\"singlethread\") monotonic\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@fp_atomics`
/// (`%atomicrmw.fmaximum`):
/// `atomicrmw fmaximum ptr %word, float 1.0 monotonic`. `FMaximum` is one
/// of the LLVM 21 IEEE-754 `maximum`/`minimum`-semantics atomicrmw ops
/// (`AtomicRMWInst::BinOp` in `Instructions.h`); this locks its print
/// form end to end (`AtomicRmwBinOp::keyword` -> `fmt_atomicrmw`).
#[test]
fn atomicrmw_fmaximum_monotonic() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let one = f32_ty.const_float(1.0_f32);
    let _ = b.atomicrmw(
        AtomicRmwBinOp::Fmaximum,
        word,
        one,
        llvmkit_ir::AtomicRmwConfig::new(AtomicRmwOrdering::Monotonic, SyncScope::System),
        "atomicrmw.fmaximum",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains(
            "%atomicrmw.fmaximum = atomicrmw fmaximum ptr %0, float 1.000000e+00 monotonic\n"
        ),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@fp_atomics`
/// (`%atomicrmw.fminimum`):
/// `atomicrmw fminimum ptr %word, float 1.0 monotonic`. `FMinimum` is
/// `FMaximum`'s IEEE-754 `minimum` counterpart, added alongside it in
/// LLVM 21's `AtomicRMWInst::BinOp`.
#[test]
fn atomicrmw_fminimum_monotonic() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let one = f32_ty.const_float(1.0_f32);
    let _ = b.atomicrmw(
        AtomicRmwBinOp::Fminimum,
        word,
        one,
        llvmkit_ir::AtomicRmwConfig::new(AtomicRmwOrdering::Monotonic, SyncScope::System),
        "atomicrmw.fminimum",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains(
            "%atomicrmw.fminimum = atomicrmw fminimum ptr %0, float 1.000000e+00 monotonic\n"
        ),
        "got:\n{text}"
    );
    Ok(())
}

/// The three value families in `Verifier::visitAtomicRMWInst`, reached
/// through the raw builder so the parser's corresponding checks do not
/// preempt them. Shapes from `test/Assembler/invalid-atomicrmw-add-must-be-integer-type.ll`,
/// `invalid-atomicrmw-xchg-fp-vector.ll`, `invalid-atomicrmw-scalable.ll`,
/// and the valid fixed-vector `fadd` in `atomic.ll`.
#[test]
fn verifier_enforces_atomicrmw_operand_families() -> Result<(), IrError> {
    use AtomicRmwBinOp::{Add, Fadd, Xchg};
    use VerifierRule::AtomicRmwOperandTypeMismatch;

    enum OperandType {
        Float,
        FixedVector,
        ScalableVector,
    }

    for (operation, shape, expected) in [
        (
            Add,
            OperandType::Float,
            Some("atomicrmw add operand must have integer type!"),
        ),
        (
            Xchg,
            OperandType::FixedVector,
            Some("atomicrmw xchg operand must have integer or floating point type!"),
        ),
        (
            Fadd,
            OperandType::ScalableVector,
            Some(
                "atomicrmw fadd operand must have floating-point or fixed vector of floating-point type!",
            ),
        ),
        (Fadd, OperandType::FixedVector, None),
    ] {
        let mut module = module_new!("atomic_family")?;
        let mut key = module.layout_token();
        let m = key.module();
        let half = m.half_type();
        let value_ty = match shape {
            OperandType::Float => m.f32_type().as_type(),
            OperandType::FixedVector => VectorType::of(half, lanes::<2>()).as_type(),
            OperandType::ScalableVector => VectorType::scalable_of(half, lanes::<2>()).as_type(),
        };
        let signature =
            m.function_type(m.void_type(), [m.ptr_type_in::<0>().as_type(), value_ty])?;
        let function = key
            .globals()
            .add_function_dyn("f", signature, Linkage::External)?;
        let function = m.resolve(function)?;
        let entry = function.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
        let address: PointerValue<'_, llvmkit_ir::Space<0>, _> = function.param(0)?.try_into()?;
        b.atomicrmw(
            operation,
            address,
            function.param(1)?,
            AtomicRmwConfig::new(AtomicRmwOrdering::SequentiallyConsistent, SyncScope::System),
            "old",
        )?;
        b.ret_void()?;

        match expected {
            None => m.verify_borrowed()?,
            Some(expected) => {
                let error = m
                    .verify_borrowed()
                    .expect_err("invalid atomicrmw must fail");
                assert!(
                    matches!(
                        &error,
                        IrError::VerifierFailure { rule: AtomicRmwOperandTypeMismatch, message, .. }
                            if message.starts_with(expected)
                    ),
                    "{error:?}"
                );
            }
        }
    }
    Ok(())
}

/// The raw builder can represent an ineligible operation/type combination
/// for verification. The value and result still have the same exact type.
#[test]
fn unverified_atomic_rmw_retains_the_ineligible_word_relationship() -> Result<(), IrError> {
    let mut module = module_new!("unverified_rmw")?;
    let mut key = module.layout_token();
    let m = key.module();
    let float_vector = VectorType::scalable_of(m.f32_type(), lanes::<2>());
    let signature = m.function_type(
        m.void_type(),
        [m.ptr_type_in::<0>().as_type(), float_vector.as_type()],
    )?;
    let f = key
        .globals()
        .add_function_dyn("f", signature, Linkage::External)?;
    let f = m.resolve(f)?;
    let entry = f.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let address: PointerValue<'_, llvmkit_ir::Space<0>, _> = f.param(0)?.try_into()?;
    let value = f.param(1)?.as_erased();
    let id = b.atomicrmw(
        AtomicRmwBinOp::Fadd,
        address,
        value,
        AtomicRmwConfig::new(AtomicRmwOrdering::Monotonic, SyncScope::System),
        "old",
    )?;
    let rmw = b.resolve(id)?;
    let AtomicRmwValues::Ineligible(pair) = rmw.values() else {
        panic!("scalable vectors are ineligible");
    };
    assert_eq!(pair.value_operand().id(), value.id());
    assert_eq!(pair.result().id(), rmw.to_erased().id());
    assert_eq!(pair.result().ty(), float_vector.as_type());
    assert_eq!(pair.value_operand().ty(), pair.result().ty());
    b.ret_void()?;
    assert!(matches!(
        module.verify_borrowed(),
        Err(IrError::VerifierFailure {
            rule: VerifierRule::AtomicRmwOperandTypeMismatch,
            ..
        })
    ));
    Ok(())
}

/// llvmkit-specific. Exercise both checks in
/// `Verifier::checkAtomicMemAccessSize` (`llvm/lib/IR/Verifier.cpp`) with
/// an unrounded integer width, a non-power-of-two width and a value pointer
/// whose data-layout width differs from the storage address's pointer width.
#[test]
fn verifier_checks_atomicrmw_data_layout_bit_size() -> Result<(), IrError> {
    enum OperandType {
        I4,
        I24,
        I32,
        Pointer,
    }

    for (shape, expected) in [
        (
            OperandType::I4,
            Some("atomic memory access' size must be byte-sized"),
        ),
        (
            OperandType::I24,
            Some("atomic memory access' operand must have a power-of-two size"),
        ),
        (OperandType::I32, None),
        (
            OperandType::Pointer,
            Some("atomic memory access' operand must have a power-of-two size"),
        ),
    ] {
        let mut module = module_new!("atomic_width")?;
        let mut key = module.layout_token();
        key.set_data_layout(DataLayout::parse("p1:24:32")?)?;
        let m = key.module();
        let value_ty = match shape {
            OperandType::I4 => m.int_type_n::<4>().as_type(),
            OperandType::I24 => m.int_type_n::<24>().as_type(),
            OperandType::I32 => m.i32_type().as_type(),
            OperandType::Pointer => m.ptr_type_in::<1>().as_type(),
        };
        let signature =
            m.function_type(m.void_type(), [m.ptr_type_in::<0>().as_type(), value_ty])?;
        let function = key
            .globals()
            .add_function_dyn("f", signature, Linkage::External)?;
        let function = m.resolve(function)?;
        let entry = function.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
        let address: PointerValue<'_, llvmkit_ir::Space<0>, _> = function.param(0)?.try_into()?;
        b.atomicrmw(
            AtomicRmwBinOp::Xchg,
            address,
            function.param(1)?,
            AtomicRmwConfig::new(AtomicRmwOrdering::SequentiallyConsistent, SyncScope::System),
            "old",
        )?;
        b.ret_void()?;

        match expected {
            None => m.verify_borrowed()?,
            Some(expected) => {
                let error = m.verify_borrowed().expect_err("invalid size must fail");
                assert!(
                    matches!(
                        &error,
                        IrError::VerifierFailure { rule: VerifierRule::AtomicLoadStoreInvalidSize, message, .. }
                            if message.starts_with(expected)
                    ),
                    "{error:?}"
                );
            }
        }
    }
    Ok(())
}
