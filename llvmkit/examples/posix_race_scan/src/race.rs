use std::collections::HashSet;
use std::io::Write;
use std::ops::ControlFlow;

use llvmkit::ir::instr_types::Opcode;
use llvmkit::ir::{
    AddressSpace, AtomicOrdering, CallInst, CallingConv, Dyn, DynBrand, FunctionId, FunctionValue,
    GlobalId, GlobalVariable, InstructionKind, InstructionView, ModRefInfo, ModuleView, ReadOnly,
    ThreadLocalMode, Value, VerifiedRead,
};

use super::Error;

type Function = FunctionId<Dyn, DynBrand>;
type Global = GlobalId<DynBrand>;
type Call<'read> = CallInst<'read, Dyn, DynBrand, ReadOnly>;
type Callee<'read> = FunctionValue<'read, Dyn, DynBrand, ReadOnly>;
type Operand<'read> = Value<'read, DynBrand, ReadOnly>;

enum PosixCall {
    Create,
    Join,
    Lock,
    Unlock,
}

fn callee(call: Call<'_>) -> Option<Callee<'_>> {
    FunctionValue::try_from(call.callee().resolve_global_reference())
        .ok()
        .filter(|function| function.signature() == call.function_type())
}

impl PosixCall {
    fn classify(call: Call<'_>, callee: Callee<'_>) -> Option<Self> {
        if callee.entry_block().is_some()
            || call.calling_conv() != CallingConv::C
            || callee.calling_conv() != CallingConv::C
            || !callee.return_type().is_integer_of_width(32)
        {
            return None;
        }
        let mut arguments = call.args();
        match (callee.name().as_deref(), arguments.len()) {
            (Some("pthread_create"), 4) if arguments.all(|arg| arg.ty().is_pointer()) => {
                Some(Self::Create)
            }
            (Some("pthread_join"), 2) => Some(Self::Join),
            (Some("pthread_mutex_lock"), 1) if arguments.all(|arg| arg.ty().is_pointer()) => {
                Some(Self::Lock)
            }
            (Some("pthread_mutex_unlock"), 1) if arguments.all(|arg| arg.ty().is_pointer()) => {
                Some(Self::Unlock)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Read,
    Write,
}

#[derive(Clone, Copy)]
struct Site {
    function: Function,
    instruction: usize,
}

struct Access {
    global: Global,
    operation: Operation,
    ordering: AtomicOrdering,
    mutexes: Vec<Global>,
    site: Site,
}

impl Access {
    fn conflicts_with(&self, other: &Self) -> bool {
        self.global == other.global
            && (self.operation == Operation::Write || other.operation == Operation::Write)
            && (self.ordering == AtomicOrdering::NotAtomic
                || other.ordering == AtomicOrdering::NotAtomic)
            && !self
                .mutexes
                .iter()
                .any(|mutex| other.mutexes.contains(mutex))
    }
}

struct Worker {
    launch: usize,
    function: Function,
    accesses: Vec<Access>,
}

fn local_global(pointer: Operand<'_>) -> Option<GlobalVariable<'_, DynBrand, ReadOnly>> {
    GlobalVariable::try_from(pointer.resolve_global_reference())
        .ok()
        .filter(|global| {
            global.linkage().is_local()
                && global.has_initializer()
                && global.address_space() == AddressSpace::DEFAULT
                && global.thread_local_mode() == ThreadLocalMode::NotThreadLocal
                && !global.is_externally_initialized()
        })
}

fn record_access(
    instruction: InstructionView<'_, DynBrand, ReadOnly>,
    site: Site,
    mutexes: &HashSet<Global>,
    accesses: &mut Vec<Access>,
) -> ControlFlow<()> {
    let (pointer, ty, operation, ordering) = match instruction.kind() {
        Some(InstructionKind::Load(load)) => (
            load.pointer().as_erased(),
            load.loaded_ty(),
            Operation::Read,
            load.ordering(),
        ),
        Some(InstructionKind::Store(store)) => (
            store.pointer().as_erased(),
            store.value_operand().ty(),
            Operation::Write,
            store.ordering(),
        ),
        _ => return ControlFlow::Break(()),
    };
    if let Some(global) = local_global(pointer)
        && ty.is_integer_of_width(32)
        && global.value_type() == ty
    {
        if !global.is_constant() {
            accesses.push(Access {
                global: global.id(),
                operation,
                ordering,
                mutexes: mutexes.iter().copied().collect(),
                site,
            });
        }
        return ControlFlow::Continue(());
    }
    if InstructionView::try_from(pointer).is_ok_and(|base| base.opcode() == Opcode::Alloca) {
        return ControlFlow::Continue(());
    }
    ControlFlow::Break(())
}

struct Report<'read, 'out, W> {
    read: VerifiedRead<'read, DynBrand>,
    out: &'out mut W,
}

impl<W: Write> Report<'_, '_, W> {
    fn module(&self) -> ModuleView<'_, DynBrand> {
        self.read.module()
    }

    fn name(&self, function: Function) -> String {
        self.module()
            .view(function)
            .name()
            .unwrap_or_else(|| "<unnamed>".into())
    }

    fn gap(&mut self, site: Site, reason: &str) -> std::io::Result<()> {
        let function = self.name(site.function);
        writeln!(
            self.out,
            "Unassessed @{function} instruction {}: {reason}",
            site.instruction
        )
    }

    fn walk_worker(
        &mut self,
        function: Function,
        stack: &mut HashSet<Function>,
        mutexes: &mut HashSet<Global>,
        accesses: &mut Vec<Access>,
    ) -> Result<(), Error> {
        let body = self.read.module().view(function);
        let Some(block) = body.entry_block().filter(|_| {
            body.has_exact_definition() && body.basic_blocks().len() == 1 && stack.insert(function)
        }) else {
            let name = self.name(function);
            writeln!(
                self.out,
                "Unassessed @{name}: expected an exact, nonrecursive, single-block definition"
            )?;
            mutexes.clear();
            return Ok(());
        };
        for (index, instruction) in block.instructions().enumerate() {
            let site = Site {
                function,
                instruction: index,
            };
            if let Some(InstructionKind::Call(call)) = instruction.kind() {
                if let Some(callee) = callee(call) {
                    if callee.has_exact_definition() {
                        self.walk_worker(callee.id(), stack, mutexes, accesses)?;
                        continue;
                    }
                    let mutex = || {
                        call.args()
                            .next()
                            .and_then(local_global)
                            .filter(|global| !global.is_constant())
                            .map(GlobalVariable::id)
                    };
                    let recognized = match PosixCall::classify(call, callee) {
                        Some(PosixCall::Lock) => mutex().is_some_and(|id| mutexes.insert(id)),
                        Some(PosixCall::Unlock) => mutex().is_some_and(|id| mutexes.remove(&id)),
                        _ => false,
                    };
                    if recognized {
                        continue;
                    }
                }
                self.gap(site, "unmodeled call or mutex operation")?;
                mutexes.clear();
            } else if record_access(instruction, site, mutexes, accesses).is_break()
                && (self.read.memory_instruction(instruction)?.effects() != ModRefInfo::NoModRef
                    || matches!(instruction.kind(), Some(InstructionKind::Fence(_))))
            {
                self.gap(site, "memory access or synchronization outside the model")?;
                mutexes.clear();
            }
        }
        stack.remove(&function);
        Ok(())
    }

    fn workers(&mut self, entry: Function) -> Result<Vec<Worker>, Error> {
        let body = self.read.module().view(entry);
        let Some(block) = body
            .entry_block()
            .filter(|_| body.basic_blocks().len() == 1)
        else {
            let name = self.name(entry);
            writeln!(
                self.out,
                "Unassessed @{name}: expected a single-block coordinator"
            )?;
            return Ok(Vec::new());
        };
        let mut after_join = false;
        let mut workers = Vec::new();
        for (index, instruction) in block.instructions().enumerate() {
            let Some(InstructionKind::Call(call)) = instruction.kind() else {
                continue;
            };
            let site = Site {
                function: entry,
                instruction: index,
            };
            match callee(call).and_then(|callee| PosixCall::classify(call, callee)) {
                Some(PosixCall::Join) => after_join = true,
                Some(PosixCall::Create) if !after_join => {
                    let thread = call.args().nth(2).and_then(|value| {
                        FunctionValue::try_from(value.resolve_global_reference()).ok()
                    });
                    let Some(thread) = thread else {
                        self.gap(site, "worker entry is unresolved")?;
                        continue;
                    };
                    let function = thread.id();
                    let mut accesses = Vec::new();
                    self.walk_worker(
                        function,
                        &mut HashSet::new(),
                        &mut HashSet::new(),
                        &mut accesses,
                    )?;
                    workers.push(Worker {
                        launch: index,
                        function,
                        accesses,
                    });
                }
                Some(PosixCall::Create) => self.gap(site, "launch after join")?,
                _ => self.gap(site, "unmodeled coordinator call")?,
            }
        }
        Ok(workers)
    }
}

pub(super) fn report(
    read: VerifiedRead<'_, DynBrand>,
    entry: Function,
    out: &mut impl Write,
) -> Result<(), Error> {
    let mut report = Report { read, out };
    let coordinator = report.name(entry);
    writeln!(
        report.out,
        "Checking @{coordinator} workers, assuming successful POSIX thread and mutex operations"
    )?;
    let workers = report.workers(entry)?;
    let mut findings = 0;
    for (index, left) in workers.iter().enumerate() {
        for right in &workers[index + 1..] {
            for first in &left.accesses {
                for second in right
                    .accesses
                    .iter()
                    .filter(|other| first.conflicts_with(other))
                {
                    let global = report.module().view(first.global).name();
                    let global = global.as_deref().unwrap_or("<unnamed>");
                    writeln!(report.out, "Possible race on @{global}")?;
                    for (worker, access) in [(left, first), (right, second)] {
                        let thread = report.name(worker.function);
                        let function = report.name(access.site.function);
                        writeln!(
                            report.out,
                            "  @{coordinator} instruction {} starts @{thread}, @{function} instruction {} {}",
                            worker.launch,
                            access.site.instruction,
                            access.operation_label()
                        )?;
                    }
                    findings += 1;
                }
            }
        }
    }
    writeln!(
        report.out,
        "{findings} possible race(s) in modeled worker accesses"
    )?;
    Ok(())
}

impl Access {
    fn operation_label(&self) -> &'static str {
        match self.operation {
            Operation::Read => "read",
            Operation::Write => "write",
        }
    }
}
