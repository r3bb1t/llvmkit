//! Transfer a non-operand simplification through the production callback. See UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    CastOpcode, DynBrand, FoldWriter, IntValue, IntValueId, IrBuilder, IrBuilderFolder, IrResult,
    Linkage, Module, Type, Value,
};

type Input<'m> = IntValue<'m, bool, DynBrand>;
type Wide = IntValueId<i32, DynBrand>;

// In production this relationship would come from an admitted cast observation.
// Both inputs in this trial are arguments of the same function, available in the tail.
struct Extension<'m> {
    original: Input<'m>,
    extended: Wide,
}

impl<'m> Extension<'m> {
    fn inverse(&self, operand: Wide) -> Option<Input<'m>> {
        (operand == self.extended).then_some(self.original)
    }
}

// The existing erased trait is isolated here. Nothing in the rule or caller consumes it.
impl<'m> IrBuilderFolder<'m, DynBrand> for Extension<'m> {
    fn fold_cast_dyn(
        &self,
        _: FoldWriter<'_, DynBrand>,
        opcode: CastOpcode,
        operand: Value<'m, DynBrand>,
        dest: Type<'m, DynBrand>,
    ) -> IrResult<Option<Value<'m, DynBrand>>> {
        if opcode != CastOpcode::Trunc || dest != self.original.ty().as_type() {
            return Ok(None);
        }
        let Ok(input) = IntValue::<'m, i32, DynBrand>::try_from(operand) else {
            return Ok(None);
        };
        Ok(self.inverse(input.id()).map(|v| v.as_erased()))
    }
}

fn main() -> IrResult<()> {
    let mut module = Module::dynamic("inverse")?;
    {
        let mut key = module.layout_token();
        let m = key.module();
        let function = key
            .globals()
            .add_typed_function::<bool, (bool, i32), _>("recover", Linkage::External)?;
        let f = m.resolve(function)?;
        let (original, other) = f.params();
        let entry = f.append_basic_block(&mut key, "entry")?;
        let tail = f.append_basic_block(&mut key, "tail")?;
        let b = IrBuilder::at_end(&mut key, entry)?;
        let extended = b.zext(original, m.i32_type(), "extended")?;
        b.br(tail.id())?;
        let rule = Extension { original, extended };
        let b = IrBuilder::with_folder(&mut key, rule).try_position_at_end(tail)?;
        let unchanged = b.trunc(other, m.bool_type(), "kept")?;
        let recovered = b.trunc(extended, m.bool_type(), "removed")?;
        assert_eq!(recovered, original.id());
        assert_ne!(unchanged, recovered);
        b.ret(recovered)?;
    }
    let ir = module.verify()?.to_string();
    assert_eq!(ir.matches("trunc i32").count(), 1);
    assert!(ir.contains("kept") && !ir.contains("removed"));
    println!("; case inverse\n{ir}");
    Ok(())
}
