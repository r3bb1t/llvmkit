use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    only_used_by_lifetime_markers, only_used_by_lifetime_markers_or_droppable_instructions,
};

/// Checks the global initializer use from
/// `llvm/test/Assembler/2009-02-28-StripOpaqueName.ll` against
/// `ValueTracking.cpp::onlyUsedByLifetimeMarkersOrDroppableInstsHelper`.
#[test]
fn global_initializer_is_not_a_marker_use() {
    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Assembler/2009-02-28-StripOpaqueName.ll"
    ))
    .unwrap()
    .verify()
    .unwrap();
    let global = module
        .resolve(module.global("g1").unwrap())
        .expect("live ID")
        .as_erased();
    assert!(!only_used_by_lifetime_markers(global));
    assert!(!only_used_by_lifetime_markers_or_droppable_instructions(
        global
    ));
}
