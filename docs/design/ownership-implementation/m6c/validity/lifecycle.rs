//! Current public surfaces. Compare the emitted text using inspect.rs.
#![forbid(unsafe_code)]
use llvmkit_ir::{DynBrand, IrBuilder, IrError, Linkage, Module};

fn observe(label: &str, m: &Module<DynBrand>) {
    println!("; case {label}\n{m}");
    eprintln!("{label} {:?}", m.verify_borrowed());
}
fn main() -> Result<(), IrError> {
    use llvmkit_ir::{AttrIndex, AttrKind, Attribute, CallingConv};
    for case in [
        "edit_integer",
        "edit_both",
        "edit_vararg",
        "edit_common",
        "edit_appending",
    ] {
        let mut m = Module::dynamic("config")?;
        let mut layout = m.layout_token();
        let ir = layout.module();
        let ty = ir.i32_type();
        let args = [ty.as_type()];
        let sig = if case == "edit_vararg" {
            ir.variadic_function_type(ty, args)?
        } else {
            ir.function_type(ty, args)?
        };
        let id = layout
            .globals()
            .function_builder::<i32, _>("lookup", sig)
            .build()?;
        let mut m = m.verify()?.unverify();
        let mut layout = m.layout_token();
        let mut edit = layout.globals().edit_function(id)?;
        let slot = AttrIndex::Param(0);
        let attr = |kind| Attribute::enum_attr(kind).unwrap();
        match case {
            "edit_integer" => edit.add_attribute(slot, attr(AttrKind::NoAlias))?,
            "edit_both" => {
                edit.add_attribute(slot, attr(AttrKind::Sext))?;
                edit.add_attribute(slot, attr(AttrKind::Zext))?;
            }
            "edit_vararg" => edit.set_calling_conv(CallingConv::FAST)?,
            "edit_common" => edit.set_linkage(Linkage::Common)?,
            "edit_appending" => edit.set_linkage(Linkage::Appending)?,
            _ => unreachable!(),
        }
        observe(case, &m);
        m.verify()?;
    }
    let mut m = Module::dynamic("body")?;
    observe("empty", &m);
    let mut layout = m.layout_token();
    let f = layout
        .globals()
        .add_typed_function::<i32, (), _>("f", Linkage::External)?;
    observe("declaration", &m);
    let mut layout = m.layout_token();
    let ir = layout.module();
    let g = layout
        .globals()
        .add_typed_function::<i32, (), _>("g", Linkage::External)?;
    let entry = ir
        .resolve(g)?
        .as_function()
        .append_basic_block(&mut layout, "entry")?;
    let b = IrBuilder::at_end(&mut layout, entry)?;
    let call = b.typed_call_builder(f, ()).build()?;
    let r = b.resolve(call)?.result().id();
    b.ret(r)?;
    observe("forward", &m);
    let mut m = m.verify()?.unverify();
    let mut layout = m.layout_token();
    layout
        .globals()
        .edit_function(f.as_function())?
        .set_linkage(Linkage::Internal)?;
    observe("internal", &m);
    let mut m = m.verify()?.unverify();
    let mut layout = m.layout_token();
    let ir = layout.module();
    let bb = ir
        .resolve(f)?
        .as_function()
        .append_basic_block(&mut layout, "entry")?;
    let block = bb.id();
    std::mem::forget(IrBuilder::at_end(&mut layout, bb)?);
    observe("abandoned", &m);
    let mut layout = m.layout_token();
    let ir = layout.module();
    IrBuilder::new_for::<i32>(&mut layout)
        .position_at_end_dyn(block)?
        .ret(ir.i32_type().const_int(7_i32))?;
    observe("repaired", &m);
    let mut m = m.verify()?.unverify();
    for (label, linkage) in [
        ("weak_body", Linkage::ExternalWeak),
        ("common_body", Linkage::Common),
        ("appending_body", Linkage::Appending),
        ("external_body", Linkage::External),
    ] {
        let mut layout = m.layout_token();
        let outcome = layout
            .globals()
            .edit_function(f.as_function())?
            .set_linkage(linkage);
        eprintln!("edit_{label} {outcome:?}");
        observe(label, &m);
    }
    Ok(())
}
