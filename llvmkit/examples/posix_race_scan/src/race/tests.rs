use llvmkit::asmparser::parse_into;
use llvmkit::ir::{Module, ModuleBrand, Verified, module_new};

use super::{BodyGap, CallGap, Gap, MemoryGap, Reason, Scan, analyze};

const WORKERS: &str = include_str!("../../fixtures/workers.ll");

fn scan<B: ModuleBrand>(module: &Module<B, Verified>, name: &str) -> Scan<B> {
    analyze(module.verified_read(), module.function_dyn(name).unwrap()).unwrap()
}

/// llvmkit-specific race evidence. LLVM's MemoryLocation::getOrNone in
/// Analysis/MemoryLocation.cpp supplies the access extents, while the POSIX pair is local policy.
#[test]
fn compares_byte_ranges_and_distinguishes_launches_of_the_same_function() {
    let source = include_str!("../../tests/fixtures/ranges.ll");
    let module = parse_into(module_new!("ranges").unwrap(), source)
        .unwrap()
        .verify()
        .unwrap();
    let result = scan(&module, "main");
    assert!(result.gaps.is_empty());
    assert!(result.workers.iter().all(|worker| worker.gaps.is_empty()));
    let pairs: Vec<_> = result
        .findings()
        .map(|finding| {
            let first = finding.first.observation;
            let second = finding.second.observation;
            assert_eq!(first.access.global(), module.global("buffer").unwrap());
            (first.access.bytes(), second.access.bytes())
        })
        .collect();
    assert_eq!(pairs, [(4..8, 6..8), (0..4, 0..1), (12..16, 12..13)]);
    let repeated = scan(&module, "twice");
    let findings: Vec<_> = repeated.findings().collect();
    let [finding] = &findings[..] else {
        panic!("expected a pair of ordinary writes")
    };
    assert_eq!(
        finding.first.observation.site,
        finding.second.observation.site
    );
    assert_ne!(finding.first.worker.launch, finding.second.worker.launch);
}

/// llvmkit-specific admission boundary for POSIX callbacks and declarations.
/// Opaque pointer calls are described by LLVM's LangRef, Call Instruction.
#[test]
fn rejects_incompatible_worker_and_join_signatures_without_ending_the_launch_group() {
    let source = WORKERS
        .replace("internal ptr @writer(ptr", "internal ptr @writer(i32")
        .replace("@pthread_join(i64, ptr)", "@pthread_join(i64, float)")
        .replace(
            "@pthread_join(i64 %thread, ptr null)",
            "@pthread_join(i64 %thread, float 0.000000e+00)",
        );
    let module = parse_into(module_new!("abi").unwrap(), source)
        .unwrap()
        .verify()
        .unwrap();
    let result = scan(&module, "joined");
    assert!(matches!(
        &result.gaps[..],
        [
            Gap::Instruction {
                reason: Reason::Call(CallGap::WorkerSignature),
                ..
            },
            Gap::Instruction {
                reason: Reason::Call(CallGap::SignatureMismatch),
                ..
            }
        ]
    ));
    assert_eq!(result.workers.len(), 1);
    assert_eq!(result.workers[0].launch.index, 3);
}

/// llvmkit-specific uncertainty rules. The lockset transfer across a call and
/// the POSIX interpretation of atomic scope have no upstream analysis counterpart.
#[test]
fn an_unknown_call_invalidates_lock_evidence_and_scoped_atomics_are_unassessed() {
    let source = WORKERS
        .replace(
            "@total = internal",
            "@external = external global i8\n@total = internal",
        )
        .replace(
            "  %value = load i32, ptr @total",
            "  %unmodeled = load i8, ptr @external\n  %value = load i32, ptr @total",
        )
        .replace(
            "  call void @update()\n  call i32 @pthread_mutex_unlock",
            "  call void @opaque()\n  call void @update()\n  call i32 @pthread_mutex_unlock",
        )
        .replace(
            "store atomic i32 1, ptr @total monotonic",
            "store atomic i32 1, ptr @total syncscope(\"singlethread\") monotonic",
        );
    let module = parse_into(module_new!("uncertainty").unwrap(), source)
        .unwrap()
        .verify()
        .unwrap();
    let locked = scan(&module, "locked");
    let finding = locked.findings().next().unwrap();
    assert!(finding.first.observation.locks.known.is_empty());
    assert_eq!(
        finding
            .first
            .observation
            .locks
            .incomplete_since
            .unwrap()
            .index,
        1
    );
    assert!(finding.second.observation.locks.incomplete_since.is_none());
    assert_eq!(finding.second.observation.locks.known.len(), 1);
    assert!(matches!(
        &locked.workers[1].gaps[..],
        [Gap::Instruction {
            reason: Reason::Memory(MemoryGap::Address),
            ..
        }]
    ));
    assert_eq!(finding.first.observation.calls[0].index, 2);
    assert!(matches!(
        locked.workers[0].gaps[0],
        Gap::Instruction {
            reason: Reason::Call(CallGap::UnsupportedDeclaration),
            ..
        }
    ));
    let atomic = scan(&module, "atomic");
    assert!(matches!(
        &atomic.workers[0].gaps[..],
        [Gap::Instruction {
            reason: Reason::Memory(MemoryGap::Scope),
            ..
        }]
    ));
}

/// llvmkit-specific walker policy. The recursive edge is outside this scanner's
/// model even though the direct target is known to LLVM's CallGraph.
#[test]
fn a_recursive_edge_leaves_a_gap_and_keeps_caller_evidence() {
    let source = WORKERS.replace(
        "  store i32 1, ptr @total, align 4",
        "  store i32 1, ptr @total, align 4\n  call void @update()\n  store i32 2, ptr @total, align 4",
    );
    let module = parse_into(module_new!("recursive").unwrap(), source)
        .unwrap()
        .verify()
        .unwrap();
    let result = scan(&module, "main");
    assert!(
        matches!(&result.workers[0].gaps[..], [Gap::Body { function, reason: BodyGap::Recursion, .. }] if Some(*function) == module.function_dyn("update"))
    );
    let mut findings = result.findings();
    let finding = findings.next().unwrap();
    assert_eq!(finding.first.observation.calls.len(), 1);
    assert_eq!(finding.first.observation.site.index, 0);
    assert!(findings.next().is_none());
}

/// llvmkit-specific POSIX boundary. A byval mutex parameter refers to a copy
/// under the LLVM LangRef parameter attribute rules.
#[test]
fn refuses_passing_attributes_on_either_side_of_a_mutex_call() {
    for source in [
        WORKERS.replace(
            "declare i32 @pthread_mutex_lock(ptr)",
            "declare i32 @pthread_mutex_lock(ptr byval(i32))",
        ),
        WORKERS.replace(
            "call i32 @pthread_mutex_lock(ptr @mutex)",
            "call i32 @pthread_mutex_lock(ptr byval(i32) @mutex)",
        ),
    ] {
        let module = parse_into(module_new!("by_value").unwrap(), source)
            .unwrap()
            .verify()
            .unwrap();
        let result = scan(&module, "locked");
        assert_eq!(result.findings().count(), 1);
        for worker in result.workers {
            assert!(matches!(
                worker.gaps.first(),
                Some(Gap::Instruction {
                    reason: Reason::Call(CallGap::PassingAttributes),
                    ..
                })
            ));
        }
    }
}

/// llvmkit-specific POSIX stack-access policy. The promotion eligibility
/// predicate comes from isAllocaPromotable in llvm/lib/Transforms/Utils/PromoteMemoryToRegister.cpp.
#[test]
fn an_escaping_stack_slot_is_unassessed_and_a_promotable_slot_is_private() {
    let source = WORKERS.replace("declare void @opaque()", "declare void @opaque()\ndeclare void @escape(ptr)")
        .replace("  store i32 1, ptr @total", "  %local = alloca i32\n  store i32 1, ptr %local\n  %escaped = alloca i32\n  call void @escape(ptr %escaped)\n  store i32 1, ptr %escaped\n  store i32 1, ptr @total");
    let module = parse_into(module_new!("stack").unwrap(), source)
        .unwrap()
        .verify()
        .unwrap();
    let result = scan(&module, "main");
    assert_eq!(result.findings().count(), 1);
    assert!(matches!(&result.workers[0].gaps[..], [
        Gap::Instruction { site: call, reason: Reason::Call(CallGap::UnsupportedDeclaration) },
        Gap::Instruction { site: store, reason: Reason::Memory(MemoryGap::Address) }
    ] if (call.index, store.index) == (3, 4)));
}
