use llvmkit_ir::{
    Align, AtomicCmpXchgConfig, AtomicRmwBinOp, AtomicRmwConfig, AtomicRmwOrdering, BuilderError,
    CmpXchgFailureOrdering, CmpXchgSuccessOrdering, IrBuilder, IrError, IrResult, IrStruct,
    Linkage, SyncScope, module_new,
};

/// LLVM's `Instruction::AlignmentBitfieldElementT` uses `Value::MaxAlignmentExponent`
/// for all five instructions. `Bitfield::set` checks the limit. The rejection is
/// also visible at parse time in `test/Assembler/align-inst-{alloca,load,store}.ll`.
#[test]
fn memory_instructions_refuse_overwide_alignment_before_publication() -> IrResult<()> {
    #[derive(IrStruct)]
    struct UnregisteredLoadRecord {
        count: i32,
    }

    fn refuses<T>(result: IrResult<T>, alignment: Align) {
        assert!(matches!(
            result,
            Err(IrError::Builder(BuilderError::MemoryAlignmentTooLarge {
                alignment: got
            })) if got == alignment.value()
        ));
    }

    let mut module = module_new!("wide-memory-alignment")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let slot = builder.typed_alloca::<i32, _>("slot")?;
    let ptr = slot.as_pointer_value();
    let word_ty = ir.i32_type();
    let word = word_ty.const_int(UnregisteredLoadRecord { count: 7 }.count);
    let alignment = Align::new(1 << 33)?;
    let before = ir.instruction_count()?;
    let rmw = AtomicRmwConfig::new(AtomicRmwOrdering::Monotonic, SyncScope::System)
        .align(alignment.into());
    let cmpxchg = AtomicCmpXchgConfig::new(
        CmpXchgSuccessOrdering::Monotonic,
        CmpXchgFailureOrdering::Monotonic,
        SyncScope::System,
    )
    .align(alignment.into());

    refuses(
        builder.alloca_with_align(word_ty, alignment, "bad"),
        alignment,
    );
    refuses(
        builder.array_alloca_with_align(word_ty, word.as_dyn(), alignment, "bad"),
        alignment,
    );
    refuses(
        builder.alloca_builder(word_ty).align(alignment).build(),
        alignment,
    );
    refuses(
        builder.load_with_align(word_ty, ptr, alignment, "bad"),
        alignment,
    );
    refuses(
        builder.int_load_with_align::<i32, _, _>(ptr, alignment, "bad"),
        alignment,
    );
    refuses(
        builder.typed_load_with_align(
            ptr.with_pointee::<UnregisteredLoadRecord>(),
            alignment,
            "bad",
        ),
        alignment,
    );
    refuses(
        builder
            .load_from(ptr)
            .align(alignment)
            .typed::<UnregisteredLoadRecord>("bad"),
        alignment,
    );
    refuses(builder.store_with_align(word, ptr, alignment), alignment);
    refuses(
        builder.typed_store_with_align(7i32, slot, alignment),
        alignment,
    );
    refuses(
        builder.store_to(word, ptr).align(alignment).build(),
        alignment,
    );
    refuses(
        builder.atomicrmw(AtomicRmwBinOp::Xchg, ptr, word, rmw, "bad"),
        alignment,
    );
    refuses(
        builder.atomic_cmpxchg(ptr, word, word, cmpxchg, "bad"),
        alignment,
    );
    assert_eq!(ir.instruction_count()?, before);
    assert!(ir.named_struct("UnregisteredLoadRecord").is_none());
    builder.ret_void()?;
    module.verify_borrowed()
}

/// `Value::MaximumAlignment` is inclusive. ArgumentPromotion's
/// `load-alignment-value-overflows-addrspace-size.ll` uses it on alloca and load.
/// The remaining three instructions use the same `AlignmentBitfieldElementT`.
#[test]
fn memory_instructions_preserve_maximum_alignment() -> IrResult<()> {
    let mut module = module_new!("maximum-memory-alignment")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let word_ty = ir.i32_type();
    let word = word_ty.const_int(7i32);
    let alignment = Align::new(1 << 32)?;
    let ptr = builder.alloca_with_align(word_ty, alignment, "slot")?;
    let rmw = AtomicRmwConfig::new(AtomicRmwOrdering::Monotonic, SyncScope::System)
        .align(alignment.into());
    let cmpxchg = AtomicCmpXchgConfig::new(
        CmpXchgSuccessOrdering::Monotonic,
        CmpXchgFailureOrdering::Monotonic,
        SyncScope::System,
    )
    .align(alignment.into());

    builder.load_with_align(word_ty, ptr, alignment, "loaded")?;
    builder.store_with_align(word, ptr, alignment)?;
    builder.atomicrmw(AtomicRmwBinOp::Xchg, ptr, word, rmw, "old")?;
    builder.atomic_cmpxchg(ptr, word, word, cmpxchg, "exchanged")?;
    builder.ret_void()?;
    let printed = ir.to_string();
    for instruction in [
        "%slot = alloca i32, align 4294967296",
        "%loaded = load i32, ptr %slot, align 4294967296",
        "store i32 7, ptr %slot, align 4294967296",
        "%old = atomicrmw xchg ptr %slot, i32 7 monotonic, align 4294967296",
        "%exchanged = cmpxchg ptr %slot, i32 7, i32 7 monotonic monotonic, align 4294967296",
    ] {
        assert!(
            printed.lines().any(|line| line.trim_start() == instruction),
            "{printed}"
        );
    }
    module.verify_borrowed()
}
