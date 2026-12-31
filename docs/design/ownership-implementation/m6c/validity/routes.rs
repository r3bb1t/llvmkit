//! Standalone research caller, outside the test suite. See the accompanying
//! rule matrix for upstream Verifier.cpp anchors and exact revisions.
#![forbid(unsafe_code)]
use llvmkit_ir::{IrBuilder, IrError, Linkage, Module, ModuleFlagBehavior as Behavior};
fn inspect(case: &str, m: &Module<llvmkit_ir::DynBrand>) {
    println!("; case {case}\n{m}");
    eprintln!("{case}: {:?}", m.verify_borrowed());
}
fn main() -> Result<(), IrError> {
    for case in [
        "matching",
        "replacement",
        "open",
        "opposite",
        "malformed",
        "repeated",
    ] {
        let mut m = Module::dynamic("flags")?;
        let mut layout = m.layout_token();
        let key = layout.metadata_string("mode")?;
        let a = layout.metadata_string("A")?;
        let b = layout.metadata_string("B")?;
        let need_a = layout.metadata_tuple([key, a])?;
        if case == "malformed" {
            let flags = layout.get_or_insert_named_metadata("llvm.module.flags")?;
            layout.named_metadata_add_operand(flags, need_a)?;
        } else {
            layout.add_module_flag(Behavior::Require, "expectation", need_a)?;
            if case != "open" {
                layout.add_module_flag(Behavior::Error, "mode", a)?;
            }
            if case == "replacement" {
                layout.set_module_flag(Behavior::Error, "mode", b)?;
            }
            if case == "repeated" {
                layout.add_module_flag(Behavior::Error, "mode", a)?;
            }
            if case == "opposite" {
                let need_b = layout.metadata_tuple([key, b])?;
                layout.add_module_flag(Behavior::Require, "another", need_b)?;
            }
        }
        inspect(case, &m);
    }
    for case in ["tail_ok", "tail_gap", "tail_wrong", "scoped_gap"] {
        let mut m = Module::dynamic("tail")?;
        let mut layout = m.layout_token();
        let ir = layout.module();
        let callee = layout
            .globals()
            .add_typed_function::<i32, (), _>("callee", Linkage::External)?;
        let caller = layout
            .globals()
            .add_typed_function::<i32, (), _>("caller", Linkage::External)?;
        let entry = ir
            .resolve(caller)?
            .as_function()
            .append_basic_block(&mut layout, "entry")?;
        let mut block = IrBuilder::at_end(&mut layout, entry)?;
        let call = block.typed_call_builder(callee, ()).must_tail().build()?;
        let result = block.resolve(call)?.result().id();
        if case == "scoped_gap" {
            eprintln!("scoped admission: {:?}", block.with_position(|_| Ok(())));
        }
        if case == "tail_gap" {
            eprintln!(
                "ordinary add: {:?}",
                block.int_add(result, 1_i32, "gap").map(|_| ())
            );
        }
        if case == "tail_wrong" {
            block.ret(ir.i32_type().const_int(1_i32))?;
        } else {
            block.ret(result)?;
        }
        inspect(case, &m);
    }
    for case in [
        "switch_ok",
        "switch_repeat",
        "switch_to_entry",
        "switch_value",
    ] {
        let mut m = Module::dynamic("cases")?;
        let mut layout = m.layout_token();
        let ir = layout.module();
        let caller = layout
            .globals()
            .add_typed_function_of::<fn(i32) -> i32, _>("caller", Linkage::External)?;
        let (x,) = ir.resolve(caller)?.params();
        let entry = ir
            .resolve(caller)?
            .append_basic_block(&mut layout, "entry")?;
        let initial = entry.id();
        let end = ir.resolve(caller)?.append_basic_block(&mut layout, "end")?;
        let dst = end.id();
        IrBuilder::at_end(&mut layout, end)?.ret(x)?;
        let builder = IrBuilder::at_end(&mut layout, entry)?;
        let (_, sw) = builder.switch(x, dst, "")?;
        let sw = sw.add_case(0_i32, dst)?;
        let arm = if case == "switch_value" {
            sw.add_case(x, dst)
        } else {
            sw.add_case(
                if case == "switch_repeat" {
                    0_i32
                } else {
                    1_i32
                },
                if case == "switch_to_entry" {
                    initial
                } else {
                    dst
                },
            )
        };
        match arm {
            Ok(writer) => {
                writer.finish();
            }
            Err(e) => eprintln!("{case} add_case refused {e:?}"),
        }
        inspect(case, &m);
    }
    for case in [
        "physical",
        "logical_first",
        "logical_last",
        "logical_generic",
    ] {
        let mut m = Module::dynamic("logical")?;
        let mut layout = m.layout_token();
        let ir = layout.module();
        let one = layout.metadata_constant(ir.i32_type().const_int(1_i32))?;
        let key = "require-logical-pointer";
        if case == "logical_first" {
            layout.add_module_flag(Behavior::Error, key, one)?;
        }
        let f = layout
            .globals()
            .add_typed_function_of::<fn(i32) -> i32, _>("work", Linkage::External)?;
        let (x,) = ir.resolve(f)?.params();
        let entry = ir.resolve(f)?.append_basic_block(&mut layout, "entry")?;
        let block = IrBuilder::at_end(&mut layout, entry)?;
        let _slot = block.alloca(ir.i32_type(), "slot")?;
        block.ret(x)?;
        if case == "logical_last" {
            layout.add_module_flag(Behavior::Error, key, one)?;
        }
        if case == "logical_generic" {
            let name = layout.metadata_string(key)?;
            let tuple = layout.metadata_tuple([one, name, one])?;
            let flags = layout.get_or_insert_named_metadata("llvm.module.flags")?;
            layout.named_metadata_add_operand(flags, tuple)?;
        }
        inspect(case, &m);
    }
    Ok(())
}
