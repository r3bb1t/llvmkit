//! llvmkit-specific lifetime check for a direct alias query (D1, D8).

use llvmkit_ir::{AAResults, Dyn, DynBrand, FunctionId, IrResult, Module, Verified};

fn query_then_edit(
    owner: Module<DynBrand, Verified>,
    function: FunctionId<Dyn, DynBrand>,
) -> IrResult<()> {
    let read = owner.verified_read();
    let query = AAResults::without_providers(&read, function)?;
    let _editable = owner.unverify();
    let _query = query;
    Ok(())
}

fn main() {}
