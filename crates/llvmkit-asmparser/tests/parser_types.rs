//! Type-definition parsing: identity, forward references, and aliases.
//!
//! Mirrors `LLParser::parseStructDefinition` and the `%name` / `%N` arms of
//! `LLParser::parseType`. Citations live in `UPSTREAM.md`.

use llvmkit_asmparser::{ll_parser::Parser, parse_error::ParseError};
use llvmkit_ir::Module;

pub mod support;

use support::{Check, check_directives, rejection_at};

fn parse_render(module_name: &str, src: &[u8]) -> String {
    let mut module = Module::dynamic(module_name).expect("create test module");
    Parser::new(src, module.layout_token())
        .expect("parse constructor")
        .parse_module()
        .expect("parse succeeded");
    format!("{module}")
}

fn parse_err(src: &[u8]) -> ParseError {
    let mut module = Module::dynamic("parser_types_err").expect("create test module");
    Parser::new(src, module.layout_token())
        .expect("parse constructor")
        .parse_module()
        .expect_err("parse rejected")
}

/// Two numbered types with identical bodies are *distinct* types, because
/// `%N = type ...` creates an identified struct (`StructType::create`), not a
/// literal one (`StructType::get`). llvmkit minted a literal struct for each,
/// so structural uniquing silently merged them.
///
/// No upstream `.ll` isolates this; the rule is the `StructType::create` call
/// in `LLParser::parseStructDefinition`, and the observable consequence is
/// that both definitions survive the round-trip.
#[test]
fn numbered_types_with_equal_bodies_stay_distinct() {
    let text = parse_render(
        "numbered_type_identity",
        b"%0 = type { i32 }\n%1 = type { i32 }\n@g = global %1 zeroinitializer\n",
    );
    assert!(text.contains("%0 = type { i32 }"), "{text}");
    assert!(text.contains("%1 = type { i32 }"), "{text}");
    assert!(text.contains("@g = global %1 zeroinitializer"), "{text}");
}

/// A numbered type may be defined at any slot: upstream's `NumberedTypes` is
/// a plain map with no monotonicity rule. llvmkit required each definition to
/// equal the running frontier and rejected `%5` as the first one.
///
/// No upstream `.ll` isolates this; the rule is the absence of any check in
/// `LLParser::parseStructDefinition`'s numbered path.
#[test]
fn a_numbered_type_may_skip_slots() {
    let text = parse_render("numbered_type_skip", b"%5 = type { i32 }\n");
    assert!(text.contains("type { i32 }"), "{text}");
}

/// `%t = type opaque` is a definition even though it leaves the body unset,
/// so a later `%t = type {i32}` is a redefinition. Mirrors the
/// `Entry.first && !Entry.second.isValid()` guard at the top of
/// `LLParser::parseStructDefinition`, whose wording this pins.
#[test]
fn redefining_a_type_after_opaque_is_rejected() {
    assert_eq!(
        parse_err(b"%t = type opaque\n%t = type { i32 }\n").to_string(),
        "redefinition of type"
    );
}

/// The same guard for two bodied definitions.
#[test]
fn redefining_a_bodied_type_is_rejected() {
    assert_eq!(
        parse_err(b"%t = type { i32 }\n%t = type { i64 }\n").to_string(),
        "redefinition of type"
    );
}

/// A `type` directive whose right-hand side is not a struct is a plain alias,
/// accepted "for compatibility with old files" — and, because there is no
/// identified struct to fill in later, it may not have been forward
/// referenced. Mirrors the `if (Entry.first) return error(...)` arm of
/// `LLParser::parseStructDefinition`.
///
/// The forward reference is made from a *struct body*, not from an argument
/// list: `parseType`'s `%t` arm mints an **opaque** `StructType::create`, and
/// `Type::isFirstClassType` (`lib/IR/Type.cpp`, whose `StructTyID` arm asks
/// `isOpaque`) is therefore false for it — so `parseArgumentList`'s
/// `isValidArgumentType` would reject `declare void @f(%t)` first, and this
/// rule would never be reached. `StructType::isValidElementType` has no such
/// clause, so a struct body carries the reference to end of module.
#[test]
fn a_forward_referenced_alias_is_rejected() {
    assert_eq!(
        parse_err(b"%s = type { %t }\n%t = type i32\n").to_string(),
        "forward references to non-struct type"
    );
}

/// `LLParser::parseStructDefinition` creates the struct into `Entry.first`
/// before `parseStructBody` runs, so a body that names its own definition
/// reaches the struct being defined, and `StructType::setBodyOrError` refuses
/// it. The message goes to `tokError`: it is anchored at the token after the
/// definition, the `@g`, and not at the definition. llvmkit created the struct
/// after the body, so `%0 = type { %0 }` made two structs and was accepted.
///
/// llvmkit-specific (rule anchor): no upstream fixture has a numbered type name
/// itself in its body —
/// `rg -n "%[0-9]+ = type \{[^}]*%[0-9]" llvm/test/Assembler llvm/test/Verifier`
/// finds only `unnamed.ll`, whose bodies name other types.
#[test]
fn a_struct_containing_itself_is_recursive_at_the_next_token() {
    for (source, message) in [
        (
            "%0 = type { %0 }\n@g = global i32 0\n",
            "identified structure type '' is recursive",
        ),
        (
            "%t = type { %t }\n@g = global i32 0\n",
            "identified structure type 't' is recursive",
        ),
        (
            "%0 = type <{ %0 }>\n@g = global i32 0\n",
            "identified structure type '' is recursive",
        ),
    ] {
        assert_eq!(rejection_at(source), (message.to_owned(), (2, 1)));
    }
}

/// `%0 = type { %0* }` is legal: `%0*` lowers to `ptr`. It is one struct, because
/// the reference in the body meets the entry the definition made, so the module
/// prints `%0`. llvmkit made a stray struct for the reference, took `%0` for it
/// because it prints every identified struct, and printed the real type as `%1`.
/// Same anchor as `a_struct_containing_itself_is_recursive_at_the_next_token`.
#[test]
fn a_struct_holding_a_pointer_to_itself_is_one_struct() {
    assert_eq!(
        parse_render(
            "self_pointer",
            b"%0 = type { %0* }\n@g = global %0 zeroinitializer\n",
        ),
        "; ModuleID = 'self_pointer'\n\n%0 = type { ptr }\n\n@g = global %0 zeroinitializer\n"
    );
}

/// Each syntax error of `LLParser::parseStructBody` and the `>` that follows
/// it, at the token it is raised on. The closing `}` is one message for all
/// three callers: `parseStructDefinition` and both arms of `parseType` share
/// the routine, where llvmkit worded it twice.
///
/// llvmkit-specific (rule anchor): no upstream fixture pins these —
/// `rg -n "at end of struct|in packed struct|at end of packed struct" llvm/test/Assembler llvm/test/Verifier`
/// prints nothing against the vendored `llvmorg-22.1.4` tree.
#[test]
fn a_struct_body_reports_upstream_syntax_errors() {
    for (source, message, position) in [
        (
            "%t = type { i32\n@g = global i32 0\n",
            "expected '}' at end of struct",
            (2, 1),
        ),
        (
            "%t = type <{ i32\n@g = global i32 0\n",
            "expected '}' at end of struct",
            (2, 1),
        ),
        (
            "%t = type <{ i32 }\n@g = global i32 0\n",
            "expected '>' in packed struct",
            (2, 1),
        ),
        (
            "@g = global { i32 zeroinitializer\n",
            "expected '}' at end of struct",
            (1, 19),
        ),
        (
            "@g = global <{ i32 zeroinitializer\n",
            "expected '}' at end of struct",
            (1, 20),
        ),
        (
            "@g = global <{ i32 } zeroinitializer\n",
            "expected '>' at end of packed struct",
            (1, 22),
        ),
    ] {
        assert_eq!(
            rejection_at(source),
            (message.to_owned(), position),
            "{source}"
        );
    }
}

/// The tail `LLParser::parseNamedType` and `parseUnnamedType` share: a
/// non-struct right-hand side that named itself finds its entry already filled
/// by the forward reference, and is refused at the definition. llvmkit had no
/// such check and overwrote the entry.
///
/// llvmkit-specific (rule anchor): no upstream fixture pins it —
/// `rg -n "may not be recursive" llvm/test/Assembler llvm/test/Verifier` prints
/// nothing against the vendored `llvmorg-22.1.4` tree.
#[test]
fn a_non_struct_type_may_not_name_itself() {
    for source in ["%t = type [2 x %t]\n", "%0 = type [2 x %0]\n"] {
        assert_eq!(
            rejection_at(source),
            ("non-struct types may not be recursive".to_owned(), (1, 1)),
            "{source}"
        );
    }
}

/// The same tail tests `!isa<StructType>(Result)`, so an alias to a struct
/// records nothing: the entry stays empty, and `%a` is undefined when it is used.
/// Nor does `%0 = type %0` define `%0`: the reference it makes is the only entry.
/// llvmkit recorded both as defined.
///
/// llvmkit-specific (rule anchor): no upstream fixture aliases a struct —
/// `rg -n "^%[A-Za-z0-9_.]+ = type %" llvm/test/Assembler llvm/test/Verifier`
/// prints nothing against the vendored `llvmorg-22.1.4` tree.
#[test]
fn an_alias_to_a_struct_defines_nothing() {
    assert_eq!(
        rejection_at("%a = type %b\n%b = type { i32 }\n%c = type { %a }\n"),
        ("use of undefined type named 'a'".to_owned(), (3, 13))
    );
    assert_eq!(
        rejection_at("%0 = type %0\n"),
        ("use of undefined type '%0'".to_owned(), (1, 11))
    );
}

/// `StructType::create(Context, Name)` makes a new struct and `setName` keeps it
/// unique, so a definition whose name is taken in the module gets `.0` rather
/// than meeting the struct that holds the name. `LLParser` reaches this through
/// `parseAssemblyInto` on a module that already has types. llvmkit took the
/// existing struct, and failed on its body.
///
/// llvmkit-specific (rule anchor): upstream's fixtures parse each into a new
/// `LLVMContext`, so none of them meets a taken name.
#[test]
fn a_definition_takes_a_new_name_beside_a_struct_of_the_module() {
    let mut module = Module::dynamic("taken_name").expect("create test module");
    Parser::new(b"%t = type { i32 }\n", module.layout_token())
        .expect("parse constructor")
        .parse_module()
        .expect("first parse");
    Parser::new(b"%t = type { i64 }\n", module.layout_token())
        .expect("parse constructor")
        .parse_module()
        .expect("second parse");
    let text = format!("{module}");
    assert!(text.contains("%t = type { i32 }"), "{text}");
    assert!(text.contains("%t.0 = type { i64 }"), "{text}");
}

/// The same alias without a prior reference is legal, and the alias resolves
/// to the aliased type rather than to a struct.
#[test]
fn a_type_alias_resolves_to_the_aliased_type() {
    let text = parse_render(
        "type_alias",
        b"%t = type i32\n@g = global %t zeroinitializer\n",
    );
    assert!(text.contains("@g = global i32 0"), "{text}");
}

/// A numbered type referenced but never defined. Mirrors the `NumberedTypes`
/// loop in `LLParser::validateEndOfModule`; llvmkit used to leave the
/// reference as a silently opaque struct, with a comment asserting that
/// upstream does not diagnose this.
///
/// Referenced from a struct body for the reason spelled out on
/// [`a_forward_referenced_alias_is_rejected`]: an argument list rejects an
/// opaque struct before end of module is ever reached.
#[test]
fn an_undefined_numbered_type_is_rejected() {
    assert_eq!(
        parse_err(b"%s = type { %3 }\n").to_string(),
        "use of undefined type '%3'"
    );
}

/// The named twin, whose noun differs: upstream says `type named 'x'` where
/// the numbered form says `type '%N'`.
#[test]
fn an_undefined_named_type_is_rejected() {
    assert_eq!(
        parse_err(b"%s = type { %t }\n").to_string(),
        "use of undefined type named 't'"
    );
}

/// A forward-referenced numbered type resolves to the *same* type its later
/// definition fills in — the property an anonymous identified struct exists
/// for. A literal struct could not do this: the forward reference and the
/// definition would be two different types.
#[test]
fn a_forward_referenced_numbered_type_resolves_to_its_definition() {
    let text = parse_render(
        "numbered_type_forward",
        b"@g = global ptr null\n%0 = type { i32 }\n@h = global %0 zeroinitializer\n",
    );
    assert!(text.contains("%0 = type { i32 }"), "{text}");
    assert!(text.contains("@h = global %0 zeroinitializer"), "{text}");
}

// ── Element / shape validity (`Type.cpp`'s isValidElementType family) ──────

/// `zero element vector is illegal` and `size too large for vector` — the two
/// shape checks in `LLParser::parseArrayVectorType`. Upstream reads the count
/// as an `APSInt` and range-checks it *after*, which is why an over-large
/// count is this message rather than a parse failure.
#[test]
fn vector_shape_is_checked() {
    assert_eq!(
        parse_err(b"declare void @f(<0 x i32>)\n").to_string(),
        "zero element vector is illegal"
    );
    assert_eq!(
        parse_err(b"declare void @f(<4294967296 x i32>)\n").to_string(),
        "size too large for vector"
    );
}

/// `VectorType::isValidElementType` is the one *allow*-list in the family:
/// integers, floats, pointers, and target extension types that declare
/// `CanBeVectorElement`. A struct element is not in it.
#[test]
fn invalid_vector_element_type_is_rejected() {
    assert_eq!(
        parse_err(b"declare void @f(<2 x {i32}>)\n").to_string(),
        "invalid vector element type"
    );
}

/// `ArrayType::isValidElementType` is a deny-list, and denies `x86_amx` where
/// the struct predicate does not.
#[test]
fn invalid_array_element_type_is_rejected() {
    assert_eq!(
        parse_err(b"declare void @f([2 x label])\n").to_string(),
        "invalid array element type"
    );
    assert_eq!(
        parse_err(b"declare void @f([2 x x86_amx])\n").to_string(),
        "invalid array element type"
    );
}

/// `StructType::isValidElementType`, checked per element against that
/// element's own location (`LLParser::parseStructBody`). `x86_amx` is legal
/// here — the difference from the array predicate is deliberate upstream.
#[test]
fn invalid_struct_element_type_is_rejected() {
    assert_eq!(
        parse_err(b"declare void @f({i32, label})\n").to_string(),
        "invalid element type for struct"
    );
    let text = parse_render("struct_amx_element", b"declare void @f({i32, x86_amx})\n");
    assert!(text.contains("x86_amx"), "{text}");
}

/// `ptr*` is rejected where a pointee-typed pointer would have been read.
/// Mirrors the check `LLParser::parseType` makes immediately after building
/// the opaque pointer, before its suffix loop runs.
#[test]
fn ptr_star_is_rejected() {
    assert_eq!(
        parse_err(b"declare void @f(ptr*)\n").to_string(),
        "ptr* is invalid - use ptr instead"
    );
}

/// `FunctionType::isValidReturnType` via `LLParser::parseFunctionType`.
///
/// Written as a type alias rather than `label ()*`: the legacy typed-pointer
/// spelling goes through llvmkit's lookahead, which skips the pointee
/// syntactically and never builds the function type at all.
#[test]
fn invalid_function_return_type_is_rejected() {
    assert_eq!(
        parse_err(b"%t = type label ()\n").to_string(),
        "invalid function return type"
    );
}

/// `FunctionType::isValidArgumentType` via `LLParser::parseArgumentList` —
/// first-class and not `label`.
#[test]
fn invalid_function_argument_type_is_rejected() {
    assert_eq!(
        parse_err(b"%t = type void (label)\n").to_string(),
        "invalid type for function argument"
    );
}

/// Upstream shares `parseArgumentList` between a function *type* and a
/// function *header*, so a name and attributes parse in type position and are
/// rejected afterwards — which is the only reason these two messages exist.
/// llvmkit read bare types there, so both were unreachable behind a generic
/// `expected ')'`.
#[test]
fn a_name_or_attribute_in_a_function_type_is_rejected() {
    assert_eq!(
        parse_err(b"%t = type void (i32 %x)\n").to_string(),
        "argument name invalid in function type"
    );
    assert_eq!(
        parse_err(b"%t = type void (i32 nocapture)\n").to_string(),
        "argument attributes invalid in function type"
    );
}

// ── Legacy typed-pointer suffixes (`LLParser::parseType`'s suffix loop) ────

/// The three pointee rejections. All were unreachable: llvmkit's lookahead
/// skipped the pointee type syntactically and lowered straight to opaque
/// `ptr`, so there was never a pointee to ask about.
#[test]
fn invalid_pointee_types_are_rejected() {
    assert_eq!(
        parse_err(b"declare void @f(label*)\n").to_string(),
        "basic block pointers are invalid"
    );
    assert_eq!(
        parse_err(b"declare void @f(void*)\n").to_string(),
        "pointers to void are invalid - use i8* instead"
    );
    assert_eq!(
        parse_err(b"declare void @f(metadata*)\n").to_string(),
        "pointer to this type is invalid"
    );
}

/// The `addrspace` arm words the `void` rejection with a semicolon where the
/// `*` arm uses a dash. That is upstream's own inconsistency, and diagnostic
/// text is contractual, so it is reproduced rather than smoothed.
#[test]
fn the_addrspace_arm_words_the_void_rejection_differently() {
    assert_eq!(
        parse_err(b"declare void @f(void addrspace(1)*)\n").to_string(),
        "pointers to void are invalid; use i8* instead"
    );
    assert_eq!(
        parse_err(b"declare void @f(label addrspace(1)*)\n").to_string(),
        "basic block pointers are invalid"
    );
}

/// A legacy typed pointer still lowers to an opaque pointer once its pointee
/// has been checked — the pointee type is parsed, not represented.
#[test]
fn a_valid_typed_pointer_lowers_to_an_opaque_pointer() {
    let text = parse_render(
        "typed_pointer_lowering",
        b"declare void @f(i32*, i8 addrspace(3)*)\n",
    );
    assert!(
        text.contains("declare void @f(ptr %0, ptr addrspace(3) %1)"),
        "{text}"
    );
}

/// Now that the atom is parsed for real, `%t*` looks `%t` up — so an
/// undefined one is caught by `validateEndOfModule` rather than silently
/// lowered away.
#[test]
fn a_pointer_to_an_undefined_named_type_is_rejected() {
    assert_eq!(
        parse_err(b"declare void @f(%t*)\n").to_string(),
        "use of undefined type named 't'"
    );
}

// ── Target extension types (`LLParser::parseTargetExtType`) ───────────────

/// Type parameters must precede integer ones; once an integer has been seen,
/// anything else is `expected uint32 param`. llvmkit reported a generic
/// `expected target extension type` here.
#[test]
fn a_type_param_after_an_int_param_is_rejected() {
    assert_eq!(
        parse_err(b"declare void @f(target(\"spirv.Type\", 1, i32))\n").to_string(),
        "expected uint32 param"
    );
}

/// `TargetExtType::checkParams` (`llvm/lib/IR/Type.cpp`) — the three named
/// types that constrain their own arity. Upstream reaches these through
/// `getOrError`; llvmkit runs the same check from the parser, the only place
/// a malformed one can be written.
#[test]
fn target_extension_type_arity_is_checked() {
    assert_eq!(
        parse_err(b"declare void @f(target(\"aarch64.svcount\", i32))\n").to_string(),
        "target extension type aarch64.svcount should have no parameters"
    );
    assert_eq!(
        parse_err(b"declare void @f(target(\"riscv.vector.tuple\", i32))\n").to_string(),
        "target extension type riscv.vector.tuple should have one type parameter and one integer parameter"
    );
    assert_eq!(
        parse_err(b"declare void @f(target(\"amdgcn.named.barrier\"))\n").to_string(),
        "target extension type amdgcn.named.barrier should have no type parameters and one integer parameter"
    );
}

/// A target extension type may be parameterised by `void`
/// (`parseType(TypeParam, /*AllowVoid=*/true)`), which llvmkit rejected.
#[test]
fn a_target_extension_type_may_take_a_void_parameter() {
    let text = parse_render(
        "target_ext_void_param",
        b"declare void @f(target(\"t\", void))\n",
    );
    assert!(text.contains("target(\"t\", void)"), "{text}");
}

// ── Symbolic address spaces (`LLParser::parseOptionalAddrSpace`) ──────────

/// `addrspace("A"|"G"|"P")` resolve through the module's data layout —
/// alloca, default-globals and program address spaces respectively. Mirrors
/// the `ParseAddrspaceValue` lambda in `LLParser::parseOptionalAddrSpace`.
#[test]
fn symbolic_address_spaces_resolve_through_the_data_layout() {
    let text = parse_render(
        "symbolic_addrspace",
        b"target datalayout = \"A5-G2-P3\"\n@g = external global i32, align 4\ndeclare void @f(ptr addrspace(\"A\"), ptr addrspace(\"G\"), ptr addrspace(\"P\"))\n",
    );
    assert!(
        text.contains("ptr addrspace(5)") && text.contains("ptr addrspace(2)"),
        "{text}"
    );
    assert!(text.contains("ptr addrspace(3)"), "{text}");
}

/// `test/Assembler/symbolic-addrspace.ll` `split-file` part `valid.ll`, whose
/// `RUN` line is `llvm-as < %t/valid.ll | llvm-dis | FileCheck %s`. The `A` /
/// `G` / `P` arms of `LLParser::parseOptionalAddrSpace`'s `ParseAddrspaceValue`
/// lambda, reached from a global, an `alloca`, a function header and — the
/// part llvmkit could not parse until now — a `call`'s
/// `parseOptionalProgramAddrSpace`. Upstream's own note applies: these do not
/// round-trip as symbols, the parser folds them to numbers.
///
/// Every directive in this part's `CHECK` block is a plain `CHECK:` — upstream
/// writes no `-NEXT` here — so all five are [`Check::Line`].
#[test]
fn symbolic_a_g_p_address_spaces_resolve_including_on_a_call() {
    const FIXTURE: &[u8] =
        include_bytes!("fixtures/upstream/Assembler/symbolic-addrspace/valid.ll");

    let text = parse_render("symbolic_a_g_p_address_spaces", FIXTURE);
    check_directives(
        &text,
        &[
            Check::Line("target datalayout = \"A1-G2-P3\""),
            Check::Line("@str = private addrspace(2) constant [4 x i8] c\"str\\00\""),
            Check::Line("%alloca = alloca i32, align 4, addrspace(1)"),
            Check::Line("define void @bar() addrspace(3) {"),
            Check::Line("call addrspace(3) void @foo()"),
        ],
    );
}

/// `test/Assembler/symbolic-addrspace-datalayout.ll` `split-file` part
/// `sym-to-num.ll`, whose `RUN` line is
/// `llvm-as | llvm-dis --print-addrspace-name=false`, i.e.
/// `PrintAddrspaceName`'s own `cl::init(false)` default. The rule is the fourth
/// arm of `LLParser::parseOptionalAddrSpace`'s `ParseAddrspaceValue` lambda,
/// `M->getDataLayout().getNamedAddressSpace(AddrSpaceStr)`, which resolves a
/// name the datalayout gave an address space (`p2(global):32:8` makes
/// `addrspace("global")` mean 2).
///
/// Its `CHECK` block is plain `CHECK:` throughout, like `valid.ll`'s.
#[test]
fn datalayout_named_address_spaces_resolve_to_their_numbers() {
    const FIXTURE: &[u8] =
        include_bytes!("fixtures/upstream/Assembler/symbolic-addrspace-datalayout/sym-to-num.ll");

    let text = parse_render("datalayout_named_address_spaces", FIXTURE);
    check_directives(
        &text,
        &[
            Check::Line("target datalayout = \"P11-p2(global):32:8-p8(stack):8:8-p11(code):8:8\""),
            Check::Line("@str = private addrspace(2) constant [4 x i8] c\"str\\00\""),
            Check::Line("%alloca = alloca i32, align 4, addrspace(8)"),
            Check::Line("define void @bar() addrspace(11)"),
            Check::Line("call addrspace(11) void @foo()"),
        ],
    );
}

/// An unknown symbolic spelling is `invalid symbolic addrspace 'X'`.
#[test]
fn an_unknown_symbolic_address_space_is_rejected() {
    assert_eq!(
        parse_err(b"declare void @f(ptr addrspace(\"Q\"))\n").to_string(),
        "invalid symbolic addrspace 'Q'"
    );
}

/// Anything that is neither a number nor a string is
/// `expected integer or string constant`.
#[test]
fn a_non_constant_address_space_is_rejected() {
    assert_eq!(
        parse_err(b"declare void @f(ptr addrspace(i32))\n").to_string(),
        "expected integer or string constant"
    );
}

/// `isUInt<24>` — upstream range-checks the parsed value, so the diagnostic
/// is about the number rather than the token.
#[test]
fn an_address_space_wider_than_24_bits_is_rejected() {
    assert_eq!(
        parse_err(b"declare void @f(ptr addrspace(16777216))\n").to_string(),
        "invalid address space, must be a 24-bit integer"
    );
}

// ── Constant type agreement (`LLParser::convertValIDToValue`) ─────────────

/// The `ValID::t_Constant` arm of `LLParser::convertValIDToValue`: a parsed
/// constant carries its own type, and nothing before this point checks it
/// against the type the context asked for.
///
/// Ports the negative half of `test/Bitcode/blockaddress-addrspace.ll`
/// (`return-self-bad.ll`), whose CHECK line pins this message. The function
/// is `addrspace(1)`, so its `blockaddress` is `ptr addrspace(1)` while the
/// `ret` wants `ptr addrspace(2)` — the address space is what disagrees,
/// which is why the fixture exists.
#[test]
fn a_constant_of_the_wrong_type_is_rejected() {
    let mut module = Module::dynamic("constant_type_mismatch").expect("create test module");
    let err = Parser::new(
        include_bytes!("fixtures/upstream/Bitcode/blockaddress-addrspace/return_self_bad.ll"),
        module.layout_token(),
    )
    .expect("parse constructor")
    .parse_module()
    .expect_err("the fixture is a negative test");
    assert_eq!(
        err.to_string(),
        "constant expression type mismatch: got type 'ptr addrspace(1)' but expected 'ptr addrspace(2)'"
    );
}

/// Ports `test/Assembler/invalid_cast4.ll`, whose CHECK pins
/// `CastInst::castIsValid` reached from a *constant expression*:
/// `inttoptr (i64 0 to i64)` names a destination that is not a pointer.
///
/// llvmkit asked a different question here — whether the destination matched
/// the initializer's type — which upstream does not ask at all. That
/// agreement is `convertValIDToValue`'s job (W4 part 1).
#[test]
fn an_invalid_constexpr_cast_opcode_is_rejected() {
    let mut module = Module::dynamic("invalid_cast4").expect("create test module");
    let err = Parser::new(
        include_bytes!("fixtures/upstream/Assembler/invalid-cast/invalid_cast4.ll"),
        module.layout_token(),
    )
    .expect("parse constructor")
    .parse_module()
    .expect_err("the fixture is a negative test");
    assert_eq!(
        err.to_string(),
        "invalid cast opcode for cast from 'i64' to 'i64'"
    );
}

/// Ports the `dst_not_addr_size.ll` part of
/// `test/Assembler/ptrtoaddr-invalid.ll`: a `ptrtoaddr` to an integer narrower
/// than the address parses — `LLParser::parseCast` asks
/// `CastInst::castIsValid`, whose `PtrToAddr` arm checks only pointer to
/// integer and the element counts — and fails verification with
/// `Verifier::visitPtrToAddrInst`'s `PtrToAddr result must be address width`.
/// The container's other eight parts are parse errors and run as corpus rows.
///
/// Upstream reports the message twice, once per function; llvmkit's verifier
/// stops at its first failure (`docs/divergences.md`, entry 142), so it is
/// asserted once.
#[test]
fn a_ptrtoaddr_to_a_narrower_integer_parses_and_fails_verification() {
    let container =
        include_str!("fixtures/upstream/Assembler/split-file-containers/ptrtoaddr-invalid.ll");
    let (_, part) = container
        .split_once(";--- dst_not_addr_size.ll")
        .expect("the container holds the part");
    let module = llvmkit_asmparser::parse_dynamic(part)
        .expect("castIsValid accepts a ptrtoaddr to any integer width");
    let err = module
        .verify_borrowed()
        .expect_err("Verifier::visitPtrToAddrInst refuses a result narrower than the address");
    assert!(
        err.to_string()
            .contains("PtrToAddr result must be address width"),
        "{err}"
    );
}

/// A constant-expression cast between a fixed and a scalable vector of the
/// same minimum lane count is refused with `LLParser`'s `invalid cast opcode`
/// diagnostic: `CastInst::castIsValid` compares `ElementCount`s, whose
/// equality includes scalability.
///
/// llvmkit-specific regression (D10, D11): llvmkit's `cast_is_valid` compared
/// the minimum counts alone, so this cast passed the parser's check and was
/// refused later, by the constant-expression builder, with llvmkit's own
/// message. No upstream fixture has a scalable constant-expression cast:
/// `rg -n --no-ignore "(addrspacecast|bitcast|ptrtoint|inttoptr|trunc) \(<vscale x" llvm/test/Assembler llvm/test/Verifier`
/// finds nothing in the vendored `llvmorg-22.1.4` tree.
#[test]
fn a_constexpr_cast_between_fixed_and_scalable_vectors_is_rejected() {
    let mut module = Module::dynamic("fixed-scalable-cast").expect("create test module");
    let err = Parser::new(
        b"@g = global <4 x ptr> addrspacecast (<vscale x 4 x ptr addrspace(1)> zeroinitializer to <4 x ptr>)\n"
            .as_slice(),
        module.layout_token(),
    )
    .expect("parse constructor")
    .parse_module()
    .expect_err("a fixed and a scalable vector are different shapes");
    assert_eq!(
        err.to_string(),
        "invalid cast opcode for cast from '<vscale x 4 x ptr addrspace(1)>' to '<4 x ptr>'"
    );
}

// ── convertValIDToValue message family ────────────────────────────────────

/// The guard at the very top of `LLParser::convertValIDToValue`, before any
/// `ValID` arm runs: a function *type* in value position is always this
/// error, whatever the value turns out to be.
#[test]
fn a_function_typed_value_is_rejected() {
    assert_eq!(
        parse_err(b"@g = global void () zeroinitializer\n").to_string(),
        "functions are not values, refer to them as pointers"
    );
}

/// `integer constant must have integer type` and `floating point constant
/// invalid for type` — the `t_APSInt` and `t_APFloat` arms. llvmkit worded
/// both as `expected <production>`.
#[test]
fn a_constant_of_the_wrong_literal_kind_is_rejected() {
    assert_eq!(
        parse_err(b"@g = global float 3\n").to_string(),
        "integer constant must have integer type"
    );
    assert_eq!(
        parse_err(b"@g = global i32 3.0\n").to_string(),
        "floating point constant invalid for type"
    );
}

/// `null must be a pointer type` — the `t_Null` arm.
#[test]
fn null_at_a_non_pointer_type_is_rejected() {
    assert_eq!(
        parse_err(b"@g = global i32 null\n").to_string(),
        "null must be a pointer type"
    );
}

/// The `t_Undef` / `t_Poison` / `t_Zero` arms share a first-class guard that
/// llvmkit had no equivalent of. An *opaque* identified struct is the
/// reachable half — a struct with no body, so `isFirstClassType` is false.
/// (The `label` half needs a value position at label type, which the grammar
/// does not offer; upstream carries a `FIXME` about `label` being
/// first-class at all.)
#[test]
fn undef_like_constants_reject_a_non_first_class_type() {
    assert_eq!(
        parse_err(b"%t = type opaque\n@g = global %t undef\n").to_string(),
        "invalid type for undef constant"
    );
    assert_eq!(
        parse_err(b"%t = type opaque\n@g = global %t poison\n").to_string(),
        "invalid type for poison constant"
    );
}

// ── Aggregate initializers (`LLParser::parseValID`'s aggregate arms) ──────

/// `constant vector must not be empty`, at `ID.Loc`, the `<`, and the
/// element-type allow-list the vector arm applies to element 0. llvmkit
/// accepted `<>` outright, then anchored the refusal at the token after `>`.
#[test]
fn vector_constant_shape_is_checked() {
    assert_eq!(
        rejection_at("@g = global <2 x i32> <>\n"),
        ("constant vector must not be empty".to_owned(), (1, 23))
    );
}

/// `vector element #N is not of type 'T'` and `array element #N ...` — the
/// two agreement loops, which report against the *first* element's location
/// and number the offender. Note upstream's unbalanced quote in the message;
/// diagnostic text is contractual, so it is reproduced.
#[test]
fn aggregate_element_type_disagreement_is_numbered() {
    assert_eq!(
        parse_err(b"@g = global <2 x i32> <i32 1, i64 2>\n").to_string(),
        "vector element #1 is not of type 'i32"
    );
    assert_eq!(
        parse_err(b"@g = global [2 x i32] [i32 1, i64 2]\n").to_string(),
        "array element #1 is not of type 'i32"
    );
}

/// `invalid empty array initializer` — `[]` is upstream's `t_EmptyArray`,
/// legal only at a zero-length array type. With no elements there is nothing
/// to derive an element type from, which is why upstream defers it to
/// `convertValIDToValue`.
#[test]
fn an_empty_array_initializer_needs_a_zero_length_array() {
    assert_eq!(
        parse_err(b"@g = global [2 x i32] []\n").to_string(),
        "invalid empty array initializer"
    );
    // Not an array at all: same message, reached by the other half of
    // upstream's `!Ty->isArrayTy() || getNumElements() != 0`.
    assert_eq!(
        parse_err(b"@g = global i32 []\n").to_string(),
        "invalid empty array initializer"
    );
    // What the arm materialises is **poison**, not a zero-length array
    // constant: the element type is still unknown.
    let text = parse_render("empty_array_ok", b"@g = global [0 x i32] []\n");
    assert!(text.contains("@g = global [0 x i32] poison"), "{text}");
}

/// `convertValIDToValue`'s shared `t_ConstantStruct` / `t_PackedConstantStruct`
/// arm, in upstream's order: element count, packedness, per-element type — and
/// the bare `constant expression type mismatch` when the demanded type is not
/// a struct at all. Upstream words that last one *without* the got/expected
/// suffix its other mismatches carry.
///
/// The packedness and non-struct checks became reachable only when the arm
/// stopped being selected from the demanded type: llvmkit used to take the
/// struct branch *because* the type was a struct, so an initializer whose
/// packedness disagreed, or one at a non-struct type, never arrived here.
#[test]
fn struct_initializer_shape_is_checked() {
    assert_eq!(
        parse_err(b"@g = global {i32, i32} {i32 1}\n").to_string(),
        "initializer with struct type has wrong # elements"
    );
    assert_eq!(
        parse_err(b"@g = global { i32 } <{ i32 7 }>\n").to_string(),
        "packed'ness of initializer and type don't match"
    );
    assert_eq!(
        parse_err(b"@g = global <{ i32 }> { i32 7 }\n").to_string(),
        "packed'ness of initializer and type don't match"
    );
    assert_eq!(
        parse_err(b"@g = global {i32, i32} {i32 1, i64 2}\n").to_string(),
        "element 1 of struct initializer doesn't match struct element type"
    );
    assert_eq!(
        parse_err(b"@g = global i32 { i32 7 }\n").to_string(),
        "constant expression type mismatch"
    );
}
