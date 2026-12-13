//! View-layer iterators do not borrow the receiver they came from.
//!
//! **No upstream counterpart.** This is a Rust-API law with nothing to mirror
//! in LLVM: C++ iterators are raw pointers into an intrusive list, so the
//! question of whether `BasicBlock::instructions()` borrows the `BasicBlock`
//! does not arise there.
//!
//! Every view-layer iterator in this crate that snapshots its contents up
//! front carries a `use<..>` bound that keeps the `&self` lifetime out of the
//! returned opaque type. Without it, edition 2024's capture rules put that
//! lifetime in anyway, and composing the admitted walks
//!
//! ```text
//! function.basic_blocks().expect("coherent function body")
//!     .map(|block| block.instructions())
//!     .collect::<Result<Vec<_>, _>>()?
//!     .into_iter().flatten()
//! ```
//!
//! would fail to borrow-check (E0515) even though the iterator holds nothing
//! belonging to `block` — forcing callers into nested loops with labeled
//! breaks. Iterators that genuinely borrow (`AttributeSet::iter`, which yields
//! `&Attribute`; `Cfg::edges`; `PassPipeline::pass_names`) keep the borrow and
//! are deliberately not covered here.
//!
//! These tests are compile-time claims first: if a `use<..>` bound is dropped,
//! the file stops compiling rather than failing an assertion.

use llvmkit_ir::{
    Dyn, InstructionKind, InstructionView, IntValue, IrBuilder, IrError, Linkage, NoFolder,
    ReadOnly, UniqueBrand, Value, module_new,
};

/// Build `@f` with two blocks and a phi, so there is something to walk:
///
/// ```text
/// entry:            %sum = add i32 %a, %a
///                   br label %join(%sum)
/// join(%p: i32):    %doubled = add i32 %p, %p
///                   ret i32 %doubled
/// ```
///
/// Returns the module plus the instruction names in program order — the phi
/// is `join`'s block parameter, so it heads the second block.
fn two_block_function<B: UniqueBrand>(
    key: &mut llvmkit_ir::LayoutToken<'_, B>,
) -> Result<Vec<String>, IrError> {
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty.as_type(), [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(key, "entry")?;

    let scaffold = IrBuilder::new_for::<Dyn>(key);
    let (join, params) =
        scaffold.append_block_with_params(m.resolve(f)?, &[i32_ty.as_type()], "join")?;
    let join_label = join.id();

    let b = IrBuilder::with_folder(key, NoFolder).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let sum = b.int_add::<i32, _, _, _>(a, a, "sum")?;
    let sum_erased = b.resolve(sum)?.as_erased();
    b.br_with_args(join_label, &[sum_erased])?;

    let b = IrBuilder::with_folder(key, NoFolder).position_at_end(join)?;
    let p: IntValue<'_, i32, _> = params[0].try_into()?;
    let doubled = b.int_add::<i32, _, _, _>(p, p, "doubled")?;
    let doubled_erased = b.resolve(doubled)?.as_erased();
    b.ret(doubled_erased)?;

    // The phi carries no name of its own (it is an anonymous block parameter),
    // so program order is: entry's `sum`, entry's `br`, join's phi, `doubled`,
    // `ret`. Only the named ones are asserted on below.
    Ok(vec!["sum".to_string(), "doubled".to_string()])
}

/// Collecting and flattening admitted instruction walks across blocks compiles, and
/// yields every instruction of every block in program order.
///
/// This is the exact composition that E0515 used to reject. No upstream
/// counterpart — see the module docs.
#[test]
fn instructions_flat_map_across_blocks_compiles_and_is_ordered() -> Result<(), IrError> {
    let mut m = module_new!("view-iter-flatmap")?;
    let expected_named = two_block_function(&mut m.layout_token())?;
    let f = m.as_view().functions()?.next().expect("@f exists");

    // The composition under test. Binding it proves the iterator outlives the
    // `block` it came from — with the borrow captured this would not compile.
    let walk: Vec<InstructionView<'_, _, ReadOnly>> = f
        .basic_blocks()
        .expect("coherent function body")
        .map(|block| block.instructions())
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect();

    let per_block = f
        .basic_blocks()
        .expect("coherent function body")
        .map(|b| b.instruction_count())
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        walk.len(),
        per_block.iter().sum::<usize>(),
        "the flattened walk must yield every instruction of every block"
    );
    assert_eq!(per_block.len(), 2, "entry and join");

    let named: Vec<String> = walk.iter().filter_map(|i| i.name()).collect();
    assert_eq!(named, expected_named, "program order across blocks");

    // Block-by-block order must agree with the flattened order.
    let nested: Vec<InstructionView<'_, _, ReadOnly>> = {
        let mut collected = Vec::new();
        for block in f.basic_blocks().expect("coherent function body") {
            for instruction in block.instructions()? {
                collected.push(instruction);
            }
        }
        collected
    };
    assert_eq!(
        walk.iter().map(|i| i.to_erased().id()).collect::<Vec<_>>(),
        nested
            .iter()
            .map(|i| i.to_erased().id())
            .collect::<Vec<_>>(),
    );
    Ok(())
}

/// The same law for the placement-witness walk: `placed_instructions()`
/// `flat_map`s across a function's blocks, outlives the block it came from, and
/// yields the same instructions as `instructions()` in the same order.
///
/// No upstream counterpart — see the module docs. The extra claim over
/// [`instructions_flat_map_across_blocks_compiles_and_is_ordered`] is that the
/// witness each element carries names the block it was walked from, which is
/// what makes this mint checkless.
#[test]
fn placed_instructions_flat_map_across_blocks_compiles_and_is_ordered() -> Result<(), IrError> {
    let mut m = module_new!("view-iter-placed-flatmap")?;
    let expected_named = two_block_function(&mut m.layout_token())?;
    let f = m.as_view().functions()?.next().expect("@f exists");

    // The composition the witness exists for. Binding it proves the iterator
    // outlives the `block` it came from, exactly as the view walk does.
    let walk: Vec<_> = f
        .basic_blocks()
        .expect("coherent function body")
        .flat_map(|block| block.placed_instructions().expect("live block"))
        .collect();

    let named: Vec<String> = walk
        .iter()
        .filter_map(|placed| placed.instruction().name())
        .collect();
    assert_eq!(named, expected_named, "program order across blocks");

    assert_eq!(
        walk.iter()
            .map(|placed| placed.instruction().to_erased().id())
            .collect::<Vec<_>>(),
        f.basic_blocks()
            .expect("coherent function body")
            .map(|block| block.instructions())
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .map(|instruction| instruction.to_erased().id())
            .collect::<Vec<_>>(),
        "the witness walk and the view walk agree element for element"
    );

    // Every witness names the block it was walked from, so no element of this
    // walk could have needed a check.
    let mut walked = walk.iter();
    for block in f.basic_blocks().expect("coherent function body") {
        for _ in 0..block.instructions()?.len() {
            let placed = walked.next().expect("one witness per instruction");
            assert_eq!(
                placed.block(),
                block.id(),
                "a witness names the block it was walked from"
            );
        }
    }
    assert!(walked.next().is_none(), "the walk yields nothing extra");
    Ok(())
}

/// An `instructions()` iterator outlives the block view that produced it.
///
/// The block is dropped before the iterator is consumed; this only type-checks
/// because the `use<..>` bound excludes the `&self` lifetime. No upstream
/// counterpart — see the module docs.
#[test]
fn instructions_iterator_outlives_its_block_view() -> Result<(), IrError> {
    let mut m = module_new!("view-iter-outlives")?;
    two_block_function(&mut m.layout_token())?;
    let f = m.as_view().functions()?.next().expect("@f exists");

    let iterator = {
        let block = f
            .basic_blocks()
            .expect("coherent function body")
            .next()
            .expect("entry block");
        block.instructions()?
        // `block` is dropped here, before a single item is pulled.
    };
    assert_eq!(iterator.count(), 2, "entry holds `sum` and its `br`");
    Ok(())
}

/// The same law for the phi family: `incomings()` outlives the phi handle, and
/// composes under `flat_map` across a block's phis.
///
/// No upstream counterpart — see the module docs.
#[test]
fn phi_incomings_iterator_outlives_its_phi_handle() -> Result<(), IrError> {
    let mut m = module_new!("view-iter-phi")?;
    two_block_function(&mut m.layout_token())?;
    let f = m.as_view().functions()?.next().expect("@f exists");
    let join = f
        .basic_blocks()
        .expect("coherent function body")
        .nth(1)
        .expect("join block");

    let pairs: Vec<(Value<'_, _, ReadOnly>, _)> = join
        .instructions()?
        .filter_map(|instruction| match instruction.kind()? {
            InstructionKind::Phi(phi) => Some(phi),
            _ => None,
        })
        .flat_map(|phi| phi.incomings())
        .collect();
    assert_eq!(pairs.len(), 1, "join's parameter phi has one incoming edge");
    Ok(())
}
