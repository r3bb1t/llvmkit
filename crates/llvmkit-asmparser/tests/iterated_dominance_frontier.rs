use std::collections::HashSet;

use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    Analyses, BlockError, DynBrand, ForwardIdfCalculator, FunctionView, IrError, IrResult,
    inspect_function, run_function_pass,
};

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
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let blocks = frontier.calculate(&HashSet::from([b.id()]), None)?;
        assert_eq!(blocks, [d.id(), e.id()]);
        Ok(())
    }

    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.as_view().functions().next().unwrap().id();
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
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
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        // The entry and L1 store %A before any load. L2 loads it without a
        // preceding store. L3 returns without reading it.
        let definitions = HashSet::from([entry.id(), left.id()]);
        let live_in = HashSet::from([right.id()]);
        assert_eq!(frontier.calculate(&definitions, None)?, [join.id()]);
        assert!(frontier.calculate(&definitions, Some(&live_in))?.is_empty());
        Ok(())
    }

    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Mem2Reg/2003-10-05-DeadPHIInsertion.ll"
    ))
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
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        // Cont reads %I. Its predecessors are the store in T and the entry
        // edge that reaches Cont with %I still uninitialized.
        let definitions = HashSet::from([writes.id()]);
        let live_in = HashSet::from([entry.id(), reads.id()]);
        assert_eq!(
            frontier.calculate(&definitions, Some(&live_in))?,
            [reads.id()]
        );
        Ok(())
    }

    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Mem2Reg/UndefValuesMerge.ll"
    ))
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

/// llvmkit-specific D7 coverage for dynamic brands and function ownership.
/// LLVM's `ForwardIDFCalculator` takes basic block pointers.
#[test]
fn idf_refuses_blocks_outside_its_function() -> IrResult<()> {
    let source = "define void @f() { ret void } define void @g() { ret void }";
    let module = parse_dynamic(source).unwrap().verify()?;
    let other_module = parse_dynamic(source).unwrap().verify()?;
    let (function, other_block) = {
        let mut functions = module.as_view().functions();
        (
            functions.next().unwrap().id(),
            functions.next().unwrap().entry_block().unwrap().id(),
        )
    };
    let foreign_block = other_module
        .as_view()
        .functions()
        .next()
        .unwrap()
        .entry_block()
        .unwrap()
        .id();
    let check = move |frontier: ForwardIdfCalculator<'_, DynBrand>| {
        assert!(matches!(
            frontier.calculate(&HashSet::from([foreign_block]), None),
            Err(IrError::ForeignValueId)
        ));
        assert!(matches!(
            frontier.calculate(&HashSet::new(), Some(&HashSet::from([other_block]))),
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
