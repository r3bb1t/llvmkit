//! Public parser facade integration tests.
//!
//! Mirrors upstream `Parser.h` / `Parser.cpp` entry points exercised by
//! `unittests/AsmParser/AsmParserTest.cpp`.

use llvmkit_asmparser::file_loc::{FileLoc, FileLocRange};
use llvmkit_asmparser::parse_error::ParseError;
use llvmkit_asmparser::parser;
use llvmkit_asmparser::{ParserConfig, parse_dynamic, parse_dynamic_with_config, parse_into};
use llvmkit_ir::{AnyTypeEnum, BrandError, IrError, Module, module_new};

const MINIMAL: &str = include_str!("fixtures/facade_minimal.ll");
const INCOMPLETE_IR_DECLARATIONS: &str =
    include_str!("fixtures/upstream/Assembler/incomplete-ir/declarations.ll");

/// Ports `unittests/AsmParser/AsmParserTest.cpp::TEST(AsmParserTest,
/// ParseAssemblyString)` to the Rust facade.
#[test]
fn parse_assembly_string_round_trips_module() {
    parser::parse_assembly(MINIMAL, |module, _parsed| {
        let printed = format!("{module}");
        assert!(printed.contains("target triple = \"x86_64-pc-linux-gnu\""));
        assert!(printed.contains("define i32 @main()"));
        assert!(printed.contains("ret i32 0"));
    })
    .expect("facade parse succeeds");
}

/// llvmkit-specific (cycle C4): the closure-free entry points hand back the
/// **owned** module, so the caller can `verify()` it — which the closure forms
/// cannot do, because they only lend the module by reference.
#[test]
fn parse_dynamic_returns_an_owned_verifiable_module() {
    let module = parse_dynamic(MINIMAL).expect("owned parse succeeds");
    let module = module.verify().expect("parsed module verifies");
    let printed = format!("{module}");
    assert!(printed.contains("target triple = \"x86_64-pc-linux-gnu\""));
    assert!(printed.contains("define i32 @main()"));
    assert!(printed.contains("ret i32 0"));
}

/// The owned module is a value: it can be pushed into a `Vec` and outlive the
/// call that produced it. `DynBrand` is registry-exempt, so many can be live.
#[test]
fn parse_dynamic_modules_collect_into_a_vec() {
    let sources = [
        "@a = global i32 1
",
        "@b = global i32 2
",
        "@c = global i32 3
",
    ];
    let modules: Vec<_> = sources
        .into_iter()
        .map(|src| parse_dynamic(src).expect("owned parse succeeds"))
        .collect();
    assert_eq!(modules.len(), 3);
    // Distinct modules, separated by the runtime tag.
    assert_ne!(modules[0].id(), modules[1].id());
    assert_ne!(modules[1].id(), modules[2].id());
    assert!(format!("{}", modules[2]).contains("@c = global i32 3"));
}

/// llvmkit-specific (**no upstream counterpart**): C++ has no compile-time
/// module identity. Locks the replacement for the deleted `parse_branded`:
/// the caller claims the brand, names the module, and hands both to
/// `parse_into`, so no brand outcome enters `ParseError`.
#[test]
fn a_branded_module_is_claimed_by_the_caller_then_parsed_into() {
    struct ParsedFacade;
    impl llvmkit_ir::ModuleBrand for ParsedFacade {}

    let module = Module::branded::<ParsedFacade, _>("facade.ll").expect("brand is free");
    let module = parse_into(module, MINIMAL).expect("branded parse succeeds");
    assert_eq!(module.name(), "facade.ll");

    // The brand is held, so a second claim is refused — by `BrandError`, which
    // `ParseError` no longer has a variant for.
    assert!(matches!(
        Module::branded::<ParsedFacade, _>("again"),
        Err(BrandError::InUse { .. })
    ));

    let module = module.verify().expect("parsed module verifies");
    assert!(format!("{module}").contains("define i32 @main()"));
}

/// `parse_into` lets the caller pick the module — here an unnameable
/// `module_new!` brand — and hands the same token straight back.
#[test]
fn parse_into_fills_a_caller_supplied_module() {
    let module = module_new!("caller-named").expect("fresh brand");
    let id_before = module.id();
    let module = parse_into(module, MINIMAL).expect("parse into succeeds");
    assert_eq!(module.id(), id_before);
    assert_eq!(module.name(), "caller-named");
    let module = module.verify().expect("parsed module verifies");
    assert!(format!("{module}").contains("define i32 @main()"));
}

/// Review Focus 1 of the type-constructor validity plan (llvmkit-specific; the
/// rule is upstream's — `StructType::setBody` is never called twice on one
/// named struct): a parsed module that already holds `%Point` with another
/// body refuses a derived `Point` schema with `StructBodyMismatch` — never a
/// panic, never a silently different struct. The hand-built form is
/// `llvmkit-ir/tests/derived_struct_schema.rs::a_hand_built_different_body_is_refused`.
#[test]
fn a_different_existing_body_is_refused() {
    #[derive(llvmkit_macros::IrStruct)]
    struct Point {
        x: i32,
        y: i32,
    }
    let Point { x, y } = Point { x: 1, y: 2 };
    let _ = x + y;

    let module = module_new!("parsed-point").expect("fresh brand");
    let mut module = parse_into(module, "%Point = type { i64 }\n").expect("parse into succeeds");
    assert_eq!(
        module
            .layout_token()
            .types()
            .get_or_insert_struct_of::<Point>(),
        Err(IrError::StructBodyMismatch {
            name: "Point".into(),
        })
    );
}

/// llvmkit-specific (**no upstream counterpart**): upstream's file entry points
/// exist because `MemoryBufferRef` bundles the bytes with their identifier;
/// llvmkit hangs the identifier on the `Module`, so the caller supplies both
/// directly. Locks that the parser never opens a file: reading is the caller's
/// `std::io::Error`, and parsing is `ParseError`, with no type spanning both.
#[test]
fn the_caller_reads_the_file_and_names_the_module() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/facade_minimal.ll"
    );
    let source = std::fs::read(path).expect("fixture reads");

    let module = parse_into(
        Module::dynamic("facade_minimal.ll").expect("create test module"),
        &source,
    )
    .expect("owned parse succeeds");
    assert_eq!(module.name(), "facade_minimal.ll");

    let module = module.verify().expect("parsed module verifies");
    assert!(format!("{module}").contains("define i32 @main()"));
}

/// Ports the closure half of `llvm/lib/AsmParser/Parser.cpp::parseAssembly`,
/// whose `MemoryBufferRef` carries the buffer identifier that becomes the
/// module's. `parse_assembly_with_name` is llvmkit's spelling of that pairing:
/// the closure form constructs the module itself, so the name must be a
/// parameter rather than a property of the bytes.
#[test]
fn parse_assembly_with_name_uses_the_given_module_name() {
    let source = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/facade_minimal.ll"
    ))
    .expect("fixture reads");

    parser::parse_assembly_with_name(
        "facade_minimal.ll",
        &source,
        &ParserConfig::DEFAULT,
        |module, _parsed| {
            assert_eq!(module.name(), "facade_minimal.ll");
            let printed = format!("{module}");
            assert!(printed.contains("define i32 @main()"));
            assert!(printed.contains("ret i32 0"));
        },
    )
    .expect("closure parse succeeds");
}

/// Mirrors `LLParser.cpp::parseTypeAtBeginning`: parsing stops after the
/// first type and reports the consumed byte count.
#[test]
fn parse_type_at_beginning_reports_read_count() {
    let mut module = module_new!("facade_type_prefix").expect("fresh module");
    let (ty, consumed) = parser::parse_type_at_beginning(b"i32, rest", &mut module.layout_token())
        .expect("type prefix parses");
    assert_eq!(consumed, 3);
    assert!(matches!(AnyTypeEnum::from(ty), AnyTypeEnum::Int(t) if t.bit_width() == 32));
}

/// Mirrors `LLParser.cpp::parseType`: the standalone facade requires EOF.
#[test]
fn parse_type_requires_end() {
    let mut module = module_new!("facade_type_eof").expect("fresh module");
    let err = parser::parse_type(b"i32 trailing", &mut module.layout_token())
        .expect_err("trailing token rejected");
    match err {
        ParseError::Expected { expected, .. } => assert_eq!(expected, "end of string"),
        other => panic!("unexpected error variant: {other:?}"),
    }
}

/// Mirrors `LLParser.cpp::parseTargetExtType`: target extension types parse
/// their name plus type and integer parameters.
#[test]
fn parse_target_extension_type() {
    let mut module = module_new!("facade_target_ext_type").expect("fresh module");
    let ty = parser::parse_type(b"target(\"aarch64.svcount\")", &mut module.layout_token())
        .expect("target extension type parses");
    assert_eq!(format!("{ty}"), "target(\"aarch64.svcount\")");
    assert!(matches!(
        AnyTypeEnum::from(ty),
        AnyTypeEnum::TargetExt(t) if t.name() == "aarch64.svcount"
    ));

    let with_params = parser::parse_type(
        b"target(\"spirv.Image\", i32, 7)",
        &mut module.layout_token(),
    )
    .expect("target extension type with parameters parses");
    assert_eq!(format!("{with_params}"), "target(\"spirv.Image\", i32, 7)");
}

/// Mirrors `LLParser.cpp::parseTargetExtType`: type parameters must precede
/// integer parameters in target extension types. The message is upstream's
/// `expected uint32 param`; llvmkit reported a generic production name until
/// the `SeenInt` guard was ported.
#[test]
fn parse_target_extension_rejects_type_after_integer_param() {
    let mut module = module_new!("facade_target_ext_bad_param_order").expect("fresh module");
    let err = parser::parse_type(
        b"target(\"spirv.Image\", 7, i32)",
        &mut module.layout_token(),
    )
    .expect_err("type parameter after integer parameter is malformed");
    assert_eq!(err.to_string(), "expected uint32 param");
}

/// Mirrors `LLParser.cpp::parseStandaloneConstantValue` through the facade.
#[test]
fn parse_constant_value_uses_slot_mapping() {
    let mut owner = module_new!("facade_constant").expect("fresh module");
    let mut key = owner.layout_token();
    let module = key.module();
    let i32_ty = module.i32_type().as_type();
    let constant = parser::parse_constant_value(b"42", &mut key, i32_ty).expect("constant parses");
    assert_eq!(constant.ty(), i32_ty);
}

/// `ASSERT_EQ_LOC` from `unittests/AsmParser/AsmParserTest.cpp`: two ranges
/// are equal when each contains the other.
#[track_caller]
fn assert_eq_loc(left: FileLocRange, right: FileLocRange) {
    assert!(
        left.contains_range(right) && right.contains_range(left),
        "left location: {}:{} - {}:{}\nright location: {}:{} - {}:{}",
        left.start.line,
        left.start.col,
        left.end.line,
        left.end.col,
        right.start.line,
        right.start.col,
        right.end.line,
        right.end.col,
    );
}

/// Ports `unittests/AsmParser/AsmParserTest.cpp::TEST(AsmParserTest,
/// ParserObjectLocations)` — the same source, the same three expected
/// [`FileLocRange`]s, and the same "the point query and the range query name
/// the same object" cross-checks.
///
/// The source is spelled here rather than loaded from a fixture because the
/// upstream test spells it inline too, and the expected columns are counted
/// off exactly those bytes.
#[test]
fn parser_object_locations() {
    let source = concat!(
        "define i32 @main() {\n",
        "entry:\n",
        "    %a = add i32 1, 2\n",
        "    ret i32 %a\n",
        "}\n"
    );
    parser::parse_assembly_with_context(source.as_bytes(), |module, _parsed, context| {
        let main_id = module.function_dyn("main").expect("@main is defined");
        let main_fn = module.resolve(main_id).expect("live ID");

        let main_loc = context
            .function_location(main_fn)
            .expect("@main has a recorded range");
        assert_eq_loc(
            main_loc,
            FileLocRange::new(FileLoc::new(0, 0), FileLoc::new(4, 1)),
        );
        assert_eq!(
            context.function_at(main_loc.start),
            context.function_at_range(main_loc)
        );

        let entry_bb = main_fn
            .basic_blocks()
            .expect("coherent function body")
            .next()
            .expect("@main has an entry block");
        let entry_loc = context
            .block_location(&entry_bb)
            .expect("the entry block has a recorded range");
        assert_eq_loc(
            entry_loc,
            FileLocRange::new(FileLoc::new(1, 0), FileLoc::new(3, 14)),
        );
        assert_eq!(
            context.block_at(entry_loc.start),
            context.block_at_range(entry_loc)
        );

        let instruction_locations = [
            FileLocRange::new(FileLoc::new(2, 4), FileLoc::new(2, 21)),
            FileLocRange::new(FileLoc::new(3, 4), FileLoc::new(3, 14)),
        ];
        for (instruction, expected) in entry_bb
            .instructions()
            .expect("live fixture block")
            .zip(instruction_locations)
        {
            let loc = context
                .instruction_location(&instruction)
                .expect("the instruction has a recorded range");
            assert_eq_loc(loc, expected);
            assert_eq!(
                context.instruction_at(loc.start),
                context.instruction_at_range(loc)
            );
        }
    })
    .expect("context parse succeeds");
}

/// llvmkit-specific: the registry is filled from real token spans, so a
/// construct that is *not* at the position a line-scanning heuristic would
/// guess is still found. Closest upstream anchor: the same three
/// `ParserContext->add*Location` calls in `LLParser::parseDefine` /
/// `parseBasicBlock`, which are span-driven by construction and so have
/// nothing to assert about it.
#[test]
fn parser_context_records_several_functions_on_one_line() {
    // Two definitions sharing a line, and a body whose instruction does not
    // start the line it is on.
    let source = "define void @a() { entry: ret void } define void @b() { entry: ret void }\n";
    parser::parse_assembly_with_context(source.as_bytes(), |module, _parsed, context| {
        let a = module
            .resolve(module.function_dyn("a").expect("@a is defined"))
            .expect("live ID");
        let b = module
            .resolve(module.function_dyn("b").expect("@b is defined"))
            .expect("live ID");
        let a_loc = context.function_location(a).expect("@a has a range");
        let b_loc = context.function_location(b).expect("@b has a range");
        assert_eq_loc(
            a_loc,
            FileLocRange::new(FileLoc::new(0, 0), FileLoc::new(0, 36)),
        );
        assert_eq_loc(
            b_loc,
            FileLocRange::new(FileLoc::new(0, 37), FileLoc::new(0, 73)),
        );
        // The reverse lookup separates them, which the old whole-line
        // heuristic could not.
        assert_eq!(context.function_at(FileLoc::new(0, 10)), Some(a));
        assert_eq!(context.function_at(FileLoc::new(0, 50)), Some(b));
    })
    .expect("context parse succeeds");
}

/// Ports `test/Assembler/incomplete-ir-declarations.ll`, whose
/// `RUN: opt -S -allow-incomplete-ir` is [`ParserConfig::allow_incomplete_ir`]
/// here. The fixture is checked in verbatim; its six `CHECK` lines are
/// asserted below in its own order.
///
/// **One of the six lines diverges and is asserted as it actually is, not
/// trimmed**, and it is recorded in `docs/divergences.md`: `@fn1`'s
/// declaration prints its parameter *names*.
/// `AssemblyWriter::printFunction` branches on `F->isDeclaration()` and prints
/// only the types there; llvmkit's `fmt_function_header` prints names
/// unconditionally, so the line reads `declare void @fn1(i32 %0)`. Unrelated
/// to this fixture and pre-existing — `crates/llvmkit-ir/tests/
/// builder_call.rs::…` already pins `declare float @llvm.acos.f32(float %0)`.
///
/// The `@fn2` line used to diverge too: llvmkit built a real `declare void
/// @fn2(i32)` at the *first* call site instead of routing a direct callee
/// through a `ForwardRefVals` placeholder, so `GetCommonFunctionType` never
/// got the chance to answer null for its three disagreeing call sites. The
/// callee position goes through `global_forward_ref` now, so the `i8` fallback
/// is reached.
#[test]
fn incomplete_ir_declarations() {
    let config = ParserConfig {
        allow_incomplete_ir: true,
        ..ParserConfig::DEFAULT
    };
    let module = parse_dynamic_with_config(INCOMPLETE_IR_DECLARATIONS, &config)
        .expect("incomplete IR parses");
    let printed = format!("{module}");
    // `@g1`..`@g4` are never callees — an argument, two pointer operands and a
    // return operand — so each takes upstream's dummy `i8` fallback, and so
    // does `@fn2`, whose three call sites disagree.
    for expected in [
        "@fn2 = external global i8",
        "@g1 = external global i8",
        "@g2 = external global i8",
        "@g3 = external global i8",
        "@g4 = external global i8",
        // `@fn1` is called twice at one signature, which is the whole point of
        // `GetCommonFunctionType`. The printer divergence supplies the ` %0`.
        "declare void @fn1(i32 %0)",
    ] {
        assert!(
            printed.contains(expected),
            "missing {expected} in:\n{printed}"
        );
    }
}

/// llvmkit-specific: the same fixture under the **default** configuration,
/// pinning that `allow_incomplete_ir` is off unless asked for. Upstream has no
/// negative fixture for the declaration half — `AllowIncompleteIR` is
/// `cl::init(false)` and every other `test/Assembler` fixture depends on it —
/// so the closest anchor is `LLParser::validateEndOfModule`'s
/// `use of undefined value '@…'` guard.
///
/// The reported name is `@fn1`, upstream's: `validateEndOfModule` reports
/// `ForwardRefVals.begin()`, which for a sorted `std::map` is the
/// lexicographically first leftover, and llvmkit's `forward_ref_globals` is a
/// `BTreeMap` holding every `@`-reference — callee or not — for the same
/// reason. It used to answer `@g1`, because a direct callee lived in a second
/// map swept afterwards.
#[test]
fn incomplete_ir_is_rejected_by_default() {
    let err = parse_dynamic(INCOMPLETE_IR_DECLARATIONS)
        .expect_err("incomplete IR is refused without the option");
    assert_eq!(err.to_string(), "use of undefined value '@fn1'");
}

/// llvmkit-specific: [`ParserConfig::data_layout_callback`] replaces the
/// file's `target datalayout` before it is parsed, and sees the target triple
/// beside it. Upstream ships no unit test for `DataLayoutCallbackTy`; the
/// closest anchor is `LLParser::parseTargetDefinitions`, which holds the
/// string tentative across the whole leading run for exactly this.
#[test]
fn data_layout_callback_overrides_the_files_layout() {
    let seen = std::cell::RefCell::new(Vec::new());
    let callback = |triple: &str, layout: &str| {
        seen.borrow_mut()
            .push((triple.to_owned(), layout.to_owned()));
        Some("e-p:32:32".to_owned())
    };
    let config = ParserConfig {
        data_layout_callback: Some(&callback),
        ..ParserConfig::DEFAULT
    };
    let source = concat!(
        "target datalayout = \"e-p:64:64\"\n",
        "target triple = \"x86_64-pc-linux-gnu\"\n",
    );
    let module = parse_dynamic_with_config(source, &config).expect("override parses");
    // The callback runs once, after the whole leading run, so it sees the
    // triple declared *below* the layout string.
    assert_eq!(
        seen.into_inner(),
        vec![("x86_64-pc-linux-gnu".to_owned(), "e-p:64:64".to_owned())]
    );
    assert!(format!("{module}").contains("target datalayout = \"e-p:32:32\""));
}

/// llvmkit-specific: a callback answering `None` keeps the file's own layout
/// string, which is the default callback upstream installs
/// (`[](StringRef, StringRef) { return std::nullopt; }`).
#[test]
fn data_layout_callback_declining_keeps_the_files_layout() {
    let callback = |_: &str, _: &str| None;
    let config = ParserConfig {
        data_layout_callback: Some(&callback),
        ..ParserConfig::DEFAULT
    };
    let module = parse_dynamic_with_config("target datalayout = \"e-p:64:64\"\n", &config)
        .expect("declined override parses");
    assert!(format!("{module}").contains("target datalayout = \"e-p:64:64\""));
}

/// Assert a module carries upstream's string-parse identifier, in both places
/// it is observable: the stored name, and the `; ModuleID` comment
/// `AssemblyWriter::printModule` prints from it. The second is what actually
/// locks the divergence — the name reaches output only through that line.
fn assert_named_like_upstream(module: &Module<llvmkit_ir::DynBrand, llvmkit_ir::Unverified>) {
    assert_eq!(module.name(), "<string>");
    assert!(
        format!("{module}").starts_with("; ModuleID = '<string>'\n"),
        "printed module did not open with upstream's ModuleID line:\n{module}"
    );
}

/// Ports `llvm/lib/AsmParser/Parser.cpp::parseAssemblyString`, which builds
/// `MemoryBufferRef F(AsmString, "<string>")` — so a module parsed from a
/// string, with no filename to take an identifier from, is named `<string>`
/// and prints that in its `; ModuleID` comment.
///
/// Covers **every** entry point that supplies the default, not just one. Five
/// entry points carry it, and a mutation run proved the suite blind to four of
/// them: reverting those four to `"asm"` left the whole workspace green. Each
/// arm below fails independently if its own site regresses.
#[test]
fn a_string_parsed_module_is_named_like_upstreams() {
    // Owned form.
    let module = parse_dynamic(MINIMAL).expect("parse succeeds");
    assert_named_like_upstream(&module);
    let module = module.verify().expect("parsed module verifies");
    assert!(format!("{module}").contains("define i32 @main()"));

    let module = parse_dynamic_with_config(MINIMAL, &ParserConfig::DEFAULT)
        .expect("configured parse succeeds");
    assert_named_like_upstream(&module);

    // Closure forms. Each reaches the default by its own path.
    parser::parse_assembly(MINIMAL, |module, _parsed| {
        assert_named_like_upstream(module)
    })
    .expect("closure parse succeeds");

    parser::parse_assembly_with_config(MINIMAL, &ParserConfig::DEFAULT, |module, _parsed| {
        assert_named_like_upstream(module)
    })
    .expect("configured closure parse succeeds");

    parser::parse_assembly_with_index(MINIMAL, |module, _parsed| {
        assert_named_like_upstream(module)
    })
    .expect("index parse succeeds");

    parser::parse_assembly_with_context(MINIMAL, |module, _parsed, _context| {
        assert_named_like_upstream(module)
    })
    .expect("context parse succeeds");
}

/// llvmkit-specific (**no upstream counterpart**): upstream's
/// `Parser.cpp::parseSummaryIndexAssembly` builds no `Module` at all — it
/// passes a null `Module *` — so there is no identifier of upstream's to port
/// and nothing to compare against.
///
/// Pins a deliberate exception rather than a behaviour. When the string-parse
/// default moved to `<string>`, this site kept `"summary"` on the reasoning
/// that its module is scaffolding: dropped, never printed, and not read by the
/// GUID computation, which uses `source_filename()`. Without this test a lone
/// `"summary"` among four `<string>`s reads as a straggler someone missed, and
/// "fixing" it would pass the suite.
/// Read at the source level, not through the API, and deliberately so: the
/// scaffold module is dropped inside the call and its name reaches no caller,
/// so no runtime assertion can observe it. That unobservability is exactly why
/// the site needs a guard — nothing else in the suite would notice it change.
/// Same idiom as this crate's other source-reading guards.
#[test]
fn the_summary_index_scaffold_module_keeps_its_own_name() {
    const PARSER_RS: &str = include_str!("../src/parser.rs");

    assert!(
        PARSER_RS.contains(r#"let mut module = Module::dynamic("summary")?;"#),
        "parse_summary_index_assembly's scaffold module must keep its own name: \
         upstream's parseSummaryIndexAssembly builds no Module at all, so there \
         is no identifier to match and routing this site through the \
         string-parse default would invent a behaviour rather than port one"
    );
}

/// llvmkit-specific follow-on use of the slots in
/// llvm/lib/AsmParser/LLParser.cpp LLParser::parseStandaloneConstantValue.
/// The resulting constant must survive another loan of the parser's writer.
#[test]
fn follow_on_constants_keep_the_parser_slots_and_owner() {
    parser::parse_assembly("%Pair = type { i32, i32 }\n", |ir, mut parsed| {
        let ty = parsed
            .parse_type("[1 x %Pair]")
            .expect("the parser supplied %Pair");
        let text = "[%Pair { i32 7, i32 8 }]";
        let seven = ir.i32_type().const_int(7_i32).as_erased();
        assert_eq!(seven.num_uses().expect("live fixture value"), 0);
        let first = parsed.parse_constant_value(text, ty).expect("nested array");
        let second = parsed
            .parse_constant_value(text, ty)
            .expect("same nested array");
        assert_eq!(first, second);
        assert_eq!(first.ty(), ty);
        assert_eq!(seven.num_uses().expect("live fixture value"), 1);
    })
    .expect("type definition");
}

/// llvmkit-specific owner checks before LLParser::parseConstantValue and
/// LLParser::parseGlobalValueVector in llvm/lib/AsmParser/LLParser.cpp.
#[test]
fn standalone_constants_refuse_foreign_types_and_slots() {
    let mut home = Module::dynamic("home").expect("create test module");
    let mut key = home.layout_token();
    let ir = key.module();
    let mut other = Module::dynamic("other").expect("create test module");
    let mut second = other.layout_token();
    let foreign = second.module();
    let ty = ir.i32_type().as_type();
    let foreign_ty = foreign.i32_type().as_type();
    let mut slots = llvmkit_asmparser::SlotMapping::new();
    assert!(parser::parse_constant_value("7", &mut key, foreign_ty).is_err());
    slots.named_types.insert("Foreign".into(), foreign_ty);
    assert!(parser::parse_constant_value_with_slots("7", &mut key, ty, &slots).is_err());
    assert!(parser::parse_type_with_slots("%Foreign", &mut key, &slots).is_err());
    slots.named_types.clear();
    let id = second
        .globals()
        .add_typed_function::<(), (), _>("f", llvmkit_ir::Linkage::External)
        .expect("function");
    let function = foreign.resolve(id).expect("live").as_function().as_dyn();
    slots
        .global_values
        .add(0, function.into())
        .expect("first slot");
    assert!(parser::parse_constant_value_with_slots("7", &mut key, ty, &slots).is_err());
    assert!(!function.as_erased().has_uses().expect("live fixture value"));
    assert_eq!(
        parser::parse_constant_value("7", &mut key, ty)
            .expect("own type")
            .ty(),
        ty
    );
}

/// llvm/lib/AsmParser/LLParser.cpp LLParser::parseGlobalValueVector and
/// LLParser::parseValID. A nested constant operand needs the permission
/// split off for the duration of a function body.
#[test]
fn function_operands_can_nest_constant_expressions() {
    let module = parse_dynamic(
        "define [2 x i32] @f() {\nentry:\n ret [2 x i32] [i32 add (i32 1, i32 2), i32 4]\n}\n",
    )
    .expect("constant array inside a block");
    let verified = module.verify().expect("valid return");
    assert!(
        verified
            .to_string()
            .contains("ret [2 x i32] [i32 3, i32 4]")
    );
}

/// llvm/lib/AsmParser/LLParser.cpp LLParser::parseMDNodeVector enters
/// LLParser::parseValueAsMetadata with no local symbol scope, including
/// while a block builder is active.
#[test]
fn instruction_metadata_can_contain_an_aggregate_operand() {
    let module = parse_dynamic(
        "define void @f() {\nentry:\n ret void, !custom !{[2 x i32] [i32 7, i32 8]}\n}\n",
    )
    .expect("inline metadata");
    let verified = module.verify().expect("valid metadata");
    assert!(verified.to_string().contains("[2 x i32] [i32 7, i32 8]"));
}
