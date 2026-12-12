//! Executable observations of outstanding M1–M3 defects in the feasibility slice.
//! Each mode prints what happened. It can emit the resulting IR for LLVM.

use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    BinaryOpcode, Dyn, DynBrand, FunctionAnalysis, FunctionAnalysisManager, FunctionAnalysisResult,
    FunctionView, IcmpFlags, IntPredicate, IrBuilder, IrBuilderFolder, IrResult, Module,
    OverflowFlags, Value, ir_builder::no_folder::NoFolder,
};

// llvmkit-specific case. LLVM's dominance verifier is the reference for
// the resulting invalid IR, while the triggering loan is unique to llvmkit.
const ERASED_ANCHOR: &str = "
define i32 @f(i32 %input) {
entry:
  %anchor = add i32 %input, 1
  ret i32 %anchor
}
";

// From llvm/test/Verifier/callbr.ll at llvmorg-22.1.4, with the
// intentionally invalid @foo call removed and the function name shortened.
const CALLBR_LANDINGPAD: &str = "
declare i32 @llvm.callbr.landingpad.i32(i32)
define i32 @f() {
entry:
  %0 = callbr i32 asm \"\", \"=r,!i\"()
          to label %asm.fallthrough [label %landingpad]

asm.fallthrough:
  ret i32 42

landingpad:
  %out = call i32 @llvm.callbr.landingpad.i32(i32 %0)
  ret i32 %out
}
";

struct Count;
struct InstructionCount(usize);

struct ReplacesSelf(usize);

struct FoldTo<'context>(Value<'context, DynBrand>);

impl<'context> IrBuilderFolder<'context, DynBrand> for FoldTo<'context> {
    fn fold_no_wrap_bin_op_dyn(
        &self,
        _: BinaryOpcode,
        _: Value<'context, DynBrand>,
        _: Value<'context, DynBrand>,
        _: OverflowFlags,
    ) -> IrResult<Option<Value<'context, DynBrand>>> {
        Ok(Some(self.0))
    }
}

impl<'context> FunctionAnalysisResult<'context, DynBrand> for InstructionCount {}

impl<'context> FunctionAnalysis<'context, DynBrand> for Count {
    type Result = InstructionCount;

    fn run<'read>(
        &self,
        function: FunctionView<'read, DynBrand>,
        _: &mut FunctionAnalysisManager<'context, DynBrand>,
    ) -> IrResult<InstructionCount>
    where
        'context: 'read,
    {
        Ok(InstructionCount(
            function
                .basic_blocks()
                .map(|block| block.instructions().count())
                .sum(),
        ))
    }
}

impl<'context> FunctionAnalysis<'context, DynBrand> for ReplacesSelf {
    type Result = InstructionCount;

    fn run<'read>(
        &self,
        _: FunctionView<'read, DynBrand>,
        manager: &mut FunctionAnalysisManager<'context, DynBrand>,
    ) -> IrResult<InstructionCount>
    where
        'context: 'read,
    {
        if self.0 == 1 {
            manager.register_pass(ReplacesSelf(2));
        }
        Ok(InstructionCount(self.0))
    }
}

fn emit(landingpad: bool, print_ir: bool) -> Result<(), Box<dyn std::error::Error>> {
    let input = if landingpad {
        CALLBR_LANDINGPAD
    } else {
        ERASED_ANCHOR
    };
    let mut module = parse_dynamic(input.as_bytes())?.verify()?.unverify();
    let mut layout = module.layout_token();
    let ir = layout.module();
    let block = ir
        .as_view()
        .functions()
        .last()
        .ok_or("no function")?
        .basic_blocks()
        .last()
        .ok_or("no block")?;
    let anchor = block.placed_instructions().next().ok_or("no anchor")?;
    let anchor_value = anchor.instruction().to_erased().id();
    let mut cursor =
        IrBuilder::<_, _, _, Dyn>::with_folder(&mut layout, NoFolder).position_before(anchor)?;
    let written = cursor.with_position(|builder| {
        if landingpad {
            builder.int_add(1i32, 2i32, "probe")?;
        } else {
            builder.int_cmp_erased(
                IntPredicate::Eq,
                anchor_value,
                anchor_value,
                IcmpFlags::default(),
                "probe",
            )?;
        }
        Ok(())
    });
    if print_ir {
        print!("{module}");
    } else {
        println!("scoped emission {written:?}");
        println!("llvmkit verifier {:?}", module.verify().map(|_| ()));
    }
    Ok(())
}

fn stale() -> Result<(), Box<dyn std::error::Error>> {
    let mut module = parse_dynamic(ERASED_ANCHOR.as_bytes())?
        .verify()?
        .unverify();
    let mut manager = FunctionAnalysisManager::new();
    manager.register_pass(Count);
    let before = {
        let function = module.as_view().functions().next().ok_or("no function")?;
        manager.result::<Count, _>(function)?.0
    };
    {
        let mut layout = module.layout_token();
        let ir = layout.module();
        let function = ir.as_view().functions().next().ok_or("no function")?;
        let anchor = function
            .entry_block()
            .and_then(|block| block.placed_instructions().last())
            .ok_or("no terminator")?;
        let data = ir.i32_type();
        let mut cursor = IrBuilder::<_, _, _, Dyn>::with_folder(&mut layout, NoFolder)
            .position_before(anchor)?;
        cursor.with_position(|cursor| {
            cursor.int_add(data.const_int(1u32), data.const_int(2u32), "probe")?;
            Ok(())
        })?;
    }
    let function = module.as_view().functions().next().ok_or("no function")?;
    let live = function
        .basic_blocks()
        .map(|block| block.instructions().count())
        .sum::<usize>();
    let cached = manager.result::<Count, _>(function)?.0;
    println!("before {before}, live {live}, queried {cached}");
    Ok(())
}

fn replaced_provider() -> Result<(), Box<dyn std::error::Error>> {
    let module = parse_dynamic(ERASED_ANCHOR.as_bytes())?.verify()?;
    let function = module.as_view().functions().next().ok_or("no function")?;
    let mut manager = FunctionAnalysisManager::new();
    manager.register_pass(ReplacesSelf(1));
    let first = manager.result::<ReplacesSelf, _>(function)?.0;
    let second = manager.result::<ReplacesSelf, _>(function)?.0;
    println!("original {first}, replacement registered as 2, subsequent query {second}");
    Ok(())
}

fn wrong_owner() -> IrResult<()> {
    let owner = Module::dynamic("owner");
    let other = Module::dynamic("other");
    let global = owner.add_global("target", 0i32)?;
    let view = owner.view(global);
    let before = view.is_dso_local();
    view.set_dso_local(&other, true);
    let after = view.is_dso_local();
    println!("owning module's global before {before}, after {after}");
    Ok(())
}

fn ordinary_fold() -> Result<(), Box<dyn std::error::Error>> {
    let mut module = parse_dynamic(ERASED_ANCHOR.as_bytes())?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = ir.as_view().functions().next().ok_or("no function")?;
    let anchor = function
        .entry_block()
        .and_then(|block| block.placed_instructions().next())
        .ok_or("no anchor")?;
    let later = ir.view(anchor.instruction().to_erased().id());
    let mut cursor = IrBuilder::<_, _, _, Dyn>::with_folder(&mut layout, FoldTo(later))
        .position_before(anchor)?;
    let scoped = cursor.with_position(|builder| builder.int_add(1i32, 2i32, "fold").map(|_| ()));
    let ordinary = cursor.int_add(1i32, 2i32, "fold")?;
    cursor.icmp_eq(ordinary, 0i32, "use")?;
    println!("scoped fold {scoped:?}");
    println!("ordinary fold accepted its own anchor as a substitute");
    println!("llvmkit verifier {:?}", module.verify().map(|_| ()));
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("erased-anchor") => emit(false, args.next().as_deref() == Some("ir")),
        Some("callbr-landingpad") => emit(true, args.next().as_deref() == Some("ir")),
        Some("stale-analysis") => stale(),
        Some("replaced-provider") => replaced_provider(),
        Some("wrong-owner") => Ok(wrong_owner()?),
        Some("ordinary-fold") => ordinary_fold(),
        _ => Err(
            "choose erased-anchor, callbr-landingpad, stale-analysis, replaced-provider, wrong-owner or ordinary-fold"
                .into(),
        ),
    }
}
