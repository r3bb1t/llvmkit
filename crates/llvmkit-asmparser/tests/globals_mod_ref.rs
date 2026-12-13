use std::collections::HashSet;

use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::instr_types::Opcode;
use llvmkit_ir::{
    AAResults, Analyses, CallGraph, Dyn, DynBrand, FunctionId, GlobalsModRefAnalysis,
    GlobalsModRefRead, IrError, IrResult, MemoryEffects, ModRefInfo, ModulePhases, VerifiedRead,
    inspect_module, iterative_module, run_module_pass,
};

const EXAMPLE: &str = include_str!("fixtures/global_memory_effects.ll");

/// Ports GlobalsModRef.OptNone from llvm/unittests/Analysis/GlobalsModRefTest.cpp.
#[test]
fn optnone_uses_memory_attributes() -> IrResult<()> {
    let module = parse_dynamic(
        r#"
    define void @f1() optnone {
      ret void
    }
    define void @f2() optnone readnone {
      ret void
    }
    define void @f3() optnone readonly {
      ret void
    }
  "#,
    )
    .expect("upstream assembly parses")
    .verify()?;
    let [first, second, third] = {
        let mut functions = module.as_view().functions()?;
        let first = functions.next().expect("f1").id();
        let second = functions.next().expect("f2").id();
        let third = functions.next().expect("f3").id();
        assert!(functions.next().is_none());
        [first, second, third]
    };

    let mut analyses = Analyses::new();
    analyses.register_module_analysis(GlobalsModRefAnalysis);
    let pass = inspect_module(
        move |effects: GlobalsModRefRead<'_, DynBrand>| -> IrResult<()> {
            let query = |function| -> IrResult<MemoryEffects> {
                Ok(effects
                    .result()
                    .memory_effects(function)?
                    .unwrap_or_else(MemoryEffects::unknown))
            };
            assert_eq!(MemoryEffects::unknown(), query(first)?);
            assert_eq!(MemoryEffects::none(), query(second)?);
            assert_eq!(MemoryEffects::read_only(), query(third)?);
            Ok(())
        },
    );
    run_module_pass(pass, module, &mut analyses)?;
    Ok(())
}

/// Structural counterpart to llvm/test/Analysis/GlobalsModRef/modreftest.ll.
/// The GVN check forwards a stored value across @doesnotmodX.
#[test]
fn disjoint_function_does_not_modify_the_global() -> IrResult<()> {
    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Analysis/GlobalsModRef/modreftest.ll"
    ))
    .expect("upstream assembly parses")
    .verify()?;
    let global = module.global("X").unwrap();
    let caller = module.function_dyn("test").unwrap();
    let callee = module.function_dyn("doesnotmodX").unwrap();
    let mut analyses = Analyses::new();
    analyses.register_module_analysis(GlobalsModRefAnalysis);
    let pass = inspect_module(
        move |effects: GlobalsModRefRead<'_, DynBrand>| -> IrResult<()> {
            let effects = effects.result();
            assert_eq!(
                effects.global_mod_ref(callee, global)?,
                Some(ModRefInfo::NoModRef)
            );
            assert_eq!(
                effects.global_mod_ref(caller, global)?,
                Some(ModRefInfo::ModRef)
            );
            Ok(())
        },
    );
    run_module_pass(pass, module, &mut analyses)?;
    Ok(())
}

/// Structural counterpart to
/// llvm/test/Analysis/GlobalsModRef/noescape-nocapture-nocallback.ll.
/// The pointer-use walk retains the globals passed to a declaration whose
/// argument is nocapture and that cannot call back into the module.
#[test]
fn noncapturing_noncallback_calls_keep_globals_trackable() -> IrResult<()> {
    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Analysis/GlobalsModRef/noescape-nocapture-nocallback.ll"
    ))
    .expect("upstream assembly parses")
    .verify()?;
    let expected = ["obj0", "obj3"].map(|name| module.global(name).unwrap());
    let mut analyses = Analyses::new();
    analyses.register_module_analysis(GlobalsModRefAnalysis);
    let pass = inspect_module(move |effects: GlobalsModRefRead<'_, DynBrand>| {
        assert_eq!(
            effects.result().tracked_globals().collect::<HashSet<_>>(),
            HashSet::from(expected)
        );
    });
    run_module_pass(pass, module, &mut analyses)?;
    Ok(())
}

/// llvmkit-specific freshness check with no upstream counterpart. Removing a
/// store in a callee changes the caller's summary while the call edge remains.
#[test]
fn editing_a_callee_refreshes_global_effects() -> IrResult<()> {
    let module = parse_dynamic(EXAMPLE).expect("example parses").verify()?;
    let increment = module.function_dyn("increment").unwrap();
    let update = module.function_dyn("update").unwrap();
    let dispatch = module.function_dyn("dispatch").unwrap();
    let counter = module.global("counter").unwrap();
    let untouched = module.global("untouched").unwrap();
    let published = module.global("published").unwrap();
    let mut analyses = Analyses::new();
    analyses.register_module_analysis(GlobalsModRefAnalysis);

    let pass = iterative_module(move |phases: &mut ModulePhases<'_, '_, '_, DynBrand>| {
        let query = |read: VerifiedRead<'_, DynBrand>,
                     input: GlobalsModRefRead<'_, DynBrand>|
         -> IrResult<ModRefInfo> {
            let effects = input.result();
            assert_eq!(
                effects.global_mod_ref(update, untouched)?,
                Some(ModRefInfo::NoModRef)
            );
            assert_eq!(effects.global_mod_ref(update, published)?, None);
            assert_eq!(effects.global_mod_ref(dispatch, counter)?, None);
            let read_instruction = |function: FunctionId<Dyn, DynBrand>| {
                let function = read.module().resolve(function).expect("live ID");
                let block = function
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                read.memory_instruction(block.instructions()?.next().unwrap())
            };
            let call = read_instruction(update)?;
            let location = read_instruction(increment)?
                .single_access_location()
                .unwrap();
            let bound = input.call_mod_ref(&call, &location)?;
            assert_eq!(bound, effects.global_mod_ref(update, counter)?);
            let alias = AAResults::with_basic_aa(&read, update)?.with_globals_mod_ref(&input)?;
            let block = read
                .module()
                .resolve(update)?
                .entry_block()
                .expect("coherent function body")
                .unwrap();
            let load = alias.memory_instruction(block.instructions()?.nth(1).unwrap())?;
            let caller_location = load.single_access_location().unwrap();
            let combined = alias.mod_ref_at(&call, &caller_location)?;
            assert_eq!(Some(combined), bound);
            Ok(combined)
        };
        assert_eq!(phases.read(query)??, ModRefInfo::ModRef);
        phases.edit(|editor| {
            let mut functions = editor.patch_functions()?;
            let mut body = functions.step()?.expect("increment is first");
            assert_eq!(body.function().id(), increment);
            let store = body
                .function()
                .entry_block()
                .expect("coherent function body")
                .unwrap()
                .instructions()?
                .nth(2)
                .unwrap()
                .as_non_terminator()
                .unwrap();
            body.erase(&store)
        })?;
        assert_eq!(phases.read(query)??, ModRefInfo::Ref);
        Ok(())
    });
    run_module_pass(pass, module, &mut analyses)?.verify()?;
    Ok(())
}

/// llvmkit-specific SCC regression with no upstream counterpart.
/// The function that receives a summary can reach an interposable definition
/// within its own SCC. It must not be analyzed as an exact body.
#[test]
fn interposable_member_makes_a_component_unknown() -> IrResult<()> {
    let module = parse_dynamic(
        "
        @counter = internal global i32 0

        define weak void @weak_member() {
          call void @exact_member()
          ret void
        }

        define void @exact_member() {
          call void @weak_member()
          ret void
        }
        ",
    )
    .expect("recursive example parses")
    .verify()?;
    let exact = module.function_dyn("exact_member").unwrap();
    let counter = module.global("counter").unwrap();
    let mut analyses = Analyses::new();
    analyses.register_module_analysis(GlobalsModRefAnalysis);
    let pass = inspect_module(
        move |effects: GlobalsModRefRead<'_, DynBrand>| -> IrResult<()> {
            assert_eq!(effects.result().global_mod_ref(exact, counter)?, None);
            Ok(())
        },
    );
    run_module_pass(pass, module, &mut analyses)?;
    Ok(())
}

/// llvmkit-specific SCC regression with no upstream counterpart. Each member
/// contributes a different access to the same tracked local global.
#[test]
fn recursive_members_share_the_union_of_global_effects() -> IrResult<()> {
    let module = parse_dynamic(
        "
        @counter = internal global i32 0

        define void @reader() {
          %old = load i32, ptr @counter
          call void @writer()
          ret void
        }

        define internal void @writer() {
          store i32 1, ptr @counter
          call void @reader()
          ret void
        }
        ",
    )
    .expect("recursive example parses")
    .verify()?;
    let reader = module.function_dyn("reader").unwrap();
    let writer = module.function_dyn("writer").unwrap();
    let counter = module.global("counter").unwrap();
    let mut analyses = Analyses::new();
    analyses.register_module_analysis(GlobalsModRefAnalysis);
    let pass = inspect_module(
        move |effects: GlobalsModRefRead<'_, DynBrand>| -> IrResult<()> {
            for member in [reader, writer] {
                assert_eq!(
                    effects.result().global_mod_ref(member, counter)?,
                    Some(ModRefInfo::ModRef)
                );
            }
            Ok(())
        },
    );
    run_module_pass(pass, module, &mut analyses)?;
    Ok(())
}

/// llvmkit-specific regression with no upstream counterpart. An opaque operand
/// bundle adds memory effects outside the callee's body.
#[test]
fn effectful_operand_bundle_prevents_a_callers_summary() -> IrResult<()> {
    let module = parse_dynamic(
        r#"
        @counter = internal global i32 0

        define internal void @callee() memory(none) {
          ret void
        }

        define void @caller() {
          call void @callee() [ "opaque"() ]
          %value = load i32, ptr @counter
          ret void
        }
        "#,
    )
    .expect("bundle example parses")
    .verify()?;
    let callee = module.function_dyn("callee").unwrap();
    let caller = module.function_dyn("caller").unwrap();
    let counter = module.global("counter").unwrap();
    let mut analyses = Analyses::new();
    analyses.register_module_analysis(GlobalsModRefAnalysis);
    let pass = inspect_module(
        move |read: VerifiedRead<'_, DynBrand>,
              effects: GlobalsModRefRead<'_, DynBrand>|
              -> IrResult<()> {
            assert_eq!(
                effects.result().global_mod_ref(callee, counter)?,
                Some(ModRefInfo::NoModRef)
            );
            assert_eq!(effects.result().global_mod_ref(caller, counter)?, None);
            let block = read
                .module()
                .resolve(caller)?
                .entry_block()
                .expect("coherent function body")
                .unwrap();
            let mut instructions = block.instructions()?;
            let call = read.memory_instruction(instructions.next().unwrap())?;
            let load = read.memory_instruction(instructions.next().unwrap())?;
            let location = load.single_access_location().unwrap();
            assert_eq!(
                effects.call_mod_ref(&call, &location)?,
                Some(ModRefInfo::ModRef)
            );
            Ok(())
        },
    );
    run_module_pass(pass, module, &mut analyses)?;
    Ok(())
}

/// llvmkit-specific regression with no upstream counterpart. Both operand
/// roles must be recognized when a store saves a global's address in itself.
#[test]
fn storing_an_address_in_its_own_global_is_a_pointer_escape() -> IrResult<()> {
    let module = parse_dynamic(
        "
        @pointer = internal global ptr null

        define void @save() {
          store ptr @pointer, ptr @pointer
          ret void
        }
        ",
    )
    .expect("store example parses")
    .verify()?;
    let pointer = module.global("pointer").unwrap();
    let save = module.function_dyn("save").unwrap();
    let mut analyses = Analyses::new();
    analyses.register_module_analysis(GlobalsModRefAnalysis);
    let pass = inspect_module(
        move |effects: GlobalsModRefRead<'_, DynBrand>| -> IrResult<()> {
            assert_eq!(effects.result().global_mod_ref(save, pointer)?, None);
            Ok(())
        },
    );
    run_module_pass(pass, module, &mut analyses)?;
    Ok(())
}

/// Structural counterpart to llvm/test/Analysis/GlobalsModRef/2008-09-03-ReadGlobals.ll.
/// The two calls to @e stay separate because it can read @g through a callback.
#[test]
fn readonly_declaration_can_read_through_a_callback() -> IrResult<()> {
    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Analysis/GlobalsModRef/2008-09-03-ReadGlobals.ll"
    ))
    .expect("upstream assembly parses")
    .verify()?;
    let declaration = module.function::<i32>("e")?.unwrap();
    let caller = module.function::<i32>("f")?.unwrap();
    let global = module.global("g").unwrap();
    let mut analyses = Analyses::new();
    analyses.register_module_analysis(GlobalsModRefAnalysis);
    let pass = inspect_module(
        move |effects: GlobalsModRefRead<'_, DynBrand>| -> IrResult<()> {
            let effects = effects.result();
            assert_eq!(
                effects.global_mod_ref(declaration, global)?,
                Some(ModRefInfo::Ref)
            );
            assert_eq!(
                effects.global_mod_ref(caller, global)?,
                Some(ModRefInfo::ModRef)
            );
            Ok(())
        },
    );
    run_module_pass(pass, module, &mut analyses)?;
    Ok(())
}

/// llvmkit-specific branding regression with no upstream counterpart. Two
/// copies of the same IR have matching slots and brand types but distinct
/// module identities. The queries accept typed function IDs directly.
#[test]
fn module_analyses_reject_foreign_ids_with_the_same_brand() -> IrResult<()> {
    let module = parse_dynamic(EXAMPLE).expect("example parses").verify()?;
    let foreign = parse_dynamic(EXAMPLE).expect("example parses").verify()?;
    let update = module.function::<()>("update")?.unwrap();
    let dispatch = module.function::<()>("dispatch")?.unwrap();
    let increment = module.function::<()>("increment")?.unwrap();
    let foreign_update = foreign.function::<()>("update")?.unwrap();
    let counter = module.global("counter").unwrap();
    let foreign_counter = foreign.global("counter").unwrap();

    let graph = CallGraph::new(module.verified_read())?;
    assert!(matches!(graph.callees(update)?, Some([_])));
    assert!(matches!(
        graph.callees(foreign_update),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        graph.components_from(foreign_update),
        Err(IrError::ForeignValueId)
    ));

    let mut analyses = Analyses::new();
    analyses.register_module_analysis(GlobalsModRefAnalysis);
    let pass = inspect_module(
        move |read: VerifiedRead<'_, DynBrand>,
              input: GlobalsModRefRead<'_, DynBrand>|
              -> IrResult<()> {
            let effects = input.result();
            assert_eq!(effects.global_mod_ref(dispatch, counter)?, None);
            assert_eq!(
                effects.global_mod_ref(update, counter)?,
                Some(ModRefInfo::ModRef)
            );
            assert!(matches!(
                effects.memory_effects(foreign_update),
                Err(IrError::ForeignValueId)
            ));
            assert!(matches!(
                effects.global_mod_ref(foreign_update, counter),
                Err(IrError::ForeignValueId)
            ));
            assert!(matches!(
                effects.global_mod_ref(dispatch, foreign_counter),
                Err(IrError::ForeignValueId)
            ));
            let foreign_instruction = foreign
                .resolve(foreign_update)?
                .entry_block()
                .expect("coherent function body")
                .unwrap()
                .instructions()?
                .next()
                .unwrap();
            let foreign_call = foreign.memory_instruction(foreign_instruction)?;
            let load = read
                .module()
                .resolve(increment)?
                .entry_block()
                .expect("coherent function body")
                .unwrap()
                .instructions()?
                .next()
                .unwrap();
            let location = read
                .memory_instruction(load)?
                .single_access_location()
                .unwrap();
            assert!(matches!(
                input.call_mod_ref(&foreign_call, &location),
                Err(IrError::ForeignValueId)
            ));
            let foreign_alias =
                AAResults::with_basic_aa(&foreign.verified_read(), foreign_update.as_dyn())?;
            assert!(matches!(
                foreign_alias.with_globals_mod_ref(&input),
                Err(IrError::ForeignValueId)
            ));
            Ok(())
        },
    );
    run_module_pass(pass, module, &mut analyses)?;
    Ok(())
}

/// Structural counterpart to llvm/test/Analysis/GlobalsModRef/no-escape.ll.
/// LICM can hoist the load from @c across @foo because the pointer loaded
/// from @e cannot refer to @c. LLVM's AA evaluator with globals-aa reports
/// NoModRef for @foo and Mod for @bar on @c in the original fixture.
#[test]
fn call_effects_rule_out_a_pointer_loaded_from_another_global() -> IrResult<()> {
    let module = parse_dynamic(include_str!(
        "fixtures/upstream/Analysis/GlobalsModRef/no-escape.ll"
    ))
    .expect("upstream assembly parses")
    .verify()?;
    let main = module.function::<i32>("main")?.unwrap();
    let mut analyses = Analyses::new();
    analyses.register_module_analysis(GlobalsModRefAnalysis);
    let pass = inspect_module(
        move |read: VerifiedRead<'_, DynBrand>,
              effects: GlobalsModRefRead<'_, DynBrand>|
              -> IrResult<()> {
            let function = read.module().resolve(main)?;
            let blocks = function
                .basic_blocks()
                .expect("coherent function body")
                .collect::<Vec<_>>();
            let mut loop_instructions = blocks[1].instructions()?;
            let load = loop_instructions.nth(1).unwrap();
            let load = read.memory_instruction(load)?;
            let location = load.single_access_location().unwrap();
            let foo = loop_instructions
                .find(|instruction| instruction.opcode() == Opcode::Call)
                .unwrap();
            let bar = blocks[0]
                .instructions()?
                .find(|instruction| instruction.opcode() == Opcode::Call)
                .unwrap();
            assert_eq!(
                effects.call_mod_ref(&read.memory_instruction(foo)?, &location)?,
                Some(ModRefInfo::NoModRef)
            );
            assert_eq!(
                effects.call_mod_ref(&read.memory_instruction(bar)?, &location)?,
                Some(ModRefInfo::Mod)
            );
            assert_eq!(effects.call_mod_ref(&load, &location)?, None);
            let local = AAResults::with_basic_aa(&read, main.as_dyn())?;
            let foo = local.memory_instruction(foo)?;
            let bar = local.memory_instruction(bar)?;
            assert_eq!(local.mod_ref_at(&foo, &location)?, ModRefInfo::ModRef);
            let combined = local.with_globals_mod_ref(&effects)?;
            assert_eq!(combined.mod_ref_at(&foo, &location)?, ModRefInfo::NoModRef);
            assert_eq!(combined.mod_ref_at(&bar, &location)?, ModRefInfo::Mod);
            assert_eq!(combined.mod_ref(&foo)?, ModRefInfo::ModRef);
            Ok(())
        },
    );
    run_module_pass(pass, module, &mut analyses)?;
    Ok(())
}

/// llvmkit-specific query regression with no upstream counterpart. The bound
/// uses the actual argument even when the declaration contributes no named
/// global effects. An escaping local function disables the same query.
#[test]
fn call_effects_include_the_actual_argument_and_guard_escaping_local_functions() -> IrResult<()> {
    const SOURCE: &str = "
        @counter = internal global i32 0

        declare void @read_arg(ptr captures(none)) nocallback nosync memory(argmem: read)

        define internal void @local() {
          ret void
        }

        define i32 @read() {
          call void @read_arg(ptr @counter)
          %value = load i32, ptr @counter
          ret i32 %value
        }
    ";
    for (source, expected) in [
        (SOURCE.to_owned(), ModRefInfo::Ref),
        (
            format!("{SOURCE}\n@escape = global ptr @local\n"),
            ModRefInfo::ModRef,
        ),
    ] {
        let module = parse_dynamic(source)
            .expect("query fixture parses")
            .verify()?;
        let reader = module.function::<i32>("read")?.unwrap();
        let declaration = module.function::<()>("read_arg")?.unwrap();
        let global = module.global("counter").unwrap();
        let mut analyses = Analyses::new();
        analyses.register_module_analysis(GlobalsModRefAnalysis);
        let pass = inspect_module(
            move |read: VerifiedRead<'_, DynBrand>,
                  effects: GlobalsModRefRead<'_, DynBrand>|
                  -> IrResult<()> {
                let function = read.module().resolve(reader)?;
                let block = function
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                let mut instructions = block.instructions()?;
                let call = read.memory_instruction(instructions.next().unwrap())?;
                let load = read.memory_instruction(instructions.next().unwrap())?;
                let location = load.single_access_location().unwrap();
                assert_eq!(
                    effects.result().global_mod_ref(declaration, global)?,
                    Some(ModRefInfo::NoModRef)
                );
                assert_eq!(effects.call_mod_ref(&call, &location)?, Some(expected));
                Ok(())
            },
        );
        run_module_pass(pass, module, &mut analyses)?;
    }
    Ok(())
}
