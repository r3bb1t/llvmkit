use super::ValueSymbolTable;
use crate::value::ValueSlot;
use crate::{BuilderError, IrError, IrResult};

/// llvmkit-specific. LLVM's `ValueSymbolTable::makeUniqueName` in
/// `llvm/lib/IR/ValueSymbolTable.cpp` wraps `LastUnique` and keeps searching.
/// The checked writer must refuse a full cycle before publishing an edit.
#[test]
fn a_full_suffix_cycle_refuses_insertion_without_changing_bindings() {
    let table = ValueSymbolTable {
        test_suffix_mask: Some(0b11),
        ..ValueSymbolTable::new()
    };
    for (index, name) in ["sum", "sum0", "sum1", "sum2", "sum3"]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            table.create_value_name(name, ValueSlot::from_index(index), false),
            name
        );
    }
    table.last_unique.set(2);
    let before = table.by_name.borrow().clone();
    let result = table.insert_local_name("sum", |_| -> IrResult<(ValueSlot, ())> {
        panic!("no spelling is available for publication")
    });
    assert!(matches!(
        result,
        Err(IrError::Builder(BuilderError::InstructionNameExhausted))
    ));
    assert_eq!(*table.by_name.borrow(), before);
    assert_eq!(table.last_unique.get(), 2);

    // The starting suffix is the last candidate before exhaustion.
    table.remove_value_name("sum2", ValueSlot::from_index(3));
    let slot = ValueSlot::from_index(5);
    let name = table
        .insert_local_name("sum", |name| Ok::<_, IrError>((slot, name)))
        .expect("reuse the last vacancy in the cycle");
    assert_eq!(name, "sum2");
    assert_eq!(table.lookup("sum2"), Some(slot));
}
