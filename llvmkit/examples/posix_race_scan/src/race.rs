mod memory;
mod posix;
mod render;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use llvmkit::ir::{
    Branded, Dyn, FunctionId, InstructionKind, InstructionView, IrResult, ModRefInfo, ModuleBrand,
    ReadOnly, TerminatorKind, ValueId, VerifiedRead,
};

use memory::{Access, Effect, MemoryGap, local_global};
use posix::{Call, CallDecodeError, CallGap, Callback, Mutex};

type Function<B> = FunctionId<Dyn, B>;

#[derive(Branded)]
struct Site<B: ModuleBrand> {
    function: Function<B>,
    index: usize,
    instruction: ValueId<B>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BodyGap {
    Inexact,
    ControlFlow,
    Recursion,
}

enum Reason<B: ModuleBrand> {
    Call(CallGap),
    Memory(MemoryGap),
    CoordinatorMemory,
    CoordinatorCall,
    ControlTransfer,
    NestedThreadOperation,
    LockProtocol,
    AfterJoin(Site<B>),
}

enum Gap<B: ModuleBrand> {
    Body {
        function: Function<B>,
        reason: BodyGap,
        caller: Option<Site<B>>,
    },
    Instruction {
        site: Site<B>,
        reason: Reason<B>,
    },
}

/// Mutexes definitely held on the modeled path. After a gap, further successful
/// acquisitions can establish protection again even while other locks are unknown.
#[derive(Branded)]
#[branded(Clone, Default)]
struct Lockset<B: ModuleBrand> {
    known: HashSet<Mutex<B>>,
    incomplete_since: Option<Site<B>>,
}

impl<B: ModuleBrand> Lockset<B> {
    fn invalidate(&mut self, site: Site<B>) {
        self.known.clear();
        self.incomplete_since = Some(site);
    }
}

struct Observation<B: ModuleBrand> {
    access: Access<B>,
    site: Site<B>,
    calls: Vec<Site<B>>,
    locks: Lockset<B>,
}

struct Worker<B: ModuleBrand> {
    entry: Callback<B>,
    launch: Site<B>,
    accesses: Vec<Observation<B>>,
    gaps: Vec<Gap<B>>,
}

pub(super) struct Scan<B: ModuleBrand> {
    coordinator: Function<B>,
    workers: Vec<Worker<B>>,
    gaps: Vec<Gap<B>>,
}

struct Witness<'scan, B: ModuleBrand> {
    worker: &'scan Worker<B>,
    observation: &'scan Observation<B>,
}

struct Finding<'scan, B: ModuleBrand> {
    first: Witness<'scan, B>,
    second: Witness<'scan, B>,
}

impl<B: ModuleBrand> Scan<B> {
    fn findings(&self) -> impl Iterator<Item = Finding<'_, B>> {
        self.workers.iter().enumerate().flat_map(|(index, left)| {
            self.workers[index + 1..]
                .iter()
                .flat_map(move |right| left.conflicts_with(right))
        })
    }
}

impl<B: ModuleBrand> Worker<B> {
    fn conflicts_with<'scan>(
        &'scan self,
        other: &'scan Self,
    ) -> impl Iterator<Item = Finding<'scan, B>> {
        self.accesses.iter().flat_map(move |first| {
            other.accesses.iter().filter_map(move |second| {
                (first.access.conflicts_with(&second.access)
                    && first.locks.known.is_disjoint(&second.locks.known))
                .then_some(Finding {
                    first: Witness {
                        worker: self,
                        observation: first,
                    },
                    second: Witness {
                        worker: other,
                        observation: second,
                    },
                })
            })
        })
    }
}

struct LocatedInstruction<'read, B: ModuleBrand> {
    site: Site<B>,
    instruction: InstructionView<'read, B, ReadOnly>,
}

fn instructions<B: ModuleBrand>(
    read: VerifiedRead<'_, B>,
    function: Function<B>,
) -> IrResult<Option<impl Iterator<Item = LocatedInstruction<'_, B>>>> {
    let body = read.module().resolve(function)?;
    let mut blocks = body.basic_blocks()?;
    let Some(block) = blocks.next() else {
        return Ok(None);
    };
    if blocks.len() != 0 {
        return Ok(None);
    }
    Ok(Some(block.instructions()?.enumerate().map(
        move |(index, instruction)| LocatedInstruction {
            site: Site {
                function,
                index,
                instruction: instruction.to_erased().id(),
            },
            instruction,
        },
    )))
}

struct Frame<B: ModuleBrand, I> {
    function: Function<B>,
    caller: Option<Site<B>>,
    body: I,
}

type WorkerFrame<B, I> = Result<Frame<B, I>, Gap<B>>;

fn worker_frame<B: ModuleBrand>(
    read: VerifiedRead<'_, B>,
    function: Function<B>,
    caller: Option<Site<B>>,
) -> IrResult<WorkerFrame<B, impl Iterator<Item = LocatedInstruction<'_, B>>>> {
    let body = if read.module().resolve(function)?.has_exact_definition() {
        instructions(read, function)?.ok_or(BodyGap::ControlFlow)
    } else {
        Err(BodyGap::Inexact)
    };
    Ok(body
        .map(|body| Frame {
            function,
            caller,
            body,
        })
        .map_err(|reason| Gap::Body {
            function,
            reason,
            caller,
        }))
}

impl<B: ModuleBrand> Worker<B> {
    fn analyze(read: VerifiedRead<'_, B>, launch: Site<B>, entry: Callback<B>) -> IrResult<Self> {
        let mut worker = Self {
            launch,
            entry,
            accesses: Vec::new(),
            gaps: Vec::new(),
        };
        let mut locks = Lockset::default();
        let root = match worker_frame(read, entry.as_function().as_dyn(), None)? {
            Ok(root) => root,
            Err(gap) => {
                worker.gaps.push(gap);
                return Ok(worker);
            }
        };
        let mut frames = vec![root];
        while let Some(frame) = frames.last_mut() {
            let Some(LocatedInstruction { site, instruction }) = frame.body.next() else {
                frames.pop();
                continue;
            };
            if let Some(terminator) = instruction.terminator_kind() {
                if matches!(terminator, TerminatorKind::Ret(_)) {
                    frames.pop();
                    continue;
                }
                worker.gaps.push(Gap::Instruction {
                    site,
                    reason: Reason::ControlTransfer,
                });
                break;
            }
            let reason = if let Some(InstructionKind::Call(call)) = instruction.kind() {
                match Call::decode(call) {
                    Ok(Call::Helper(target)) => {
                        if frames.iter().any(|frame| frame.function == target) {
                            worker.gaps.push(Gap::Body {
                                function: target,
                                reason: BodyGap::Recursion,
                                caller: Some(site),
                            });
                            // Each active body is straight-line. This path re-enters
                            // an active call before it can return to its caller.
                            break;
                        }
                        match worker_frame(read, target, Some(site))? {
                            Ok(frame) => frames.push(frame),
                            Err(gap) => {
                                worker.gaps.push(gap);
                                locks.invalidate(site);
                            }
                        }
                        continue;
                    }
                    Ok(Call::Acquire(mutex)) if locks.known.insert(mutex) => continue,
                    Ok(Call::Release(mutex))
                        if locks.known.remove(&mutex) || locks.incomplete_since.is_some() =>
                    {
                        continue;
                    }
                    Ok(Call::Acquire(_) | Call::Release(_)) => Reason::LockProtocol,
                    Ok(Call::Create(_) | Call::Join) => Reason::NestedThreadOperation,
                    Err(CallDecodeError::Unmodeled(reason)) => Reason::Call(reason),
                    Err(CallDecodeError::Admission(error)) => return Err(error),
                }
            } else {
                match memory::effect(read, instruction)? {
                    Effect::Access(access) => {
                        worker.accesses.push(Observation {
                            access,
                            site,
                            calls: frames.iter().filter_map(|frame| frame.caller).collect(),
                            locks: locks.clone(),
                        });
                        continue;
                    }
                    Effect::Irrelevant => continue,
                    Effect::Unassessed(reason) => Reason::Memory(reason),
                }
            };
            worker.gaps.push(Gap::Instruction { site, reason });
            // An unassessed read or fence cannot release a POSIX mutex.
            if !matches!(
                instruction.kind(),
                Some(InstructionKind::Load(_) | InstructionKind::Fence(_))
            ) {
                locks.invalidate(site);
            }
        }
        Ok(worker)
    }
}

pub(super) fn analyze<B: ModuleBrand>(
    read: VerifiedRead<'_, B>,
    coordinator: Function<B>,
) -> IrResult<Scan<B>> {
    let mut scan = Scan {
        coordinator,
        workers: Vec::new(),
        gaps: Vec::new(),
    };
    let body = match instructions(read, coordinator)? {
        Some(body) => body,
        None => {
            scan.gaps.push(Gap::Body {
                function: coordinator,
                caller: None,
                reason: BodyGap::ControlFlow,
            });
            return Ok(scan);
        }
    };
    let mut first_join = None;
    for LocatedInstruction { site, instruction } in body {
        let reason = if let Some(InstructionKind::Call(call)) = instruction.kind() {
            match Call::decode(call) {
                Ok(Call::Create(entry)) => {
                    if let Some(join) = first_join {
                        Reason::AfterJoin(join)
                    } else {
                        scan.workers.push(Worker::analyze(read, site, entry)?);
                        continue;
                    }
                }
                Ok(Call::Join) => {
                    first_join.get_or_insert(site);
                    continue;
                }
                Ok(_) => Reason::CoordinatorCall,
                Err(CallDecodeError::Unmodeled(reason)) => Reason::Call(reason),
                Err(CallDecodeError::Admission(error)) => return Err(error),
            }
        } else if instruction
            .terminator_kind()
            .is_some_and(|term| !matches!(term, TerminatorKind::Ret(_)))
        {
            Reason::ControlTransfer
        } else if !scan.workers.is_empty()
            && read.memory_instruction(instruction)?.effects() != ModRefInfo::NoModRef
        {
            Reason::CoordinatorMemory
        } else {
            continue;
        };
        scan.gaps.push(Gap::Instruction { site, reason });
    }
    Ok(scan)
}
