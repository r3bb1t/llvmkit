use std::ops::Range;

use llvmkit::ir::{
    AddressSpace, AtomicOrdering, GlobalId, GlobalVariable, InstructionKind, InstructionView,
    IrResult, LocationExtent, ModRefInfo, ModuleBrand, ReadOnly, SyncScope, ThreadLocalMode, Value,
    VerifiedRead, pointer_base_with_constant_offset,
};
use llvmkit::transforms::is_alloca_promotable;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MemoryGap {
    Address,
    Extent,
    Scope,
    OtherEffects,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Atomicity {
    Ordinary,
    SystemAtomic,
}

impl Atomicity {
    fn from_ir(ordering: AtomicOrdering, scope: SyncScope) -> Result<Self, MemoryGap> {
        if ordering == AtomicOrdering::NotAtomic {
            Ok(Self::Ordinary)
        } else if scope == SyncScope::System {
            Ok(Self::SystemAtomic)
        } else {
            Err(MemoryGap::Scope)
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Operation {
    Read(Atomicity),
    Write(Atomicity),
    AtomicUpdate,
    CompareExchange,
}

impl Operation {
    fn atomicity(self) -> Atomicity {
        match self {
            Self::Read(mode) | Self::Write(mode) => mode,
            Self::AtomicUpdate | Self::CompareExchange => Atomicity::SystemAtomic,
        }
    }
}

pub(super) enum Effect<B: ModuleBrand> {
    Access(Access<B>),
    Irrelevant,
    Unassessed(MemoryGap),
}

pub(super) struct Access<B: ModuleBrand> {
    global: GlobalId<B>,
    bytes: Range<u64>,
    operation: Operation,
}

impl<B: ModuleBrand> Access<B> {
    pub(super) fn global(&self) -> GlobalId<B> {
        self.global
    }

    pub(super) fn bytes(&self) -> Range<u64> {
        self.bytes.clone()
    }

    pub(super) fn operation(&self) -> Operation {
        self.operation
    }

    pub(super) fn conflicts_with(&self, other: &Self) -> bool {
        self.global == other.global
            && self.bytes.start < other.bytes.end
            && other.bytes.start < self.bytes.end
            && !matches!(
                (self.operation, other.operation),
                (Operation::Read(_), Operation::Read(_))
            )
            && (self.operation.atomicity() == Atomicity::Ordinary
                || other.operation.atomicity() == Atomicity::Ordinary)
    }
}

pub(super) fn local_global<B: ModuleBrand>(
    value: Value<'_, B, ReadOnly>,
) -> Option<GlobalVariable<'_, B, ReadOnly>> {
    GlobalVariable::try_from(value).ok().filter(|global| {
        global.linkage().is_local()
            && matches!(global.has_initializer(), Ok(true))
            && global.address_space() == AddressSpace::DEFAULT
            && global.thread_local_mode() == ThreadLocalMode::NotThreadLocal
            && !global.is_externally_initialized()
    })
}

pub(super) fn effect<'read, B: ModuleBrand>(
    read: VerifiedRead<'read, B>,
    instruction: InstructionView<'read, B, ReadOnly>,
) -> IrResult<Effect<B>> {
    let memory = read.memory_instruction(instruction)?;
    let operation = match instruction.kind() {
        Some(InstructionKind::Load(load)) => {
            Atomicity::from_ir(load.ordering(), load.sync_scope()).map(Operation::Read)
        }
        Some(InstructionKind::Store(store)) => {
            Atomicity::from_ir(store.ordering(), store.sync_scope()).map(Operation::Write)
        }
        Some(InstructionKind::AtomicRmw(update)) if update.sync_scope() == SyncScope::System => {
            Ok(Operation::AtomicUpdate)
        }
        Some(InstructionKind::AtomicCmpXchg(exchange))
            if exchange.sync_scope() == SyncScope::System =>
        {
            Ok(Operation::CompareExchange)
        }
        Some(InstructionKind::AtomicRmw(_) | InstructionKind::AtomicCmpXchg(_)) => {
            Err(MemoryGap::Scope)
        }
        Some(InstructionKind::Fence(_)) => Err(MemoryGap::OtherEffects),
        _ if memory.effects() == ModRefInfo::NoModRef => return Ok(Effect::Irrelevant),
        _ => Err(MemoryGap::OtherEffects),
    };
    let operation = match operation {
        Ok(operation) => operation,
        Err(reason) => return Ok(Effect::Unassessed(reason)),
    };
    let Some(location) = memory.single_access_location() else {
        return Ok(Effect::Unassessed(MemoryGap::Extent));
    };
    let LocationExtent::Exact(extent) = location.size().extent() else {
        return Ok(Effect::Unassessed(MemoryGap::Extent));
    };
    let Some(size) = extent.fixed_value() else {
        return Ok(Effect::Unassessed(MemoryGap::Extent));
    };
    if size == 0 {
        return Ok(Effect::Irrelevant);
    }
    let pointer = read.module().resolve(location.pointer())?;
    let layout = read.module().data_layout();
    if pointer.ty().address_space() != AddressSpace::DEFAULT
        || layout.index_size_in_bits(AddressSpace::DEFAULT) > 64
    {
        return Ok(Effect::Unassessed(MemoryGap::Address));
    }
    let (base, offset) = pointer_base_with_constant_offset(pointer.as_erased(), &layout, false);
    if let Ok(instruction) = InstructionView::try_from(base)
        && let Some(InstructionKind::Alloca(allocation)) = instruction.kind()
        && is_alloca_promotable(allocation)?
    {
        return Ok(Effect::Irrelevant);
    }
    let Some(global) = local_global(base) else {
        return Ok(Effect::Unassessed(MemoryGap::Address));
    };
    if global.is_constant() {
        return Ok(if matches!(operation, Operation::Read(_)) {
            Effect::Irrelevant
        } else {
            Effect::Unassessed(MemoryGap::OtherEffects)
        });
    }
    let bounds = layout
        .try_type_alloc_size(global.value_type())
        .and_then(|size| size.fixed_value());
    let Ok(start) = u64::try_from(offset) else {
        return Ok(Effect::Unassessed(MemoryGap::Extent));
    };
    let Some(end) = start
        .checked_add(size)
        .filter(|end| bounds.is_some_and(|limit| *end <= limit))
    else {
        return Ok(Effect::Unassessed(MemoryGap::Extent));
    };
    Ok(Effect::Access(Access {
        global: global.id(),
        bytes: start..end,
        operation,
    }))
}
