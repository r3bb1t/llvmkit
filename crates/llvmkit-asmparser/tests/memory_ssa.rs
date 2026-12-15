use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::instr_types::Opcode;
use llvmkit_ir::{
    Analyses, BasicBlockView, DynBrand, FunctionView, IrResult, MemoryAccessKind, MemoryIncoming,
    MemorySsaRead, MemoryVersion, inspect_function, run_function_pass,
};
use llvmkit_transforms::{eliminate_redundant_loads, parse_module_pass_pipeline};

fn block<'read>(
    function: FunctionView<'read, DynBrand>,
    name: &str,
) -> BasicBlockView<'read, DynBrand> {
    function
        .basic_blocks()
        .expect("coherent function body")
        .find(|block| block.name().as_deref() == Some(name))
        .unwrap()
}

/// Mirrors `llvm/test/Analysis/MemorySSA/forward-unreachable.ll` by checking
/// the same phi inputs through source block and definition identities.
#[test]
fn memory_phi_includes_a_forward_unreachable_predecessor() -> IrResult<()> {
    fn check(memory: MemorySsaRead<'_, DynBrand>) -> IrResult<()> {
        memory.verify()?;
        let function = memory.function();
        let split1 = block(function, "split1").id();
        let split2 = block(function, "split2").id();
        let unreachable = block(function, "forwardunreachable").id();
        let merge = block(function, "merge").id();
        let [first] = memory.accesses(split1).unwrap() else {
            panic!("split1 has one memory definition");
        };
        assert_eq!(first.kind, MemoryAccessKind::Def);
        assert_eq!(first.defining, MemoryVersion::LiveOnEntry);
        assert_eq!(
            memory.phi(merge).unwrap(),
            [
                MemoryIncoming {
                    predecessor: split1,
                    version: MemoryVersion::Definition(first.instruction)
                },
                MemoryIncoming {
                    predecessor: split2,
                    version: MemoryVersion::LiveOnEntry
                },
                MemoryIncoming {
                    predecessor: unreachable,
                    version: MemoryVersion::LiveOnEntry
                },
            ]
        );
        assert_eq!(
            memory.accesses(merge).unwrap()[0].defining,
            MemoryVersion::Phi(merge)
        );
        Ok(())
    }

    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Analysis/MemorySSA/forward-unreachable.ll"
    ))
    .unwrap()
    .verify()?;
    let function = module.as_view().functions()?.next().unwrap().id();
    let mut analyses = Analyses::new();
    let module = run_function_pass(inspect_function(check), module, function, &mut analyses)?;
    parse_module_pass_pipeline("verify<memoryssa>")?
        .run(module, &mut analyses)?
        .verify()?;
    Ok(())
}

/// Mirrors `llvm/test/Analysis/MemorySSA/multi-edges.ll`.
#[test]
fn memory_phis_keep_loop_backedges_and_duplicate_edges() -> IrResult<()> {
    fn check(memory: MemorySsaRead<'_, DynBrand>) -> IrResult<()> {
        memory.verify()?;
        let function = memory.function();
        let entry = block(function, "entry").id();
        let body = block(function, "Loop.Body").id();
        let end = block(function, "Loop.End").id();
        let store_entry = &memory.accesses(entry).unwrap()[0];
        let store_body = &memory.accesses(body).unwrap()[0];
        assert_eq!(store_entry.defining, MemoryVersion::LiveOnEntry);
        assert_eq!(store_body.defining, MemoryVersion::Phi(body));
        assert_eq!(store_entry.kind, MemoryAccessKind::Def);
        assert_eq!(store_body.kind, MemoryAccessKind::Def);
        assert_eq!(
            memory.phi(body).unwrap(),
            [
                MemoryIncoming {
                    predecessor: entry,
                    version: MemoryVersion::Definition(store_entry.instruction)
                },
                MemoryIncoming {
                    predecessor: end,
                    version: MemoryVersion::Phi(end)
                },
            ]
        );
        assert_eq!(
            memory.phi(end).unwrap(),
            [
                MemoryIncoming {
                    predecessor: entry,
                    version: MemoryVersion::Definition(store_entry.instruction)
                },
                MemoryIncoming {
                    predecessor: body,
                    version: MemoryVersion::Definition(store_body.instruction)
                },
                MemoryIncoming {
                    predecessor: body,
                    version: MemoryVersion::Definition(store_body.instruction)
                },
            ]
        );
        let load = block(function, "Loop.End").instructions()?.next().unwrap();
        assert_eq!(
            memory.access(load.to_erased().id()).unwrap().kind,
            MemoryAccessKind::Use
        );
        assert_eq!(
            memory.access(load.to_erased().id()).unwrap().defining,
            MemoryVersion::Phi(end)
        );
        assert_eq!(memory.load_clobber(load)?, Some(MemoryVersion::Phi(end)));
        Ok(())
    }

    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Analysis/MemorySSA/multi-edges.ll"
    ))
    .unwrap()
    .verify()?;
    let function = module.as_view().functions()?.next().unwrap().id();
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
    Ok(())
}

/// llvmkit-specific. LLVM's `MemorySSA::getMemoryAccess` uses pointer identity.
/// The tagged lookup must distinguish independent parses of
/// `llvm/test/Analysis/MemorySSA/multi-edges.ll` even at matching slots.
#[test]
fn memory_access_lookup_respects_module_and_block_boundaries() -> IrResult<()> {
    let source = include_str!("fixtures/upstream/Analysis/MemorySSA/multi-edges.ll");
    let module = parse_dynamic(source).unwrap().verify()?;
    let foreign = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("foo").unwrap();
    let other = foreign.as_view().functions()?.next().unwrap();
    let check = |memory: MemorySsaRead<'_, DynBrand>| -> IrResult<()> {
        memory.verify()?;
        for name in ["entry", "Loop.Body", "Loop.End", "Ret"] {
            let local = block(memory.function(), name);
            let remote = block(other, name);
            let accesses = memory.accesses(local.id()).unwrap();
            assert!(memory.accesses(remote.id()).is_none());
            if name == "Ret" {
                assert!(accesses.is_empty());
            } else {
                let [access] = accesses else {
                    panic!("expected a single memory access in {name}");
                };
                assert_eq!(memory.access(access.instruction), Some(access));
            }
            for instruction in remote.instructions()? {
                assert!(memory.access(instruction.to_erased().id()).is_none());
            }
        }
        Ok(())
    };
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
    Ok(())
}

/// Translates the MemoryUse and MemoryDef checks in
/// `llvm/test/Analysis/MemorySSA/atomic-clobber.ll` through instruction IDs.
#[test]
fn ordered_load_is_a_clobber() -> IrResult<()> {
    use MemoryAccessKind::{Def, Use};

    struct ExpectedAccess {
        kind: MemoryAccessKind,
        defining_instruction: Option<usize>,
    }

    let def = |defining_instruction| ExpectedAccess {
        kind: Def,
        defining_instruction,
    };
    let read = |defining_instruction| ExpectedAccess {
        kind: Use,
        defining_instruction,
    };
    let foo = [def(None), def(Some(0)), read(Some(1))];
    let bar = [read(None), def(None), def(Some(1)), def(Some(2))];
    let baz = [def(None), read(Some(0)), def(Some(0))];
    let fences = [
        def(None),
        read(Some(0)),
        def(Some(0)),
        read(Some(2)),
        def(Some(2)),
        read(Some(4)),
        def(Some(4)),
        read(Some(6)),
    ];
    let seq_cst = [def(None), def(Some(0)), def(Some(1))];
    let cmpxchg = [def(None), read(Some(0))];

    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Analysis/MemorySSA/atomic-clobber.ll"
    ))
    .unwrap()
    .verify()?;
    let mut analyses = Analyses::new();
    let mut module = module;
    for (name, expected) in [
        ("foo", foo.as_slice()),
        ("bar", bar.as_slice()),
        ("baz", baz.as_slice()),
        ("fences", fences.as_slice()),
        ("seq_cst_clobber", seq_cst.as_slice()),
        ("check_aa_is_sane", cmpxchg.as_slice()),
    ] {
        let function = module.function_dyn(name).unwrap();
        // Each CHECK-NEXT names the instruction immediately after its
        // annotation. Use the same instruction as the graph lookup key.
        let check = move |memory: MemorySsaRead<'_, DynBrand>| -> IrResult<()> {
            memory.verify()?;
            let entry = memory
                .function()
                .entry_block()
                .expect("coherent function body")
                .unwrap();
            let instructions: Vec<_> = entry
                .instructions()?
                .map(|view| view.to_erased().id())
                .collect();
            assert_eq!(
                memory.accesses(entry.id()).unwrap().len(),
                expected.len(),
                "{name}"
            );
            for (index, expected) in expected.iter().enumerate() {
                let access = memory.access(instructions[index]).unwrap();
                let defining = expected
                    .defining_instruction
                    .map_or(MemoryVersion::LiveOnEntry, |index| {
                        MemoryVersion::Definition(instructions[index])
                    });
                assert_eq!(access.kind, expected.kind, "{name} instruction {index}");
                assert_eq!(access.defining, defining, "{name} instruction {index}");
            }
            Ok(())
        };
        module = run_function_pass(inspect_function(check), module, function, &mut analyses)?;
    }
    let function = module.function_dyn("foo").unwrap();
    fn check(memory: MemorySsaRead<'_, DynBrand>) -> IrResult<()> {
        let entry = memory
            .function()
            .entry_block()
            .expect("coherent function body")
            .unwrap();
        let ordered = entry.instructions()?.nth(1).unwrap().to_erased().id();
        let ordinary_load = entry.instructions()?.nth(2).unwrap();
        assert_eq!(
            memory.load_clobber(ordinary_load)?,
            Some(MemoryVersion::Definition(ordered))
        );
        Ok(())
    }
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
    Ok(())
}

/// Mirrors `llvm/test/Analysis/MemorySSA/assume.ll`.
#[test]
fn control_assume_has_no_memory_node() -> IrResult<()> {
    fn check(memory: MemorySsaRead<'_, DynBrand>) -> IrResult<()> {
        memory.verify()?;
        let entry = memory
            .function()
            .entry_block()
            .expect("coherent function body")
            .unwrap();
        let [store, load] = memory.accesses(entry.id()).unwrap() else {
            panic!("the assume is between the store and load");
        };
        assert_eq!(store.kind, MemoryAccessKind::Def);
        assert_eq!(store.defining, MemoryVersion::LiveOnEntry);
        assert!(
            memory
                .access(entry.instructions()?.nth(1).unwrap().to_erased().id())
                .is_none()
        );
        assert_eq!(load.kind, MemoryAccessKind::Use);
        assert_eq!(load.defining, MemoryVersion::Definition(store.instruction));
        Ok(())
    }

    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Analysis/MemorySSA/assume.ll"
    ))
    .unwrap()
    .verify()?;
    let function = module.function_dyn("foo").unwrap();
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
    Ok(())
}

/// llvmkit-specific regression for the same-block and fixed range subset of
/// `llvm/lib/Transforms/Scalar/EarlyCSE.cpp::EarlyCSE::processNode`.
#[test]
fn eliminates_only_across_the_disjoint_array_slot() -> IrResult<()> {
    let module = parse_dynamic(
        "define i32 @f(i32 %input) {
           %slots = alloca [2 x i32], align 4
           %second = getelementptr inbounds i32, ptr %slots, i32 1
           store i32 %input, ptr %slots
           %first = load i32, ptr %slots
           store i32 2, ptr %second
           %redundant = load i32, ptr %slots
           store i32 3, ptr %slots
           %needed = load i32, ptr %slots
           %sum = add i32 %redundant, %needed
           ret i32 %sum
         }",
    )
    .unwrap()
    .verify()?;
    let function = module.function_dyn("f").unwrap();
    let mut analyses = Analyses::new();
    let module = run_function_pass(eliminate_redundant_loads(), module, function, &mut analyses)?
        .verify()?;
    let output = module.to_string();
    assert!(output.contains("%sum = add i32 %first, %needed"));
    assert!(!output.contains("%redundant"));
    let function = module.as_view().functions()?.next().unwrap();
    assert_eq!(
        function
            .entry_block()
            .expect("coherent function body")
            .unwrap()
            .instructions()?
            .filter(|instruction| instruction.opcode() == Opcode::Load)
            .count(),
        2
    );
    Ok(())
}

/// llvmkit-specific. EarlyCSE::processNode checks the available load each
/// time. A batch exported by the MemorySSA read must refuse an intervening
/// edit even after its original addresses are restored.
#[test]
fn stale_load_replacements_are_refused_before_any_rewrite() -> IrResult<()> {
    use llvmkit_ir::{
        FunctionPhases, InstructionKind, IrError, OperandRole, PatchBody, ScalarOrVector,
        iterative_patch,
    };
    let module = parse_dynamic(
        r"
define i32 @f(i32 %a, i32 %b) {
entry:
  %p = alloca i32
  %q = alloca i32
  store i32 %a, ptr %p
  %first = load i32, ptr %p
  %second = load i32, ptr %p
  %third = load i32, ptr %p
  %other = add i32 %a, %b
  %sum = add i32 %second, %third
  ret i32 %sum
}
",
    )
    .unwrap()
    .verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let entry = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                let other = entry.instructions()?.nth(6).unwrap();
                let Some(InstructionKind::Add(ScalarOrVector::Scalar(add))) = other.kind() else {
                    panic!("expected a scalar add");
                };
                editor.replace_operand_erased(
                    &other.classify().operand_target(OperandRole::Left)?,
                    add.rhs().as_erased().id(),
                )
            })?;
            let stale = phases
                .read(|memory: MemorySsaRead<'_, DynBrand>| memory.redundant_loads())??
                .unwrap();
            phases.edit(|editor| {
                let entry = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                let p = entry.instructions()?.next().unwrap().to_erased().id();
                let q = entry.instructions()?.nth(1).unwrap().to_erased().id();
                let second = entry.instructions()?.nth(4).unwrap();
                let third = entry.instructions()?.nth(5).unwrap();
                editor.replace_operand_erased(
                    &third.classify().operand_target(OperandRole::Address)?,
                    q,
                )?;
                editor.replace_operand_erased(
                    &third.classify().operand_target(OperandRole::Address)?,
                    p,
                )?;
                assert!(matches!(
                    editor.eliminate_redundant_loads(stale),
                    Err(IrError::StaleAnalysis)
                ));
                assert!(second.to_erased().has_one_use()?);
                assert!(third.to_erased().has_one_use()?);
                Ok(())
            })?;
            let fresh = phases
                .read(|memory: MemorySsaRead<'_, DynBrand>| memory.redundant_loads())??
                .unwrap();
            phases.edit(|editor| editor.eliminate_redundant_loads(fresh))
        },
    );
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    let text = output.to_string();
    assert!(text.contains("%sum = add i32 %first, %first"));
    assert!(!text.contains("%second") && !text.contains("%third"));
    Ok(())
}

/// llvmkit-specific. EarlyCSE::processNode tracks available loads in a
/// function. Equal slots or matching module revisions in a second owner
/// must never admit a retained substitution.
#[test]
fn load_replacements_require_the_original_function() -> IrResult<()> {
    use llvmkit_ir::{BlockError, FunctionPhases, IrError, PatchBody, iterative_patch};
    let source = r"
define i32 @f() {
entry:
  %p = alloca i32
  store i32 1, ptr %p
  %first = load i32, ptr %p
  %second = load i32, ptr %p
  ret i32 %second
}
define void @other() {
entry:
  ret void
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let mut plans = Vec::new();
    let capture = |memory: MemorySsaRead<'_, DynBrand>| -> IrResult<()> {
        plans.push(memory.redundant_loads()?.unwrap());
        plans.push(memory.redundant_loads()?.unwrap());
        Ok(())
    };
    let module = run_function_pass(
        inspect_function(capture),
        module,
        function,
        &mut Analyses::new(),
    )?;
    let foreign = parse_dynamic(source).unwrap().verify()?;
    for (module, name, expected) in [
        (
            module,
            "other",
            IrError::Block(BlockError::BlockNotInFunction),
        ),
        (foreign, "f", IrError::ForeignValueId),
    ] {
        let target = module.function_dyn(name).unwrap();
        let before = module.to_string();
        let refuse = iterative_patch(
            |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
                phases.edit(|editor| {
                    let result = editor.eliminate_redundant_loads(plans.pop().unwrap());
                    assert_eq!(result.as_ref().unwrap_err(), &expected);
                    assert!(!editor.is_dirty());
                    Ok(())
                })
            },
        );
        let module = run_function_pass(refuse, module, target, &mut Analyses::new())?.verify()?;
        assert_eq!(module.to_string(), before);
    }
    Ok(())
}
