//! No upstream counterpart. LLVM has no CFG edit plan or linear reservation.

use llvmkit_ir::{CfgBlockPlacement, CfgEdgeTarget, CfgEditPlan, CfgTerminator, DynBrand};

fn main() {
    let mut plan = CfgEditPlan::<DynBrand>::new().expect("plan identity");
    let block = plan.reserve_block(CfgBlockPlacement::End, "loop");
    let target = block.id();
    let _ = plan.terminate_block(block, CfgTerminator::Branch(CfgEdgeTarget::Planned(target)));
    let _ = plan.terminate_block(block, CfgTerminator::Branch(CfgEdgeTarget::Planned(target)));
}
