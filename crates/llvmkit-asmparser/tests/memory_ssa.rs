use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::instr_types::Opcode;
use llvmkit_ir::{
    Analyses, BasicBlockView, DynBrand, FunctionView, IrResult, MemoryAccessKind, MemorySsaRead,
    MemoryVersion, inspect_function, run_function_pass,
};
use llvmkit_transforms::{eliminate_redundant_loads, parse_module_pass_pipeline};

fn block<'read>(
    function: FunctionView<'read, DynBrand>,
    name: &str,
) -> BasicBlockView<'read, DynBrand> {
    function
        .basic_blocks()
        .find(|block| block.name().as_deref() == Some(name))
        .unwrap()
}

/// Mirrors `llvm/test/Analysis/MemorySSA/forward-unreachable.ll` by checking
/// the same phi inputs through source block and definition identities.
#[test]
fn memory_phi_includes_a_forward_unreachable_predecessor() -> IrResult<()> {
    fn check(memory: MemorySsaRead<'_, DynBrand>) -> IrResult<()> {
        memory.verify()?;
        let function = memory.function();
        let split1 = block(function, "split1").id();
        let split2 = block(function, "split2").id();
        let unreachable = block(function, "forwardunreachable").id();
        let merge = block(function, "merge").id();
        let [first] = memory.accesses(split1).unwrap() else {
            panic!("split1 has one memory definition");
        };
        assert_eq!(first.kind, MemoryAccessKind::Def);
        assert_eq!(first.defining, MemoryVersion::LiveOnEntry);
        let phi = memory.phi(merge).unwrap();
        assert_eq!(phi.len(), 3);
        for (predecessor, version) in [
            (split1, MemoryVersion::Definition(first.instruction)),
            (split2, MemoryVersion::LiveOnEntry),
            (unreachable, MemoryVersion::LiveOnEntry),
        ] {
            assert!(
                phi.iter()
                    .any(|edge| edge.predecessor == predecessor && edge.version == version)
            );
        }
        assert_eq!(
            memory.accesses(merge).unwrap()[0].defining,
            MemoryVersion::Phi(merge)
        );
        Ok(())
    }

    let module = parse_dynamic(include_str!(
        "fixtures/upstream/MemorySSA/forward-unreachable.ll"
    ))
    .unwrap()
    .verify()?;
    let function = module.as_view().functions().next().unwrap().id();
    let mut analyses = Analyses::new();
    let module = run_function_pass(inspect_function(check), module, function, &mut analyses)?;
    parse_module_pass_pipeline("verify<memoryssa>")?
        .run(module, &mut analyses)?
        .verify()?;
    Ok(())
}

/// Mirrors `llvm/test/Analysis/MemorySSA/multi-edges.ll`.
#[test]
fn memory_phis_keep_loop_backedges_and_duplicate_edges() -> IrResult<()> {
    fn check(memory: MemorySsaRead<'_, DynBrand>) -> IrResult<()> {
        memory.verify()?;
        let function = memory.function();
        let entry = block(function, "entry").id();
        let body = block(function, "Loop.Body").id();
        let end = block(function, "Loop.End").id();
        let store_entry = &memory.accesses(entry).unwrap()[0];
        let store_body = &memory.accesses(body).unwrap()[0];
        assert_eq!(store_entry.defining, MemoryVersion::LiveOnEntry);
        assert_eq!(store_body.defining, MemoryVersion::Phi(body));
        let body_phi = memory.phi(body).unwrap();
        assert_eq!(body_phi.len(), 2);
        assert!(
            body_phi
                .iter()
                .any(|edge| edge.predecessor == end && edge.version == MemoryVersion::Phi(end))
        );
        assert!(body_phi.iter().any(|edge| edge.predecessor == entry
            && edge.version == MemoryVersion::Definition(store_entry.instruction)));
        let end_phi = memory.phi(end).unwrap();
        assert_eq!(end_phi.len(), 3);
        assert!(end_phi.iter().any(|edge| edge.predecessor == entry
            && edge.version == MemoryVersion::Definition(store_entry.instruction)));
        assert_eq!(
            end_phi
                .iter()
                .filter(|edge| edge.predecessor == body
                    && edge.version == MemoryVersion::Definition(store_body.instruction))
                .count(),
            2
        );
        let load = block(function, "Loop.End").instructions().next().unwrap();
        assert_eq!(
            memory.access(load.to_erased().id()).unwrap().defining,
            MemoryVersion::Phi(end)
        );
        assert_eq!(memory.load_clobber(load)?, Some(MemoryVersion::Phi(end)));
        Ok(())
    }

    let module = parse_dynamic(include_str!("fixtures/upstream/MemorySSA/multi-edges.ll"))
        .unwrap()
        .verify()?;
    let function = module.as_view().functions().next().unwrap().id();
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
    Ok(())
}

/// Subset of `llvm/test/Analysis/MemorySSA/atomic-clobber.ll` covering its
/// first function's ordered load and the following ordinary load.
#[test]
fn ordered_load_is_a_clobber() -> IrResult<()> {
    fn check(memory: MemorySsaRead<'_, DynBrand>) -> IrResult<()> {
        memory.verify()?;
        let entry = memory.function().entry_block().unwrap();
        let [store, ordered, ordinary] = memory.accesses(entry.id()).unwrap() else {
            panic!("expected two definitions and a use");
        };
        assert_eq!(store.kind, MemoryAccessKind::Def);
        assert_eq!(ordered.kind, MemoryAccessKind::Def);
        assert_eq!(ordinary.kind, MemoryAccessKind::Use);
        assert_eq!(store.defining, MemoryVersion::LiveOnEntry);
        assert_eq!(
            ordered.defining,
            MemoryVersion::Definition(store.instruction)
        );
        assert_eq!(
            ordinary.defining,
            MemoryVersion::Definition(ordered.instruction)
        );
        let ordinary_load = entry.instructions().nth(2).unwrap();
        assert_eq!(
            memory.load_clobber(ordinary_load)?,
            Some(MemoryVersion::Definition(ordered.instruction))
        );
        Ok(())
    }

    let module = parse_dynamic(include_str!(
        "fixtures/upstream/MemorySSA/atomic-clobber.ll"
    ))
    .unwrap()
    .verify()?;
    let function = module.function_dyn("foo").unwrap();
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
    Ok(())
}

/// Mirrors `llvm/test/Analysis/MemorySSA/assume.ll`.
#[test]
fn control_assume_has_no_memory_node() -> IrResult<()> {
    fn check(memory: MemorySsaRead<'_, DynBrand>) -> IrResult<()> {
        memory.verify()?;
        let entry = memory.function().entry_block().unwrap();
        let [store, load] = memory.accesses(entry.id()).unwrap() else {
            panic!("the assume is between the store and load");
        };
        assert_eq!(store.kind, MemoryAccessKind::Def);
        assert_eq!(store.defining, MemoryVersion::LiveOnEntry);
        assert!(
            memory
                .access(entry.instructions().nth(1).unwrap().to_erased().id())
                .is_none()
        );
        assert_eq!(load.kind, MemoryAccessKind::Use);
        assert_eq!(load.defining, MemoryVersion::Definition(store.instruction));
        Ok(())
    }

    let module = parse_dynamic(include_str!("fixtures/upstream/MemorySSA/assume.ll"))
        .unwrap()
        .verify()?;
    let function = module.function_dyn("foo").unwrap();
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
    Ok(())
}

/// Subset of `llvm/test/Transforms/EarlyCSE/memoryssa.ll::test1`: the
/// non-clobbering store allows the second load to be removed.
#[test]
fn removes_redundant_load_across_an_unrelated_store() -> IrResult<()> {
    let module = parse_dynamic(include_str!(
        "fixtures/upstream/MemorySSA/early-cse-non-clobber.ll"
    ))
    .unwrap()
    .verify()?;
    let function = module.function_dyn("test1").unwrap();
    let mut analyses = Analyses::new();
    let module = run_function_pass(eliminate_redundant_loads(), module, function, &mut analyses)?
        .verify()?;
    let output = module.to_string();
    assert!(output.contains("%V1 = load i32, ptr @G1"));
    assert!(output.contains("store i32 0, ptr @G2"));
    assert!(output.contains("%Diff = sub i32 %V1, %V1"));
    assert!(!output.contains("%V2"));
    parse_module_pass_pipeline("verify<memoryssa>")?
        .run(module, &mut analyses)?
        .verify()?;
    Ok(())
}

/// llvmkit-specific regression for the same-block and fixed range subset of
/// `llvm/lib/Transforms/Scalar/EarlyCSE.cpp::EarlyCSE::processNode`.
#[test]
fn eliminates_only_across_the_disjoint_array_slot() -> IrResult<()> {
    let module = parse_dynamic(
        "define i32 @f(i32 %input) {
           %slots = alloca [2 x i32], align 4
           %second = getelementptr inbounds i32, ptr %slots, i32 1
           store i32 %input, ptr %slots
           %first = load i32, ptr %slots
           store i32 2, ptr %second
           %redundant = load i32, ptr %slots
           store i32 3, ptr %slots
           %needed = load i32, ptr %slots
           %sum = add i32 %redundant, %needed
           ret i32 %sum
         }",
    )
    .unwrap()
    .verify()?;
    let function = module.function_dyn("f").unwrap();
    let mut analyses = Analyses::new();
    let module = run_function_pass(eliminate_redundant_loads(), module, function, &mut analyses)?
        .verify()?;
    let output = module.to_string();
    assert!(output.contains("%sum = add i32 %first, %needed"));
    assert!(!output.contains("%redundant"));
    let function = module.as_view().functions().next().unwrap();
    assert_eq!(
        function
            .entry_block()
            .unwrap()
            .instructions()
            .filter(|instruction| instruction.opcode() == Opcode::Load)
            .count(),
        2
    );
    Ok(())
}
