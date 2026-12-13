use std::collections::HashSet;

use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    AllocaInst, Analyses, BlockError, Classified, DynBrand, ForwardIdfCalculator, FunctionView,
    InstructionKind, InstructionView, IrError, IrResult, ReadOnly, inspect_function,
    run_function_pass,
};
use llvmkit_transforms::alloca_phi_blocks;

/// Ports the frontier size and ordered block assertions from
/// `llvm/unittests/IR/DominatorTreeTest.cpp::IDFDeterminismTest`.
#[test]
fn idf_determinism() -> IrResult<()> {
    let source = "define void @f() {
A:
  br i1 undef, label %B, label %C
B:
  br i1 undef, label %D, label %E
C:
  br i1 undef, label %D, label %E
D:
  ret void
E:
  ret void
}
";

    fn check(
        function: FunctionView<'_, DynBrand>,
        frontier: ForwardIdfCalculator<'_, DynBrand>,
    ) -> IrResult<()> {
        let [_, b, _, d, e] = function
            .basic_blocks()
            .expect("coherent function body")
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let blocks = frontier.calculate(&HashSet::from([b.id()]))?;
        assert_eq!(blocks, [d.id(), e.id()]);
        Ok(())
    }

    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.as_view().functions()?.next().unwrap().id();
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
    Ok(())
}

fn find_alloca<'read>(
    mut instructions: impl Iterator<Item = InstructionView<'read, DynBrand, ReadOnly>>,
) -> AllocaInst<'read, DynBrand, ReadOnly> {
    instructions
        .find_map(|instruction| {
            if let Classified::Inst(InstructionKind::Alloca(allocation)) = instruction.classify() {
                Some(allocation)
            } else {
                None
            }
        })
        .unwrap()
}

fn check_alloca_phi_blocks(source: &str, function_name: &str, expected: &[&str]) -> IrResult<()> {
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn(function_name).unwrap();
    let check = |function: FunctionView<'_, DynBrand>,
                 frontier: ForwardIdfCalculator<'_, DynBrand>| {
        let allocation = find_alloca(
            function
                .entry_block()
                .expect("coherent function body")
                .unwrap()
                .instructions()?,
        );
        let blocks = alloca_phi_blocks(allocation, &frontier)?.unwrap();
        let names: Vec<_> = blocks
            .iter()
            .map(|&block| {
                function
                    .module()
                    .resolve(block)
                    .expect("live ID")
                    .to_erased()
                    .name()
                    .unwrap()
            })
            .collect();
        assert_eq!(names, expected);
        Ok(())
    };
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
    Ok(())
}

/// Checks the phi placement required by LLVM's original
/// `llvm/test/Transforms/Mem2Reg/2003-10-05-DeadPHIInsertion.ll`.
#[test]
fn alloca_liveness_prunes_dead_join() -> IrResult<()> {
    check_alloca_phi_blocks(
        include_str!("fixtures/upstream/Transforms/Mem2Reg/2003-10-05-DeadPHIInsertion.ll"),
        "test",
        &[],
    )
}

/// Checks the phi placement required by LLVM's original
/// `llvm/test/Transforms/Mem2Reg/UndefValuesMerge.ll`.
#[test]
fn alloca_liveness_reaches_the_join_with_an_uninitialized_path() -> IrResult<()> {
    check_alloca_phi_blocks(
        include_str!("fixtures/upstream/Transforms/Mem2Reg/UndefValuesMerge.ll"),
        "testfunc",
        &["Cont"],
    )
}

/// Checks the placement from LLVM's original
/// `llvm/test/Transforms/Mem2Reg/pr24179.ll` for a load before a loop store
/// and for the same loop with no store.
#[test]
fn alloca_liveness_carries_a_store_to_the_next_loop_iteration() -> IrResult<()> {
    let source = include_str!("fixtures/upstream/Transforms/Mem2Reg/pr24179.ll");
    check_alloca_phi_blocks(source, "test1", &["loop"])?;
    check_alloca_phi_blocks(source, "test2", &[])
}

/// llvmkit-specific ownership regression using the functions from
/// `llvm/test/Transforms/Mem2Reg/pr24179.ll`. The calculator must cover
/// the same function as the allocation.
#[test]
fn alloca_placement_rejects_another_function() -> IrResult<()> {
    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Transforms/Mem2Reg/pr24179.ll"
    ))
    .unwrap()
    .verify()?;
    let first = module.function_dyn("test1").unwrap();
    let second = module.function_dyn("test2").unwrap();
    let check = |function: FunctionView<'_, DynBrand>,
                 frontier: ForwardIdfCalculator<'_, DynBrand>| {
        let entry = function
            .module()
            .resolve(second)
            .expect("live ID")
            .entry_block()
            .expect("coherent function body")
            .unwrap();
        let allocation = find_alloca(entry.instructions()?);
        assert!(matches!(
            alloca_phi_blocks(allocation, &frontier),
            Err(IrError::Block(BlockError::BlockNotInFunction))
        ));
        Ok(())
    };
    run_function_pass(inspect_function(check), module, first, &mut Analyses::new())?;
    Ok(())
}

/// Exercises the pruned placement constraint in
/// `llvm/test/Transforms/Mem2Reg/2003-10-05-DeadPHIInsertion.ll` using the
/// unchanged function and the allocation's defining and live-in blocks.
#[test]
fn liveness_prunes_dead_phi_placement() -> IrResult<()> {
    fn check(
        function: FunctionView<'_, DynBrand>,
        frontier: ForwardIdfCalculator<'_, DynBrand>,
    ) -> IrResult<()> {
        let [entry, left, right, join] = function
            .basic_blocks()
            .expect("coherent function body")
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        // The entry and L1 store %A before any load. L2 loads it without a
        // preceding store. L3 returns without reading it.
        let definitions = HashSet::from([entry.id(), left.id()]);
        let live_in = HashSet::from([right.id()]);
        assert_eq!(frontier.calculate(&definitions)?, [join.id()]);
        assert!(
            frontier
                .calculate_pruned(&definitions, &live_in)?
                .is_empty()
        );
        Ok(())
    }

    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Transforms/Mem2Reg/2003-10-05-DeadPHIInsertion.ll"
    ))
    .unwrap()
    .verify()?;
    let function = module.as_view().functions()?.next().unwrap().id();
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
    Ok(())
}

/// Checks the phi placement required by
/// `llvm/test/Transforms/Mem2Reg/UndefValuesMerge.ll`.
#[test]
fn liveness_keeps_a_phi_for_a_read_that_can_be_undef() -> IrResult<()> {
    fn check(
        function: FunctionView<'_, DynBrand>,
        frontier: ForwardIdfCalculator<'_, DynBrand>,
    ) -> IrResult<()> {
        let [entry, writes, reads] = function
            .basic_blocks()
            .expect("coherent function body")
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        // Cont reads %I. Its predecessors are the store in T and the entry
        // edge that reaches Cont with %I still uninitialized.
        let definitions = HashSet::from([writes.id()]);
        let live_in = HashSet::from([entry.id(), reads.id()]);
        assert_eq!(
            frontier.calculate_pruned(&definitions, &live_in)?,
            [reads.id()]
        );
        Ok(())
    }

    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Transforms/Mem2Reg/UndefValuesMerge.ll"
    ))
    .unwrap()
    .verify()?;
    let function = module.as_view().functions()?.next().unwrap().id();
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
    Ok(())
}

/// llvmkit-specific D7 coverage for dynamic brands and function ownership.
/// LLVM's `ForwardIDFCalculator` takes basic block pointers.
#[test]
fn idf_refuses_blocks_outside_its_function() -> IrResult<()> {
    let source = "define void @f() { ret void } define void @g() { ret void }";
    let module = parse_dynamic(source).unwrap().verify()?;
    let other_module = parse_dynamic(source).unwrap().verify()?;
    let (function, other_block) = {
        let mut functions = module.as_view().functions()?;
        (
            functions.next().unwrap().id(),
            functions
                .next()
                .unwrap()
                .entry_block()
                .expect("coherent function body")
                .unwrap()
                .id(),
        )
    };
    let foreign_block = other_module
        .as_view()
        .functions()?
        .next()
        .unwrap()
        .entry_block()
        .expect("coherent function body")
        .unwrap()
        .id();
    let check = move |frontier: ForwardIdfCalculator<'_, DynBrand>| {
        assert!(matches!(
            frontier.calculate(&HashSet::from([foreign_block])),
            Err(IrError::ForeignValueId)
        ));
        assert!(matches!(
            frontier.calculate_pruned(&HashSet::new(), &HashSet::from([other_block])),
            Err(IrError::Block(BlockError::BlockNotInFunction))
        ));
        Ok(())
    };
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
    Ok(())
}
