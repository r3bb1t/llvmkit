use std::collections::HashSet;

use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    Analyses, CallGraph, DynBrand, GlobalsModRefAnalysis, GlobalsModRefRead, IrError, IrResult,
    MemoryEffects, ModRefInfo, ModulePhases, inspect_module, iterative_module, run_module_pass,
};

const EXAMPLE: &str = include_str!("../examples/global_memory_effects.ll");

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
        let mut functions = module.as_view().functions();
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
        let query = |effects: GlobalsModRefRead<'_, DynBrand>| {
            let effects = effects.result();
            assert_eq!(
                effects.global_mod_ref(update, untouched)?,
                Some(ModRefInfo::NoModRef)
            );
            assert_eq!(effects.global_mod_ref(update, published)?, None);
            assert_eq!(effects.global_mod_ref(dispatch, counter)?, None);
            effects.global_mod_ref(update, counter)
        };
        assert_eq!(phases.read(query)??, Some(ModRefInfo::ModRef));
        phases.edit(|editor| {
            let mut functions = editor.patch_functions();
            let body = functions.step().expect("increment is first");
            assert_eq!(body.function().id(), increment);
            let store = body
                .function()
                .entry_block()
                .unwrap()
                .instructions()
                .nth(2)
                .unwrap()
                .as_non_terminator()
                .unwrap();
            body.erase(&store)
        })?;
        assert_eq!(phases.read(query)??, Some(ModRefInfo::Ref));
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
        move |effects: GlobalsModRefRead<'_, DynBrand>| -> IrResult<()> {
            assert_eq!(
                effects.result().global_mod_ref(callee, counter)?,
                Some(ModRefInfo::NoModRef)
            );
            assert_eq!(effects.result().global_mod_ref(caller, counter)?, None);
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
        move |effects: GlobalsModRefRead<'_, DynBrand>| -> IrResult<()> {
            let effects = effects.result();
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
            Ok(())
        },
    );
    run_module_pass(pass, module, &mut analyses)?;
    Ok(())
}
