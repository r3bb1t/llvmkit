//! D7 production controls. See UPSTREAM.md. Pass entry is used solely for checked cloning.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    Analyses, DynBrand, FunctionPhases, IrBuilder, IrError, IrResult, Linkage, Module, ModuleBrand,
    PatchBody, iter::BlockCursor, iterative_patch, run_function_pass,
};
use precision::{Identity, edges, instruction_id};
use std::collections::HashSet;

// Nontrivial subtyping exists even among 'static brand types. The positive
// control accepts the direction that the ID/key controls must reject.
pub struct Nom<T>(std::marker::PhantomData<T>);
impl<T: 'static> ModuleBrand for Nom<T> {}
pub type General = Nom<fn(&u8)>;
pub type Particular = Nom<fn(&'static u8)>;
pub fn covariant(x: General) -> Particular {
    x
}
pub fn same_key(x: Identity<General>) -> Identity<General> {
    x
}
pub fn same_id(x: llvmkit_ir::IntValueId<i32, General>) -> llvmkit_ir::IntValueId<i32, General> {
    x
}

struct Brand;
impl ModuleBrand for Brand {}

fn exercise<B: ModuleBrand>(
    mut module: Module<B>,
) -> IrResult<(Module<B>, Identity<B>, Identity<B>)> {
    let (old, new, old_value, new_value) = {
        let mut key = module.layout_token();
        let m = key.module();
        let id = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
        let f = m.resolve(id)?;
        let (x,) = f.params();
        let entry = f.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::at_end(&mut key, entry)?;
        let a = b.int_add(x, 1_i32, "tmp")?;
        let (inst, cursor) = BlockCursor::at_start(b.into_insert_block()).step().unwrap();
        let old = instruction_id(inst.as_view());
        let copied = old;
        let block = cursor.into_block();
        let floating = inst.detach_from_parent(&mut key)?;
        assert!(old.observe(m.as_view())?.placed().is_none());
        let placed = floating.append_to(&mut key, &block)?;
        assert_eq!(copied.key(), instruction_id(placed.as_view()).key());
        placed.erase_from_parent(&mut key)?;
        let b = IrBuilder::at_end(&mut key, block)?;
        let z = b.int_add(x, 1_i32, "tmp")?;
        let (inst, cursor) = BlockCursor::at_start(b.into_insert_block()).step().unwrap();
        let new = instruction_id(inst.as_view());
        assert_ne!(old.key(), new.key());
        assert_ne!(a.as_dyn(), z.as_dyn());
        assert_eq!(m.resolve(z.as_dyn())?.id(), z.as_dyn());
        let b = IrBuilder::at_end(&mut key, cursor.into_block())?;
        b.ret(z)?;
        (old, new, a, z)
    };
    let moved = Box::new(module);
    assert!(matches!(
        old.observe(moved.as_view()),
        Err(IrError::ErasedValueId)
    ));
    assert!(matches!(
        moved.resolve(old_value.as_dyn()),
        Err(IrError::ErasedValueId)
    ));
    assert_eq!(moved.resolve(new_value)?.id(), new_value);
    assert!(new.observe(moved.as_view())?.placed().is_some());
    Ok((*moved, old.key(), new.key()))
}

fn main() -> IrResult<()> {
    let (a, past, current) = exercise(Module::dynamic("a")?)?;
    let (_b, other_past, other_current) = exercise(Module::dynamic("b")?)?;
    assert_eq!(
        HashSet::from([past, current, other_past, other_current, current]).len(),
        4
    );
    let retired = exercise(Module::branded::<Brand, _>("first")?)?.2;
    let reissued = exercise(Module::branded::<Brand, _>("second")?)?.2;
    assert_ne!(retired, reissued);

    let module = a.verify()?;
    let f = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let entry = editor.function().entry_block()?.unwrap();
                let mut instructions = entry.instructions()?;
                let original = instructions.next().unwrap();
                let ret = instructions.next().unwrap();
                let result = editor.clone_computation_before(
                    original.as_computation().unwrap(),
                    ret.placed().unwrap(),
                    "copy",
                )?;
                let mut after = entry.instructions()?;
                let first = after.next().unwrap();
                let copy = after.next().unwrap();
                assert_eq!(current, instruction_id(first).key());
                assert_ne!(current, instruction_id(copy).key());
                assert_eq!(result, copy.to_erased().id());
                let keys =
                    |i| -> IrResult<Vec<_>> { Ok(edges(i)?.map(|e| e.operand_key()).collect()) };
                assert_eq!(keys(first.classify())?, keys(copy.classify())?);
                Ok(())
            })
        },
    );
    let out = run_function_pass(pass, module, f, &mut Analyses::new())?.verify()?;
    println!("; case clone\n{out}");
    Ok(())
}
