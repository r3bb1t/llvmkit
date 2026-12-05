use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;

use llvmkit::ir::instr_types::Opcode;
use llvmkit::ir::{
    AtomicOrdering, CallGraph, CallGraphEdge, CallTarget, DominatorTree, Dyn, DynBrand, FunctionId,
    GlobalVariable, InstructionKind, InstructionView, MAX_LOOKUP_SEARCH_DEPTH, ModRefInfo,
    ReadOnly, VerifiedRead, underlying_object,
};

use super::Error;

#[derive(Clone, Copy)]
struct Site {
    block: usize,
    instruction: usize,
}

impl std::fmt::Display for Site {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "block {}, instruction {}",
            self.block, self.instruction
        )
    }
}

enum Access {
    Read(AtomicOrdering),
    Write(AtomicOrdering),
    ReadWrite,
    Other,
}

impl Access {
    fn classify(instruction: InstructionView<'_, DynBrand, ReadOnly>) -> Self {
        match instruction.kind() {
            Some(InstructionKind::Load(load)) => Self::Read(load.ordering()),
            Some(InstructionKind::Store(store)) => Self::Write(store.ordering()),
            Some(InstructionKind::AtomicCmpXchg(_) | InstructionKind::AtomicRmw(_)) => {
                Self::ReadWrite
            }
            _ => Self::Other,
        }
    }
}

impl std::fmt::Display for Access {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read(AtomicOrdering::NotAtomic) => out.write_str("read"),
            Self::Write(AtomicOrdering::NotAtomic) => out.write_str("write"),
            Self::Read(ordering) => write!(out, "atomic read ({ordering})"),
            Self::Write(ordering) => write!(out, "atomic write ({ordering})"),
            Self::ReadWrite => out.write_str("atomic read/possible write"),
            Self::Other => out.write_str("memory access"),
        }
    }
}

/// Trace reachable direct calls and report named objects only when the pointer
/// walk identifies one. Keep unresolved call and memory effects visible.
pub(super) fn write(
    read: VerifiedRead<'_, DynBrand>,
    root: FunctionId<Dyn, DynBrand>,
    out: &mut impl Write,
) -> Result<(), Error> {
    let module = read.module();
    let graph = CallGraph::new(read)?;
    let mut pending = VecDeque::from([root]);
    let mut seen = HashSet::from([root]);
    let label = |function: FunctionId<Dyn, DynBrand>| {
        module
            .view(function)
            .name()
            .unwrap_or_else(|| "<unnamed>".into())
    };
    writeln!(out, "Entry @{}", label(root))?;

    while let Some(function) = pending.pop_front() {
        let body = module.view(function);
        let dominators = DominatorTree::new(body);
        let caller = label(function);
        let mut call_sites = HashMap::new();
        for (block_index, block) in body.basic_blocks().enumerate() {
            if !dominators.is_reachable_from_entry(&block) {
                continue;
            }
            for (instruction_index, instruction) in block.instructions().enumerate() {
                let site = Site {
                    block: block_index,
                    instruction: instruction_index,
                };
                let memory = read.memory_instruction(instruction)?;
                if let Some(bounds) = memory.call_effects() {
                    call_sites.insert(instruction.to_erased().id(), (site, bounds));
                    continue;
                }
                if let Some(location) = memory.single_access_location() {
                    let pointer = module.view(location.pointer()).as_erased();
                    let object = underlying_object(pointer, MAX_LOOKUP_SEARCH_DEPTH);
                    if let Ok(global) = GlobalVariable::try_from(object) {
                        let name = global.name();
                        let global = name.as_deref().unwrap_or("<unnamed>");
                        let access = Access::classify(instruction);
                        writeln!(out, "@{caller} {site}: {access} @{global}")?;
                    } else if !InstructionView::try_from(object)
                        .is_ok_and(|base| base.opcode() == Opcode::Alloca)
                    {
                        writeln!(out, "@{caller} {site}: unresolved memory address")?;
                    }
                } else if memory.effects() != ModRefInfo::NoModRef {
                    writeln!(
                        out,
                        "@{caller} {site}: opaque memory effects ({:?})",
                        memory.effects()
                    )?;
                }
            }
        }
        for edge in graph.callees(function)?.unwrap_or_default() {
            match *edge {
                CallGraphEdge::Call { site, target } => {
                    let Some(&(position, effects)) = call_sites.get(&site) else {
                        continue;
                    };
                    match target {
                        CallTarget::Function(callee)
                            if module.view(callee).has_exact_definition() =>
                        {
                            writeln!(out, "@{caller} {position}: calls @{}", label(callee))?;
                            if seen.insert(callee) {
                                pending.push_back(callee);
                            }
                        }
                        CallTarget::Function(callee) => writeln!(
                            out,
                            "@{caller} {position}: opaque call to @{} ({effects})",
                            label(callee)
                        )?,
                        CallTarget::External => {
                            writeln!(out, "@{caller} {position}: unresolved call ({effects})")?;
                        }
                    }
                }
                CallGraphEdge::Callback(callback) => writeln!(
                    out,
                    "@{caller}: callback edge to @{} without a call-site location",
                    label(callback)
                )?,
                CallGraphEdge::ExternalDeclaration => {}
            }
        }
    }
    writeln!(out, "Race status: unassessed")?;
    Ok(())
}
