//! Construction-only variant of block_call_typed.rs. See UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{IrBuilder, IrError, IrResult, Linkage, Module};

fn main() -> IrResult<()> {
    let mut m = Module::dynamic("prefix")?;
    let mut key = m.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("main", Linkage::External)?;
    let f = ir.resolve(f)?;
    let (n,) = f.params();
    let entry = f.append_basic_block(&mut key, "entry")?;
    let source = entry.id();
    let (head, (price,)) = IrBuilder::new_for::<i32>(&mut key)
        .append_block_typed::<(i32,), _, _>(f.as_function(), "head")?;
    let typed = head.id();
    IrBuilder::at_end(&mut key, entry)?.br_call(head.call((n,)))?;
    let b = IrBuilder::at_end(&mut key, head)?;
    let a = b.int_add(price, 1i32, "earlier")?;
    assert_eq!(ir.resolve(typed)?.id(), typed);
    // Exercise the current low-level PHI path. This is not a proposed public API.
    let phi = b.int_phi_dyn(ir.i32_type().as_dyn(), "manual")?;
    assert!(matches!(
        ir.resolve(typed),
        Err(IrError::RetiredBlockParameters)
    ));
    b.phi_add_incoming_from_value(b.resolve(phi)?.to_erased(), n, source)?;
    let sum = b.int_add(a, price, "later")?;
    b.ret(sum)?;
    m.verify_borrowed()?;
    println!("{m}");
    Ok(())
}
