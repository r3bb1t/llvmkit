use std::fmt;
use std::io::{self, Write};

use llvmkit::ir::{ModuleBrand, ModuleView};

use super::memory::{Atomicity, MemoryGap, Operation};
use super::posix::CallGap;
use super::{BodyGap, Function, Gap, Reason, Scan, Site};

impl<B: ModuleBrand> fmt::Display for Reason<B> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Call(reason) => match reason {
                CallGap::Indirect => "unmodeled call through an unresolved pointer",
                CallGap::SignatureMismatch => {
                    "call or POSIX declaration has an incompatible signature"
                }
                CallGap::UnsupportedDeclaration => {
                    "unmodeled call to declaration or interposable function"
                }
                CallGap::CallingConvention => "call and callee use different calling conventions",
                CallGap::PassingAttributes => {
                    "explicit parameter or return passing convention outside the model"
                }
                CallGap::OperandBundles => "call carries operand bundles",
                CallGap::WorkerUnresolved => "worker entry is unresolved",
                CallGap::WorkerSignature => "worker entry requires the C signature ptr (ptr)",
                CallGap::MutexAddress => "mutex address is outside the model",
            },
            Self::Memory(reason) => match reason {
                MemoryGap::Address => "memory access has no supported local global address",
                MemoryGap::Extent => "memory access has no known in-bounds byte range",
                MemoryGap::Scope => "atomic synchronization scope is outside the POSIX model",
                MemoryGap::OtherEffects => "memory access or synchronization outside the model",
            },
            Self::CoordinatorMemory => "coordinator memory effects after a worker launch",
            Self::ControlTransfer => "control transfer outside the single-block return model",
            Self::CoordinatorCall => "unmodeled coordinator call",
            Self::NestedThreadOperation => "thread operation inside a worker",
            Self::LockProtocol => "mutex operation disagrees with the known lockset",
            Self::AfterJoin(join) => {
                return write!(out, "launch after join at instruction {}", join.index);
            }
        })
    }
}

fn name<B: ModuleBrand>(module: ModuleView<'_, B>, function: Function<B>) -> String {
    module
        .resolve(function)
        .expect("live ID")
        .name()
        .unwrap_or_else(|| "<unnamed>".into())
}

fn site_label<B: ModuleBrand>(module: ModuleView<'_, B>, site: Site<B>) -> String {
    format!(
        "@{} instruction {}",
        name(module, site.function),
        site.index
    )
}

fn gap_label<B: ModuleBrand>(module: ModuleView<'_, B>, gap: &Gap<B>) -> String {
    match gap {
        Gap::Body {
            function,
            reason,
            caller,
        } => {
            let reason = match reason {
                BodyGap::Inexact => "worker body lacks an exact definition",
                BodyGap::ControlFlow => "expected a single-block definition",
                BodyGap::Recursion => "recursive call",
            };
            let mut label = format!("@{}: {reason}", name(module, *function));
            if let Some(caller) = caller {
                label.push_str(&format!(" from {}", site_label(module, *caller)));
            }
            label
        }
        Gap::Instruction { site, reason } => format!("{}: {reason}", site_label(module, *site)),
    }
}

impl<B: ModuleBrand> Scan<B> {
    pub(in super::super) fn write_to<W: Write>(
        &self,
        module: ModuleView<'_, B>,
        out: &mut W,
    ) -> io::Result<()> {
        writeln!(
            out,
            "Checking @{} workers, assuming successful POSIX thread and mutex operations",
            name(module, self.coordinator)
        )?;
        for gap in &self.gaps {
            writeln!(out, "Unassessed {}", gap_label(module, gap))?;
        }
        for worker in &self.workers {
            for gap in &worker.gaps {
                writeln!(
                    out,
                    "Unassessed {} (worker launched at {})",
                    gap_label(module, gap),
                    site_label(module, worker.launch)
                )?;
            }
        }
        let mut count = 0;
        for finding in self.findings() {
            count += 1_u64;
            let global = module
                .resolve(finding.first.observation.access.global())
                .expect("live ID")
                .name();
            writeln!(
                out,
                "Possible race on @{}",
                global.as_deref().unwrap_or("<unnamed>")
            )?;
            for witness in [&finding.first, &finding.second] {
                let observation = witness.observation;
                let access = &observation.access;
                let bytes = access.bytes();
                let operation = match access.operation() {
                    Operation::Read(Atomicity::Ordinary) => "read",
                    Operation::Read(Atomicity::SystemAtomic) => "atomic read",
                    Operation::Write(Atomicity::Ordinary) => "write",
                    Operation::Write(Atomicity::SystemAtomic) => "atomic write",
                    Operation::AtomicUpdate => "atomic read/write",
                    Operation::CompareExchange => "atomic compare/conditional write",
                };
                write!(
                    out,
                    "  {} starts @{}, {} {} bytes {}..{}",
                    site_label(module, witness.worker.launch),
                    name(module, witness.worker.entry.as_function().as_dyn()),
                    site_label(module, observation.site),
                    operation,
                    bytes.start,
                    bytes.end
                )?;
                if let Some(result) = module
                    .resolve(observation.site.instruction)
                    .expect("live ID")
                    .name()
                {
                    write!(out, " (%{result})")?;
                }
                for call in &observation.calls {
                    write!(out, " via {}", site_label(module, *call))?;
                }
                if let Some(gap) = observation.locks.incomplete_since {
                    write!(
                        out,
                        " (mutex knowledge incomplete since {})",
                        site_label(module, gap)
                    )?;
                }
                writeln!(out)?;
            }
        }
        let gaps = self.gaps.len()
            + self
                .workers
                .iter()
                .map(|worker| worker.gaps.len())
                .sum::<usize>();
        writeln!(
            out,
            "{count} possible race(s) in modeled worker accesses, {gaps} unassessed observation(s)"
        )
    }
}
