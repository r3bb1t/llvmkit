//! Actual dependency. No imports from the speculative Rust emitter.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    AddInst, Capability, Classified, Dyn, DynBrand, Emission, IntValue, IrBuilder, IrResult,
    Linkage, Module, OperandRole, ReadOnly,
};
fn add(x: AddInst<'_, i32, DynBrand, ReadOnly>) {
    let pair = x.operands();
    assert_eq!(pair.lhs().id(), x.lhs().id());
    assert_eq!(pair.rhs().id(), x.rhs().id());
}
fn roles<C: Capability>(x: Classified<'_, DynBrand, C>) -> IrResult<usize> {
    let mut count = 0;
    for operand in x.operand_occurrences()? {
        if matches!(operand.role(), OperandRole::Left | OperandRole::Right) {
            count += 1;
        }
    }
    Ok(count)
}
// A deliberately narrow adapter. Construction only from a verified owner.
mod checked {
    use super::*;
    use llvmkit_ir::{AddId, IntValueId, Verified};
    pub enum Role {
        Left,
        Right,
    }
    pub struct Sum<'a>(AddInst<'a, i32, DynBrand, ReadOnly>);
    pub fn resolve(m: &Module<DynBrand, Verified>, id: AddId<i32, DynBrand>) -> IrResult<Sum<'_>> {
        Ok(Sum(m.resolve(id)?))
    }
    pub trait Occurrences {
        type Item;
        fn operands(&self) -> impl Iterator<Item = Self::Item>;
    }
    impl Occurrences for Sum<'_> {
        type Item = (Role, IntValueId<i32, DynBrand>);
        fn operands(&self) -> impl Iterator<Item = Self::Item> {
            [
                (Role::Left, self.0.lhs().id()),
                (Role::Right, self.0.rhs().id()),
            ]
            .into_iter()
        }
    }
    pub fn count(x: &impl Occurrences) -> usize {
        x.operands().count()
    }
}
fn main() -> IrResult<()> {
    let mut module = Module::dynamic("current")?;
    let mut layout = module.layout_token();
    let m = layout.module();
    let ty = m.i32_type();
    let sig = m.function_type(ty, [ty.as_type(), ty.as_type()])?;
    let id = layout
        .globals()
        .add_function_dyn("rebuild", sig, Linkage::External)?;
    let f = m.resolve(id)?;
    let block = f.append_basic_block(&mut layout, "entry")?;
    let left: IntValue<'_, i32, _> = f.param(0)?.try_into()?;
    let right: IntValue<'_, i32, _> = f.param(1)?.try_into()?;
    let b = IrBuilder::new_for::<Dyn>(&mut layout).try_position_at_end(block)?;
    let Emission::Inserted(first) = b.int_add_outcome(left, right)? else {
        panic!("expected add")
    };
    let pair = b.resolve(first)?.operands().swapped();
    let Emission::Inserted(rebuilt) = b.int_add_outcome(pair.lhs(), pair.rhs())? else {
        panic!("expected swapped add")
    };
    let twice = b.int_add(first.result_id(), rebuilt.result_id(), "twice")?;
    b.ret(twice)?;
    let m = module.verify()?;
    let observed = m.resolve(rebuilt)?;
    add(observed);
    let admitted = checked::resolve(&m, rebuilt)?;
    assert_eq!(checked::count(&admitted), 2);
    assert_eq!(roles(observed.as_view().classify())?, 2);
    assert_eq!(observed.lhs().id(), m.resolve(first)?.rhs().id());
    assert_eq!(observed.rhs().id(), m.resolve(first)?.lhs().id());
    let ir = std::fs::read_to_string("evidence/records.ll").unwrap();
    let imported = llvmkit_asmparser::parser::parse_dynamic(ir).unwrap();
    let key = imported.function_dyn("increment").unwrap();
    let function = imported.resolve(key)?;
    let mut uses = 0;
    for block in function.basic_blocks()? {
        for inst in block.instructions()? {
            let op = inst.classify();
            uses += op
                .operand_occurrences()?
                .filter(|u| matches!(u.role(), OperandRole::Address))
                .count();
        }
    }
    assert_eq!(uses, 2);
    imported.verify()?;
    print!("{m}");
    Ok(())
}
