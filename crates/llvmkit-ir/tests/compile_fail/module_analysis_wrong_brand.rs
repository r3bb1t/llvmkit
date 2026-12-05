//! llvmkit-specific branding check for the eager call graph and global effects.

use llvmkit_ir::{CallGraph, FunctionId, GlobalId, GlobalsModRef, ModuleBrand};

struct Left;
impl ModuleBrand for Left {}

struct Right;
impl ModuleBrand for Right {}

fn queries(
    graph: &CallGraph<Left>,
    effects: &GlobalsModRef<Left>,
    local_function: FunctionId<(), Left>,
    foreign_function: FunctionId<(), Right>,
    foreign_global: GlobalId<Right>,
) {
    let _ = graph.callees(foreign_function);
    let _ = effects.global_mod_ref(local_function, foreign_global);
}

fn main() {}
