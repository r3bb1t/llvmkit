//! Module-level parser integration tests.
//!
//! Mirrors the constructive subset of upstream
//! `unittests/AsmParser/AsmParserTest.cpp` and `test/Assembler/*.ll`
//! fixtures that Session 2 of the parser-first roadmap is responsible
//! for. Each `#[test]` cites the upstream anchor it ports.

use llvmkit_asmparser::ll_parser::Parser;
use llvmkit_ir::{AnyTypeEnum, Module, ModuleBrand, module_new};

pub mod support;

use support::{rejection_at, reported_line_and_column};

fn parse_into<B: ModuleBrand>(src: &str, m: &mut Module<B>) {
    Parser::new(src.as_bytes(), m.layout_token())
        .expect("lexer primes")
        .parse_module()
        .expect("parser succeeds");
}

/// Ports the `@g5`–`@g14` half of `test/Assembler/globalvariable-attributes.ll`
/// verbatim, asserting each of its CHECK lines.
///
/// `@g9` is the one that earns its place: it writes three sanitizer keywords
/// and pins that they print in `printGlobal`'s fixed order — address,
/// hwaddress, memtag, dyninit — and that the whole group comes *before*
/// `align`. `parseSanitizer` merges into whatever the global already carries,
/// so the keywords accumulate rather than replacing each other.
///
/// `@g1`–`@g4` are not ported: they need the trailing global attribute list
/// and the attribute-group printer, which are W7 work and recorded in
/// `docs/future-work.md`.
#[test]
fn global_sanitizer_and_code_model_round_trip() {
    for (source, expected) in [
        (
            "@g5 = global i32 2, no_sanitize_address, align 4\n",
            "@g5 = global i32 2, no_sanitize_address, align 4",
        ),
        (
            "@g6 = global i32 2, no_sanitize_hwaddress, align 4\n",
            "@g6 = global i32 2, no_sanitize_hwaddress, align 4",
        ),
        (
            "@g7 = global i32 2, sanitize_address_dyninit, align 4\n",
            "@g7 = global i32 2, sanitize_address_dyninit, align 4",
        ),
        (
            "@g8 = global i32 2, sanitize_memtag, align 4\n",
            "@g8 = global i32 2, sanitize_memtag, align 4",
        ),
        (
            "@g9 = global i32 2, no_sanitize_address, no_sanitize_hwaddress, sanitize_memtag, align 4\n",
            "@g9 = global i32 2, no_sanitize_address, no_sanitize_hwaddress, sanitize_memtag, align 4",
        ),
        (
            "@g10 = global i32 2, code_model \"tiny\"\n",
            "@g10 = global i32 2, code_model \"tiny\"",
        ),
        (
            "@g11 = global i32 2, code_model \"small\"\n",
            "@g11 = global i32 2, code_model \"small\"",
        ),
        (
            "@g12 = global i32 2, code_model \"kernel\"\n",
            "@g12 = global i32 2, code_model \"kernel\"",
        ),
        (
            "@g13 = global i32 2, code_model \"medium\"\n",
            "@g13 = global i32 2, code_model \"medium\"",
        ),
        (
            "@g14 = global i32 2, code_model \"large\"\n",
            "@g14 = global i32 2, code_model \"large\"",
        ),
    ] {
        let mut m = llvmkit_ir::Module::dynamic("global_properties").expect("create test module");
        parse_into(source, &mut m);
        let printed = format!("{m}");
        assert!(printed.contains(expected), "{source}printed:\n{printed}");

        // Same module name, so the `ModuleID` header matches and the
        // comparison is about the global itself.
        let mut round_tripped =
            llvmkit_ir::Module::dynamic("global_properties").expect("create test module");
        parse_into(printed.as_str(), &mut round_tripped);
        assert_eq!(format!("{round_tripped}"), printed);
    }
}

/// `parseOptionalCodeModel` binds its message to a local and uses it for both
/// failures, so an unrecognised model and a non-string token report the same
/// thing. Anchored on the symbol; no upstream `.ll` exercises the failure.
#[test]
fn a_bad_code_model_reports_upstream_text() {
    for source in [
        "@g = global i32 2, code_model \"huge\"\n",
        "@g = global i32 2, code_model 4\n",
    ] {
        let mut m = llvmkit_ir::Module::dynamic("bad_code_model").expect("create test module");
        let err = Parser::new(source.as_bytes(), m.layout_token())
            .expect("lexer primes")
            .parse_module()
            .expect_err("bad code model is rejected")
            .to_string();
        assert_eq!(err, "expected global code model string", "{source}");
    }
}

/// Ports the whole twelve-fixture family
/// `test/Assembler/{internal,private}-{hidden,protected}-{alias,function,variable}.ll`
/// verbatim, each asserting its CHECK line.
///
/// The family exists because upstream asks the same pair —
/// `isValidVisibilityForLinkage` and `isValidDLLStorageClassForLinkage` — at
/// three separate call sites, and the fixtures cover all three. llvmkit had
/// the checks on the *alias* path only, so `@var = internal hidden global i32 0`
/// and `define internal hidden void @f()` were both accepted. The predicate is
/// now one function the three sites share, which is why porting eight of the
/// twelve and leaving four would have been the wrong split.
#[test]
fn local_linkage_constrains_visibility_everywhere() {
    fn parse_err(src: &str) -> String {
        let mut m = llvmkit_ir::Module::dynamic("local_linkage").expect("create test module");
        Parser::new(src.as_bytes(), m.layout_token())
            .expect("lexer primes")
            .parse_module()
            .expect_err("local linkage with non-default visibility is rejected")
            .to_string()
    }

    for linkage in ["internal", "private"] {
        for visibility in ["hidden", "protected"] {
            // ...-variable.ll
            assert_eq!(
                parse_err(&format!("@var = {linkage} {visibility} global i32 0\n")),
                "symbol with local linkage must have default visibility",
                "{linkage} {visibility} variable"
            );
            // ...-alias.ll
            assert_eq!(
                parse_err(&format!(
                    "@global = global i32 0\n@alias = {linkage} {visibility} alias i32, ptr @global\n"
                )),
                "symbol with local linkage must have default visibility",
                "{linkage} {visibility} alias"
            );
            // ...-function.ll
            assert_eq!(
                parse_err(&format!(
                    "define {linkage} {visibility} void @function() {{\nentry:\n  ret void\n}}\n"
                )),
                "symbol with local linkage must have default visibility",
                "{linkage} {visibility} function"
            );
        }
    }
}

/// The DLL-storage-class half of the same pair, which upstream has no fixture
/// for — `isValidDLLStorageClassForLinkage` is checked immediately after the
/// visibility one at all three sites, so it is anchored on the symbol.
#[test]
fn local_linkage_constrains_dll_storage_class_everywhere() {
    fn parse_err(src: &str) -> String {
        let mut m = llvmkit_ir::Module::dynamic("local_linkage_dll").expect("create test module");
        Parser::new(src.as_bytes(), m.layout_token())
            .expect("lexer primes")
            .parse_module()
            .expect_err("local linkage with a DLL storage class is rejected")
            .to_string()
    }

    for src in [
        "@var = internal dllexport global i32 0\n",
        "@global = global i32 0\n@alias = private dllexport alias i32, ptr @global\n",
        "define internal dllexport void @function() {\nentry:\n  ret void\n}\n",
    ] {
        assert_eq!(
            parse_err(src),
            "symbol with local linkage cannot have a DLL storage class",
            "{src}"
        );
    }
}

/// `invalid type for global variable`, which llvmkit had no check for.
///
/// Two halves, and the second is the easy one to miss: `Ty->isFunctionTy()`
/// rejects a global whose value type is a function, and
/// `PointerType::isValidElementType` rejects `void`, `label`, `metadata`,
/// `token` and `x86_amx` — a global's value type is the pointee of its own
/// `ptr`, so it must be a legal pointer element.
///
/// Anchored at the *type*, and checked after the initializer, both of which
/// are upstream's ordering. No upstream `.ll` pins it.
#[test]
fn a_global_of_invalid_type_is_rejected() {
    fn parse_err(src: &str) -> String {
        let mut m = llvmkit_ir::Module::dynamic("invalid_global_type").expect("create test module");
        Parser::new(src.as_bytes(), m.layout_token())
            .expect("lexer primes")
            .parse_module()
            .expect_err("invalid global value type is rejected")
            .to_string()
    }

    for src in [
        // The function-type case needs a declaration linkage to reach the
        // check: with an initializer to parse, `parseGlobalValue` fails first
        // — upstream included, since the type check runs after it.
        "@g = external global void ()\n",
        "@g = external global label\n",
        "@g = external global metadata\n",
        "@g = external global token\n",
    ] {
        assert_eq!(parse_err(src), "invalid type for global variable", "{src}");
    }

    // Bare `void` never reaches this check: `parseType` is called with
    // `AllowVoid = false` and refuses it first, with its own message.
    assert_eq!(
        parse_err("@g = external global void\n"),
        "void type only allowed for function results"
    );
}

/// A declaration linkage means upstream never *looks* for an initializer —
/// `if (!HasLinkage || !isValidDeclarationLinkage(Linkage))` guards the
/// `parseGlobalValue` call, and there is no lookahead behind it.
///
/// So `@g = external global i32 0` leaves the `0` unconsumed and it fails at
/// top level. llvmkit used to peek ahead and report an invented
/// `no initializer: a global with 'external' linkage is a declaration` —
/// the same rejection reached by guessing rather than by the rule.
#[test]
fn a_declaration_linkage_global_takes_no_initializer() {
    let mut m = llvmkit_ir::Module::dynamic("declaration_linkage").expect("create test module");
    let err = Parser::new(b"@g = external global i32 0\n".as_slice(), m.layout_token())
        .expect("lexer primes")
        .parse_module()
        .expect_err("the initializer is never consumed")
        .to_string();
    assert_eq!(err, "expected top-level entity");

    // Without the initializer it is an ordinary declaration.
    let mut m = llvmkit_ir::Module::dynamic("declaration_linkage_ok").expect("create test module");
    parse_into("@g = external global i32\n", &mut m);
    assert!(format!("{m}").contains("@g = external global i32"), "{m}");
}

/// `parseGlobal`'s redefinition route: a name already in the module is
/// `redefinition of global '@x'`, unless it is there as a *forward reference*,
/// which this definition satisfies instead.
#[test]
fn a_redefined_global_is_rejected_but_a_forward_reference_is_not() {
    let mut m = llvmkit_ir::Module::dynamic("global_redefinition").expect("create test module");
    let err = Parser::new(
        b"@g = global i32 0\n@g = global i32 1\n".as_slice(),
        m.layout_token(),
    )
    .expect("lexer primes")
    .parse_module()
    .expect_err("a second definition of @g is a redefinition")
    .to_string();
    assert_eq!(err, "redefinition of global '@g'");

    // The forward-reference half: `@p` names `@g` before `@g` exists, and the
    // later definition satisfies the reference rather than colliding with it.
    let mut m = llvmkit_ir::Module::dynamic("global_forward").expect("create test module");
    parse_into("@p = global ptr @g\n@g = global i32 0\n", &mut m);
    assert!(format!("{m}").contains("@p = global ptr @g"), "{m}");
}

/// Mirrors `test/Assembler/2008-10-14-QuoteInName.ll` — `@"a\22quote"`, read
/// from the vendored copy, round tripped through `printLLVMName` ->
/// `llvm::printEscapedString`, whose first RUN line is
/// `llvm-as < %s | llvm-dis | FileCheck %s` — extended to a byte whose escape
/// has a *letter* digit, `\7F`, which is where `hexdigit`'s uppercase default
/// becomes observable: `hexdigit(unsigned X, bool LowerCase = false)` indexes
/// `"0123456789ABCDEF"` unmodified.
///
/// **What each half is actually pinned by.** The fixture's only directive is
/// the bare substring `; CHECK: quote`, which matches `@"a\x22quote"`,
/// `@"a\22quote"` or anything else containing `quote` — so upstream pins the
/// name's round-trip *survival*, not the spelling of either escape. The
/// spelling authority for both is `printEscapedString` plus
/// `hexdigit(unsigned X, bool LowerCase = false)`
/// (`lib/Support/StringExtras.cpp`, `ADT/StringExtras.h`), whose lookup table
/// is `"0123456789ABCDEF"`.
///
/// The letter-digit half of that rule **is** pinned upstream, through the same
/// `printEscapedString`, by `test/Assembler/difile-escaped-chars.ll`'s
/// FileCheck-verified `!0 = !DIFile(filename: "\00\01\02\80\81\82\FD\FE\FF",
/// directory: "/dir")`. That fixture is blocked here as gap **G9** in
/// `docs/fixture-coverage.md` (`expected UTF-8 string constant`), so it is on
/// record rather than ported. What no upstream fixture carries is a
/// letter-digit escape **in a quoted global name** —
/// `2008-10-14-QuoteInName.ll` is the only `test/Assembler` fixture with any
/// hex escape in one and it uses `\22` — so `@"t\7Fag"` is a carrier stand-in
/// until G9 closes.
#[test]
fn quoted_global_name_hex_escapes_print_uppercase() {
    const QUOTE_IN_NAME: &str =
        include_str!("fixtures/upstream/Assembler/2008-10-14-QuoteInName.ll");

    let mut m = llvmkit_ir::Module::dynamic("quoted_names").expect("create test module");
    let src = format!("{QUOTE_IN_NAME}\n@\"t\\7Fag\" = global i32 0\n");
    parse_into(&src, &mut m);
    let text = format!("{m}");
    // The upstream fixture's own name, round-tripped.
    assert!(text.contains(r#"@"a\22quote" = global i32 0"#), "{text}");
    // The letter-digit carrier: uppercase, not `\7f`.
    assert!(text.contains(r#"@"t\7Fag" = global i32 0"#), "{text}");
}

/// An `ifunc` accepts metadata attachments and an alias does not.
///
/// `parseAliasOrIFunc`'s property loop guards that arm with
/// `!IsAlias && Lex.getKind() == lltok::MetadataVar`, so the alias spelling
/// falls through to `unknown alias or ifunc property!`. llvmkit accepted
/// neither.
#[test]
fn an_ifunc_takes_metadata_attachments_but_an_alias_does_not() {
    let mut m = llvmkit_ir::Module::dynamic("ifunc_metadata").expect("create test module");
    parse_into(
        "declare ptr @r()\n@i = ifunc i32 (i32), ptr @r, !dbg !0\n!0 = !{}\n",
        &mut m,
    );

    let mut m = llvmkit_ir::Module::dynamic("alias_metadata").expect("create test module");
    let err = Parser::new(
        b"@g = global i32 0\n@a = alias i32, ptr @g, !dbg !0\n!0 = !{}\n".as_slice(),
        m.layout_token(),
    )
    .expect("lexer primes")
    .parse_module()
    .expect_err("an alias takes no metadata attachment")
    .to_string();
    assert_eq!(err, "unknown alias or ifunc property!");
}

/// The three clauses `parseAliasOrIFunc` reads before it knows whether it has
/// an alias or an ifunc are stored on an ifunc too — upstream applies
/// `setThreadLocalMode`, `setDLLStorageClass` and `setUnnamedAddr` to `GV` in
/// both branches. It just never *prints* them for an ifunc, because
/// `printIFunc` stops after visibility, so this asserts the round-trip drops
/// them rather than asserting they reappear.
#[test]
fn an_ifunc_stores_but_does_not_print_the_shared_prefix_clauses() {
    let mut m = llvmkit_ir::Module::dynamic("ifunc_prefix").expect("create test module");
    parse_into(
        "declare ptr @r()\n@i = dllexport thread_local unnamed_addr ifunc i32 (i32), ptr @r\n",
        &mut m,
    );
    let printed = format!("{m}");
    // `printIFunc` emits linkage, DSO location and visibility, then `ifunc` —
    // so all three clauses are dropped on the way out. That is upstream's
    // behaviour, not a llvmkit shortcut.
    assert!(
        printed.contains("@i = ifunc i32 (i32), ptr @r"),
        "{printed}"
    );
    assert!(!printed.contains("dllexport"), "{printed}");
    assert!(!printed.contains("thread_local"), "{printed}");
    assert!(!printed.contains("unnamed_addr"), "{printed}");

    let mut round_tripped =
        llvmkit_ir::Module::dynamic("ifunc_prefix").expect("create test module");
    parse_into(printed.as_str(), &mut round_tripped);
    assert_eq!(format!("{round_tripped}"), printed);
}

/// An `ifunc` with a linkage `GlobalIFunc::isValidLinkage` rejects **parses**,
/// and is caught by the verifier.
///
/// `parseAliasOrIFunc` guards its `isValidLinkage` call with
/// `if (IsAlias && ...)`, so upstream's parser checks aliases only and
/// `Verifier::visitGlobalIFunc` carries the ifunc rule. llvmkit rejected it at
/// parse time *and* in `GlobalIfuncBuilder::build`, which is stricter than
/// upstream — a divergence in its own right — and made the real diagnostic
/// unreachable. The alias half stays a parse error, as upstream has it.
#[test]
fn an_ifunc_linkage_is_a_verifier_rule_not_a_parse_rule() {
    let mut m = llvmkit_ir::Module::dynamic("ifunc_linkage").expect("create test module");
    Parser::new(
        b"declare ptr @r()\n@i = appending ifunc i32 (i32), ptr @r\n".as_slice(),
        m.layout_token(),
    )
    .expect("lexer primes")
    .parse_module()
    .expect("upstream's parser accepts any ifunc linkage");

    let err = m.verify().expect_err("the verifier rejects it").to_string();
    assert!(
        err.contains(
            "IFunc should have private, internal, linkonce, weak, linkonce_odr, \
             weak_odr, or external linkage!"
        ),
        "got: {err}"
    );

    // The alias twin is a *parse* error, because upstream checks that one.
    let mut m = llvmkit_ir::Module::dynamic("alias_linkage").expect("create test module");
    let err = Parser::new(
        b"@g = global i32 0\n@a = appending alias i32, ptr @g\n".as_slice(),
        m.layout_token(),
    )
    .expect("lexer primes")
    .parse_module()
    .expect_err("an alias linkage is checked at parse time")
    .to_string();
    assert!(err.contains("invalid linkage type for alias"), "got: {err}");
}

/// One `CHECK:` of a `llvm-as`-rejects verifier fixture, with the
/// `CHECK-NEXT:` that follows it when there is one.
struct VerifierCheck {
    message: String,
    next: Option<String>,
}

/// The `; CHECK:` / `; CHECK-NEXT:` lines of a fixture, in order.
fn verifier_checks(fixture: &str) -> Vec<VerifierCheck> {
    let mut checks: Vec<VerifierCheck> = Vec::new();
    for line in fixture.lines() {
        if let Some(message) = line.strip_prefix("; CHECK: ") {
            checks.push(VerifierCheck {
                message: message.to_owned(),
                next: None,
            });
        } else if let Some(next) = line.strip_prefix("; CHECK-NEXT: ") {
            checks
                .last_mut()
                .expect("a CHECK-NEXT follows a CHECK")
                .next = Some(next.to_owned());
        }
    }
    checks
}

/// FileCheck's match of one `CHECK` pattern against a line: the literal
/// parts between `{{.*}}` regexes appear in order. The only regex these
/// fixtures use is `{{.*}}`.
fn file_check_matches(pattern: &str, line: &str) -> bool {
    let mut rest = line;
    for part in pattern.split("{{.*}}") {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

/// Each ifunc of a `Verifier::visitGlobalIFunc` fixture, verified alone, must
/// fail with that ifunc's `CHECK` message, naming the ifunc its `CHECK-NEXT`
/// names; and the fixture as written must fail with its first `CHECK`.
///
/// The fixture is per-ifunc here for the reason
/// `parser_calls.rs::upstream_musttail_invalid_fixture_messages_match` is
/// per-function: `Module::verify_borrowed` reports the *first* failure, where
/// `llvm::verifyModule` reports each failing entity (`docs/divergences.md`,
/// entry 142).
/// Each case is the whole fixture with every other ifunc line removed, so
/// every resolver, global and function the fixture defines is still there.
/// Upstream's `CHECK-NEXT` line is `Verifier::Write(&GI)`'s operand print of
/// the ifunc (`@name`, or `ptr @name`); llvmkit carries that as the failure's
/// subject, so the line's `@name` is compared with the subject's name.
///
/// The unreduced fixture is compared on its first diagnostic only, the one a
/// first-failure verifier can give: `llvm::verifyModule` verifies every
/// function — each is valid in these fixtures — before `Verifier::verify`
/// walks the ifuncs in module order, and every ifunc here fails, so upstream's
/// first line is the first ifunc's `CHECK`.
fn assert_ifunc_verifier_fixture(fixture: &str) {
    let lines: Vec<&str> = fixture.lines().collect();
    let is_ifunc = |line: &&str| line.starts_with('@') && line.contains(" ifunc ");
    let ifunc_name = |ifunc: &str| -> String {
        ifunc
            .split(" = ")
            .next()
            .and_then(|name| name.strip_prefix('@'))
            .expect("an ifunc line opens on its name")
            .to_owned()
    };
    let ifuncs: Vec<&str> = lines.iter().copied().filter(is_ifunc).collect();
    let checks = verifier_checks(fixture);
    assert_eq!(
        ifuncs.len(),
        checks.len(),
        "one CHECK per ifunc in the fixture"
    );

    let mut whole = llvmkit_ir::Module::dynamic("ifunc_verifier_fixture_as_written")
        .expect("create test module");
    parse_into(fixture, &mut whole);
    let Err(llvmkit_ir::IrError::VerifierFailure {
        message, subject, ..
    }) = whole.verify_borrowed()
    else {
        panic!("`llvm-as` rejects this fixture with a verifier failure");
    };
    assert!(
        file_check_matches(&checks[0].message, &message),
        "the fixture as written: {message:?} does not match its first CHECK {:?}",
        checks[0].message
    );
    assert_eq!(
        subject,
        llvmkit_ir::VerifierSubject::GlobalIfunc {
            name: ifunc_name(ifuncs[0])
        },
        "the fixture as written"
    );

    for (&ifunc, check) in ifuncs.iter().zip(&checks) {
        let source: String = lines
            .iter()
            .copied()
            .filter(|line| !is_ifunc(line) || *line == ifunc)
            .map(|line| format!("{line}\n"))
            .collect();
        let mut module =
            llvmkit_ir::Module::dynamic("ifunc_verifier_fixture").expect("create test module");
        parse_into(&source, &mut module);
        let Err(err) = module.verify_borrowed() else {
            panic!("{ifunc}: `llvm-as` rejects every ifunc in this fixture, but it verified");
        };
        let llvmkit_ir::IrError::VerifierFailure {
            message, subject, ..
        } = err
        else {
            panic!("{ifunc}: expected a verifier failure, got {err:?}");
        };
        assert!(
            file_check_matches(&check.message, &message),
            "{ifunc}: {message:?} does not match CHECK {:?}",
            check.message
        );
        let name = ifunc_name(ifunc);
        assert_eq!(
            subject,
            llvmkit_ir::VerifierSubject::GlobalIfunc { name: name.clone() },
            "{ifunc}"
        );
        if let Some(next) = &check.next {
            let named = next.rsplit(' ').next().unwrap_or(next);
            assert_eq!(named, format!("@{name}"), "{ifunc}: CHECK-NEXT {next:?}");
        }
    }
}

/// Ports `test/Verifier/ifunc.ll` whole: each `Check` of
/// `Verifier::visitGlobalIFunc` the fixture reaches — the linkage, a resolver
/// that is no `Function`, a declaration, an `available_externally`
/// definition, and a resolver returning `i32` — with its message and the ifunc
/// it names, one ifunc per module (`docs/divergences.md`, entry 142); and the
/// fixture as written, on its first `CHECK`.
#[test]
fn upstream_ifunc_verifier_fixture_messages_match() {
    assert_ifunc_verifier_fixture(include_str!("fixtures/upstream/Verifier/ifunc.ll"));
}

/// Ports `test/Verifier/ifunc-opaque.ll` whole: a resolver behind a
/// non-zero-index `getelementptr`, and one behind `inttoptr (add (ptrtoint …))`,
/// are no `Function` once `Value::stripPointerCastsAndAliases` stops at them —
/// one ifunc per module (`docs/divergences.md`, entry 142), and the fixture as
/// written on its first `CHECK`.
#[test]
fn upstream_ifunc_opaque_verifier_fixture_messages_match() {
    assert_ifunc_verifier_fixture(include_str!("fixtures/upstream/Verifier/ifunc-opaque.ll"));
}

/// `Value::stripPointerCastsAndAliases`'s `getelementptr` arm, both exits,
/// reached from `Verifier::visitGlobalIFunc`'s `GI.getResolverFunction()`: a
/// zero-index GEP is stepped through to the resolver function, so the ifunc
/// verifies; a non-zero index stops the walk at the GEP, which is no
/// `Function` ("IFunc must have a Function resolver"). Both GEPs carry
/// `inrange`, which keeps the zero-index one from folding to its base —
/// `ConstantFoldGetElementPtr`'s `IsNoOp` spares an `inrange` GEP, and
/// llvmkit's `constant_fold_get_element_ptr_trusting_same_module` ports that —
/// so the printed module is checked to still hold it, and the walk, not the
/// folder, is what answers.
///
/// No upstream fixture: `rg -n " ifunc .*(getelementptr|bitcast)" llvm/test
/// llvm/unittests` in the vendored tree finds only
/// `test/Verifier/ifunc-opaque.ll`'s non-zero GEP, ported above.
/// llvmkit-specific lock on the ported arm.
#[test]
fn an_ifunc_resolver_is_stripped_through_a_zero_index_getelementptr() {
    let source = |index: u32| {
        format!(
            "define ptr @resolver() {{\n  ret ptr null\n}}\n\
             @i = ifunc void (), ptr getelementptr inrange(0, 1) (i8, ptr @resolver, i64 {index})\n"
        )
    };
    let mut m = llvmkit_ir::Module::dynamic("ifunc_zero_index_gep").expect("create test module");
    parse_into(&source(0), &mut m);
    let text = format!("{m}");
    assert!(
        text.contains("getelementptr inrange(0, 1) (i8, ptr @resolver, i64 0)"),
        "the zero-index GEP must survive to the verifier, got:\n{text}"
    );
    m.verify_borrowed()
        .expect("a zero-index GEP is stripped to the resolver function");

    let mut m =
        llvmkit_ir::Module::dynamic("ifunc_non_zero_index_gep").expect("create test module");
    parse_into(&source(1), &mut m);
    let err = m
        .verify_borrowed()
        .expect_err("a non-zero index stops the walk at the GEP");
    let llvmkit_ir::IrError::VerifierFailure { message, .. } = err else {
        panic!("expected a verifier failure, got {err:?}");
    };
    assert_eq!(message, "IFunc must have a Function resolver");
}

/// `Value::stripPointerCastsAndAliases`'s `bitcast` arm, reached from
/// `Verifier::visitGlobalIFunc` through the one shape of constant bitcast that
/// can be an ifunc resolver: `bitcast (<1 x ptr> <ptr @resolver> to ptr)`.
/// `CastInst::castIsValid` admits a one-lane pointer vector, and `FoldBitCast`
/// leaves it unfolded; its operand is no pointer, so the arm returns the
/// bitcast, which is no `Function` ("IFunc must have a Function resolver").
/// Positive control: `bitcast (ptr @resolver to ptr)` is folded to
/// `ptr @resolver` (`FoldBitCast`'s `SrcTy == DestTy`) and verifies — which
/// is also why the arm's continue exit cannot be reached from this caller.
///
/// This pins the answer, not the arm: from this caller, continuing to the
/// vector lands on no `Function` either. No upstream fixture (the search in
/// `an_ifunc_resolver_is_stripped_through_a_zero_index_getelementptr`'s doc).
/// llvmkit-specific.
#[test]
fn an_ifunc_resolver_behind_a_vector_bitcast_is_no_function() {
    let source = |resolver: &str| {
        format!(
            "define ptr @resolver() {{\n  ret ptr null\n}}\n@i = ifunc void (), ptr {resolver}\n"
        )
    };
    let mut m = llvmkit_ir::Module::dynamic("ifunc_vector_bitcast").expect("create test module");
    parse_into(
        &source("bitcast (<1 x ptr> <ptr @resolver> to ptr)"),
        &mut m,
    );
    let text = format!("{m}");
    assert!(
        text.contains("bitcast (<1 x ptr> <ptr @resolver> to ptr)"),
        "the vector bitcast must survive to the verifier, got:\n{text}"
    );
    let err = m
        .verify_borrowed()
        .expect_err("the bitcast of a vector is no Function");
    let llvmkit_ir::IrError::VerifierFailure { message, .. } = err else {
        panic!("expected a verifier failure, got {err:?}");
    };
    assert_eq!(message, "IFunc must have a Function resolver");

    let mut m = llvmkit_ir::Module::dynamic("ifunc_pointer_bitcast").expect("create test module");
    parse_into(&source("bitcast (ptr @resolver to ptr)"), &mut m);
    let text = format!("{m}");
    assert!(
        text.contains("@i = ifunc void (), ptr @resolver"),
        "a ptr-to-ptr bitcast folds to its operand, got:\n{text}"
    );
    m.verify_borrowed()
        .expect("the folded resolver is the function itself");
}

/// `Verifier::visitGlobalIFunc`'s attachment loop refuses `!dbg` and `!prof`
/// on an ifunc, each with its `Check` literal. The attachments are visited in
/// kind-id order — `MDAttachments::getAll` stable-sorts them — so with
/// both written `!prof` first, `!dbg` (kind 0) is the finding reported, not
/// `!prof` (kind 2). Positive control: the same ifunc carrying a custom
/// attachment verifies.
///
/// No upstream fixture: `llvm/test/Verifier/` exercises neither message
/// (`rg -l "ifunc may not have" llvm/test llvm/unittests` in the vendored tree
/// returns nothing). llvmkit-specific lock on the two ported `Check`s.
#[test]
fn an_ifunc_may_carry_neither_a_dbg_nor_a_prof_attachment() {
    let source = |attachments: &str| {
        format!(
            "define ptr @r() {{\n  ret ptr null\n}}\n@i = ifunc void (), ptr @r, {attachments}\n!0 = !{{}}\n"
        )
    };
    for (attachments, expected) in [
        ("!dbg !0", "an ifunc may not have a !dbg attachment"),
        ("!prof !0", "an ifunc may not have a !prof attachment"),
        (
            "!prof !0, !dbg !0",
            "an ifunc may not have a !dbg attachment",
        ),
    ] {
        let mut m = llvmkit_ir::Module::dynamic("ifunc_attachment").expect("create test module");
        parse_into(&source(attachments), &mut m);
        let err = m.verify_borrowed().expect_err("the verifier rejects it");
        let llvmkit_ir::IrError::VerifierFailure { message, .. } = err else {
            panic!("{attachments}: expected a verifier failure, got {err:?}");
        };
        assert_eq!(message, expected, "{attachments}");
    }

    let mut m = llvmkit_ir::Module::dynamic("ifunc_custom_attachment").expect("create test module");
    parse_into(&source("!custom !0"), &mut m);
    m.verify_borrowed()
        .expect("a custom attachment on an ifunc verifies");
}

/// `extern_weak` is no valid alias linkage: `GlobalAlias::isValidLinkage`'s
/// `isWeakLinkage` is `weak` / `weak_odr` only, so `parseAliasOrIFunc`
/// reports `invalid linkage type for alias` at the alias's name. llvmkit's
/// `is_valid_alias_linkage` listed `extern_weak` and accepted it. Positive
/// control: `weak_odr`, which `isWeakLinkage` does take, parses. The ifunc
/// half of the same predicate fault is `test/Verifier/ifunc.ll`'s
/// `@inval_linkage`, ported above.
///
/// No upstream fixture writes an `extern_weak` alias (`rg -l -e "= extern_weak
/// .*alias " -e "= extern_weak alias" llvm/test` in the vendored tree returns
/// nothing); llvmkit-specific lock on the ported predicate and its
/// diagnostic's anchor.
#[test]
fn extern_weak_is_no_valid_alias_linkage() {
    let source = "@g = global i32 0\n@a = extern_weak alias i32, ptr @g\n";
    let mut m = llvmkit_ir::Module::dynamic("extern_weak_alias").expect("create test module");
    let err = Parser::new(source.as_bytes(), m.layout_token())
        .expect("lexer primes")
        .parse_module()
        .expect_err("`parseAliasOrIFunc` rejects an extern_weak alias");
    assert_eq!(err.to_string(), "invalid linkage type for alias");
    assert_eq!(reported_line_and_column(source.as_bytes(), &err), (2, 1));

    let mut m = llvmkit_ir::Module::dynamic("weak_odr_alias").expect("create test module");
    parse_into(
        "@g = global i32 0\n@a = weak_odr alias i32, ptr @g\n",
        &mut m,
    );
    m.verify_borrowed().expect("a weak_odr alias verifies");
}

/// The module-entity diagnostics that name a *property*, each verbatim.
///
/// Three of them are prose that does not begin with "expected", and llvmkit
/// had routed two through the `Expected` variant — which rendered
/// `expected unknown alias or ifunc property`, gluing the word onto a message
/// that is not one. Note the bangs: upstream ends both property messages with
/// `!` and neither is a typo to tidy.
///
/// `Metadata id is already used` capitalises its first word, joining
/// `parseScope`'s and `parseOrdering`'s messages as the only ones that do.
///
/// Each trigger is a real keyword in the wrong place (`nounwind`) rather than
/// a misspelling. Both shapes reach these arms — a word matching no keyword
/// arrives as `Token::Error`, exactly as `LLLexer` delivers it — so the
/// keyword triggers are kept only because they were already here.
#[test]
fn module_entity_property_diagnostics_match_upstream_text() {
    fn parse_err(src: &str) -> String {
        let mut m =
            llvmkit_ir::Module::dynamic("module_entity_diagnostics").expect("create test module");
        Parser::new(src.as_bytes(), m.layout_token())
            .expect("lexer primes")
            .parse_module()
            .expect_err("malformed module entity is rejected")
            .to_string()
    }

    assert_eq!(
        parse_err("target nounwind = \"x\"\n"),
        "unknown target property"
    );
    assert_eq!(
        parse_err("@g = global i32 0, nounwind\n"),
        "unknown global variable property!"
    );
    assert_eq!(
        parse_err("@t = global i32 0\n@a = alias i32, ptr @t, nounwind\n"),
        "unknown alias or ifunc property!"
    );
    assert_eq!(
        parse_err("@t = global i32 0\n@a = alias i32, i32 7\n"),
        "An alias or ifunc must have pointer type"
    );
    assert_eq!(
        parse_err("!0 = !{}\n!0 = !{}\n"),
        "Metadata id is already used"
    );
    // "Detect common error, from old metadata syntax": `!0 = metadata !{}`
    // was once legal, so a type token here gets its own message.
    assert_eq!(
        parse_err("!0 = i32 !{}\n"),
        "unexpected type in metadata definition"
    );
}

/// Mirrors `test/Assembler/datalayout.ll` + the trailing `target triple`
/// arm: a module that carries both directives round-trips through the
/// AsmWriter byte-for-byte.
#[test]
fn target_directives_round_trip_through_asm_writer() {
    let printed = {
        let mut m = module_new!("target_directives_round_trip").expect("fresh module");
        parse_into(
            "target datalayout = \"e-m:e-i64:64\"\ntarget triple = \"x86_64-unknown-linux-gnu\"\n",
            &mut m,
        );
        format!("{m}")
    };
    assert!(printed.contains("target datalayout = \"e-m:e-i64:64\""));
    assert!(printed.contains("target triple = \"x86_64-unknown-linux-gnu\""));
}
/// Mirrors `LLParser::parseSourceFileName` and `AsmWriter.cpp`'s
/// `getSourceFileName()` print arm: the directive is stored on the
/// module and re-emitted immediately after the `ModuleID` comment.
#[test]
fn source_filename_round_trips_through_asm_writer() {
    let printed = {
        let mut m = module_new!("source_file").expect("fresh module");
        parse_into("source_filename = \"dir/file.c\"\n", &mut m);
        format!("{m}")
    };
    assert!(
        printed.contains("; ModuleID = 'source_file'\nsource_filename = \"dir/file.c\"\n"),
        "AsmWriter output: {printed}"
    );
}
/// Mirrors `LLParser::parseComdat`: a top-level `$name = comdat <kind>`
/// directive creates the module COMDAT entry and AsmWriter re-emits it.
///
/// A global object has to reference it for the second half to hold.
/// `AssemblyWriter`'s constructor fills `Comdats` from
/// `TheModule->global_objects()`, so an unreferenced comdat parses and is
/// stored but is not printed — `llvm-as | llvm-dis` loses it. This test used
/// to write the directive alone and assert it came back.
#[test]
fn top_level_comdat_round_trips() {
    let printed = {
        let mut m = module_new!("comdat_module").expect("fresh module");
        parse_into(
            "$foo = comdat largest\n@g = global i32 0, comdat($foo)\n",
            &mut m,
        );
        format!("{m}")
    };
    assert!(
        printed.contains("$foo = comdat largest\n"),
        "AsmWriter output: {printed}"
    );
    assert!(
        printed.contains("@g = global i32 0, comdat($foo)\n"),
        "AsmWriter output: {printed}"
    );
}

/// `AssemblyWriter`'s constructor is
/// `for (const GlobalObject &GO : TheModule->global_objects()) if (const
/// Comdat *C = GO.getComdat()) Comdats.insert(C);`, over
/// `Module::global_objects() = concat<GlobalObject>(functions(), globals())`
/// and into a `SetVector`. So the printed block is first-use order with
/// **functions first**, each comdat once, and an unreferenced comdat absent.
///
/// llvmkit walked its own comdat table instead — declaration order,
/// unreferenced entries included — so the two disagreed on any module whose
/// declaration order is not its first-use order. No `test/Assembler` or
/// `test/Bitcode` fixture writes one: `test/Bitcode/compatibility.ll` attaches
/// its five comdats to functions and globals in the order it declares them,
/// which is why its `CHECK` block passed either way. This input is written to
/// separate them.
#[test]
fn the_comdat_block_is_first_use_order_over_functions_then_globals() {
    let printed = {
        let mut m = module_new!("comdat_order").expect("fresh module");
        parse_into(
            "$a = comdat any\n\
             $b = comdat largest\n\
             $orphan = comdat exactmatch\n\
             @g = global i32 0, comdat($a)\n\
             define void @f() comdat($b) {\n\
             entry:\n\
             \x20 ret void\n\
             }\n",
            &mut m,
        );
        format!("{m}")
    };
    let b = printed
        .find("$b = comdat largest")
        .expect("the referenced comdats print");
    let a = printed
        .find("$a = comdat any")
        .expect("the referenced comdats print");
    assert!(b < a, "functions come first in global_objects(): {printed}");
    assert!(
        !printed.contains("$orphan"),
        "an unreferenced comdat is not in the SetVector: {printed}"
    );
}
/// Mirrors the `externally_initialized` flag in `LLParser::parseGlobal`.
#[test]
fn global_externally_initialized_round_trips() {
    let printed = {
        let mut m = module_new!("global_externally_initialized").expect("fresh module");
        parse_into("@g = externally_initialized global i32 0\n", &mut m);
        format!("{m}")
    };
    assert!(
        printed.contains("@g = externally_initialized global i32 0\n"),
        "AsmWriter output: {printed}"
    );
}
/// Mirrors the full linkage-prefix arm of `LLParser::parseGlobal`.
#[test]
fn global_linkage_round_trips() {
    let printed = {
        let mut m = module_new!("global_linkage").expect("fresh module");
        parse_into("@g = weak_odr global i32 0\n", &mut m);
        format!("{m}")
    };
    assert!(
        printed.contains("@g = weak_odr global i32 0\n"),
        "AsmWriter output: {printed}"
    );
}

/// Mirrors the visibility-prefix arm of `LLParser::parseGlobal`.
#[test]
fn global_visibility_round_trips() {
    let printed = {
        let mut m = module_new!("global_visibility").expect("fresh module");
        parse_into("@g = hidden global i32 0\n", &mut m);
        format!("{m}")
    };
    assert!(
        printed.contains("@g = hidden global i32 0\n"),
        "AsmWriter output: {printed}"
    );
}
/// Mirrors the DLL storage class prefix arm of `LLParser::parseGlobal`.
#[test]
fn global_dll_storage_round_trips() {
    let printed = {
        let mut m = module_new!("global_dll_storage").expect("fresh module");
        parse_into("@g = dllexport global i32 0\n", &mut m);
        format!("{m}")
    };
    assert!(
        printed.contains("@g = dllexport global i32 0\n"),
        "AsmWriter output: {printed}"
    );
}
/// Mirrors the thread-local mode prefix arm of `LLParser::parseGlobal`.
#[test]
fn global_tls_mode_round_trips() {
    let printed = {
        let mut m = module_new!("global_tls").expect("fresh module");
        parse_into("@g = thread_local(initialexec) global i32 0\n", &mut m);
        format!("{m}")
    };
    assert!(
        printed.contains("@g = thread_local(initialexec) global i32 0\n"),
        "AsmWriter output: {printed}"
    );
}

/// Mirrors the unnamed-address prefix arm of `LLParser::parseGlobal`.
#[test]
fn global_unnamed_addr_round_trips() {
    let printed = {
        let mut m = module_new!("global_unnamed_addr").expect("fresh module");
        parse_into("@g = local_unnamed_addr global i32 0\n", &mut m);
        format!("{m}")
    };
    assert!(
        printed.contains("@g = local_unnamed_addr global i32 0\n"),
        "AsmWriter output: {printed}"
    );
}

/// Mirrors the address-space prefix arm of `LLParser::parseGlobal`.
#[test]
fn global_addrspace_round_trips() {
    let printed = {
        let mut m = module_new!("global_addrspace").expect("fresh module");
        parse_into("@g = addrspace(3) global i32 0\n", &mut m);
        format!("{m}")
    };
    assert!(
        printed.contains("@g = addrspace(3) global i32 0\n"),
        "AsmWriter output: {printed}"
    );
}

/// Mirrors the global-object suffix loop in `LLParser::parseGlobal` for
/// section, partition, explicit COMDAT attachment, and alignment.
#[test]
fn global_trailing_attributes_round_trip() {
    let printed = {
        let mut m = module_new!("global_trailing_attrs").expect("fresh module");
        parse_into(
            "$foo = comdat any\n@g = global i32 0, section \".data\", partition \"part\", comdat($foo), align 8\n",
            &mut m,
        );
        format!("{m}")
    };
    assert!(
        printed.contains(
            "@g = global i32 0, section \".data\", partition \"part\", comdat($foo), align 8\n"
        ),
        "AsmWriter output: {printed}"
    );
}

/// Ports the `module asm` arm of `test/Assembler/module-asm.ll`. Multiple
/// directives accumulate, separated by newlines as upstream's
/// `printModuleInlineAsm` emits.
#[test]
fn module_asm_directives_accumulate() {
    let asm = {
        let mut m = module_new!("module_asm").expect("fresh module");
        parse_into(
            "module asm \"first line\"\nmodule asm \"second line\"\n",
            &mut m,
        );
        m.module_asm()
    };
    assert!(asm.contains("first line"));
    assert!(asm.contains("second line"));
}

/// Mirrors `test/Assembler/named-types.ll`: a recursive named-struct
/// forward reference resolves once the matching `%foo = type { ... }`
/// definition is encountered.
#[test]
fn named_struct_forward_reference_resolves() {
    let mut m = module_new!("recursive_named").expect("fresh module");
    let parser = Parser::new(b"%self = type { ptr }\n", m.layout_token()).unwrap();
    let parsed = parser.parse_module().expect("parser succeeds");
    // The named-type table records the definition so external callers can
    // resolve `%self` against this module.
    assert!(parsed.slot_mapping.named_types.contains_key("self"));
}

/// Ports the `[N x T]` and `<N x T>` arms of `LLParser::parseType`. The
/// declarator ingestion proves both compositions work end-to-end.
#[test]
fn array_and_vector_types_parse() {
    let mut m = module_new!("aggregate_types").expect("fresh module");
    parse_into("declare void @takes([4 x i32], <8 x float>)\n", &mut m);
    let f = m
        .resolve(m.function_dyn("takes").expect("function present"))
        .expect("live ID");
    let params: Vec<_> = f.signature().params().collect();
    assert_eq!(params.len(), 2);
    assert!(matches!(
        AnyTypeEnum::from(params[0]),
        AnyTypeEnum::Array(_)
    ));
    let v = match AnyTypeEnum::from(params[1]) {
        AnyTypeEnum::Vector(v) => v,
        other => panic!("expected vector type, got {other:?}"),
    };
    assert!(!v.is_scalable());
}

/// Ports the `<vscale x N x T>` arm of `LLParser::parseType`.
#[test]
fn scalable_vector_type_parses() {
    let mut m = module_new!("scalable_vec").expect("fresh module");
    parse_into("declare void @sv(<vscale x 4 x i32>)\n", &mut m);
    let f = m
        .resolve(m.function_dyn("sv").expect("function present"))
        .expect("live ID");
    let params: Vec<_> = f.signature().params().collect();
    let v = match AnyTypeEnum::from(params[0]) {
        AnyTypeEnum::Vector(v) => v,
        other => panic!("expected vector type, got {other:?}"),
    };
    assert!(v.is_scalable());
}

/// Mirrors `test/Assembler/declare.ll`: a varargs declaration whose
/// signature round-trips through the AsmWriter.
#[test]
fn variadic_declaration_round_trips() {
    let printed = {
        let mut m = module_new!("variadic_decl").expect("fresh module");
        parse_into("declare i32 @printf(ptr, ...)\n", &mut m);
        format!("{m}")
    };
    assert!(
        printed.contains("declare i32 @printf(ptr, ...)")
            || printed.contains("declare i32 @printf(ptr %0, ...)"),
        "AsmWriter output: {printed}"
    );
}

/// Mirrors `test/Assembler/global-variable-attributes.ll` (the integer
/// arm). The numbered-global slot table tracks `@0`, `@1`, etc. like
/// upstream's `NumberedVals`.
#[test]
fn numbered_global_records_in_slot_mapping() {
    let mut m = module_new!("numbered_globals").expect("fresh module");
    let parser = Parser::new(b"@0 = global i32 0\n@1 = global i32 1\n", m.layout_token()).unwrap();
    let parsed = parser.parse_module().expect("parser succeeds");
    assert_eq!(parsed.slot_mapping.global_values.next_unused_id(), 2);
    assert!(parsed.slot_mapping.global_values.get(0).is_some());
    assert!(parsed.slot_mapping.global_values.get(1).is_some());
}

/// Ports `LLParser::parseType`'s `AllowVoid` guard: void is rejected outside
/// function-result position, with upstream's text.
///
/// This used to assert llvmkit's own wording — `expected non-void type (void
/// only allowed at function results)` — under a doc comment that named
/// upstream's and called the difference "a structured error". It was neither
/// structured nor upstream's; it was a divergence documented instead of
/// fixed.
#[test]
fn void_in_value_position_is_rejected() {
    let err = {
        let mut m = module_new!("reject_void").expect("fresh module");
        let parser = Parser::new(b"@x = global void 0\n", m.layout_token()).unwrap();
        parser.parse_module().unwrap_err()
    };
    assert_eq!(
        err.to_string(),
        "void type only allowed for function results"
    );
}

/// **No upstream `.ll` counterpart** — the vendored tree pins this message only
/// from `byval(void)` (`test/Assembler/invalid-byval-type2.ll`, in the corpus),
/// never from an argument's own type. The *rule* is upstream's, and this is the
/// oracle for a claim `docs/divergences.md` had been carrying on a doc comment
/// alone: `LLParser::parseArgumentList`'s `argument can not have void type` is
/// **dead**. Its guard reads `if (parseType(ArgTy) || …)` and
/// `parseType(Type *&, bool AllowVoid = false)` (`LLParser.h`) already refuses
/// a literal `void` with `void type only allowed for function results`, at the
/// type token, before `ArgTy->isVoidTy()` is ever asked.
///
/// All three of `parseArgumentList`'s callers are exercised, because a
/// divergence could reach any one of them: `parseFunctionType`,
/// `parseDeclare`'s header and `parseDefine`'s. If llvmkit ever grows a path
/// that answers `argument can not have void type` here, this turns red.
#[test]
fn a_void_argument_is_refused_by_parse_type_not_by_the_dead_guard() {
    for (source, void_at) in [
        // `parseFunctionType`, reached through a type definition.
        ("%t = type void (void)\n", "void)"),
        // `parseFunctionHeader` from `parseDeclare`.
        ("declare void @f(void)\n", "void)"),
        // `parseFunctionHeader` from `parseDefine`.
        (
            "define void @f(void %x) {\nentry:\n  ret void\n}\n",
            "void %x",
        ),
    ] {
        let mut module = llvmkit_ir::Module::dynamic("void_argument").expect("create test module");
        let error = Parser::new(source.as_bytes(), module.layout_token())
            .expect("lexer primes")
            .parse_module()
            .expect_err("upstream runs `not llvm-as` on a void argument");
        assert_eq!(
            error.to_string(),
            "void type only allowed for function results",
            "for {source:?}"
        );
        assert_eq!(
            reported_line_and_column(source.as_bytes(), &error),
            support::line_and_column(
                source.as_bytes(),
                source.find(void_at).expect("the source spells this token"),
            ),
            "the caret belongs on the argument's own `void`, for {source:?}"
        );
    }
}

/// Mirrors `LLParser::parseTopLevelEntities`'s default arm: any unknown
/// leading token is reported as a typed `top-level entity` error.
#[test]
fn unknown_top_level_entity_is_typed_error() {
    let err = {
        let mut m = module_new!("unknown_top_level").expect("fresh module");
        let parser = Parser::new(b"42 i32\n", m.layout_token()).unwrap();
        parser.parse_module().unwrap_err()
    };
    assert!(format!("{err}").contains("top-level entity"));
}

// ── parseFunctionHeader / parseArgumentList ───────────────────────────────

/// The rendered message of `src`'s rejection, for the callers that do not
/// assert its anchor; the ones that do call [`rejection_at`] directly.
fn header_err(src: &str) -> String {
    rejection_at(src).0
}

/// `parseFunctionHeader` runs its checks in one fixed order, and the order is
/// observable: the return **type** parses inside the same `||` chain as the
/// linkage, so a type that fails to parse is reported before the linkage
/// switch that would otherwise reject the header.
///
/// llvmkit used to fold the switch into `parse_optional_function_linkage`,
/// which ran it before the type was ever read.
///
/// The trigger is `=` rather than a misspelled type name; either reaches
/// `parseType`'s `default:` now that a word matching no keyword arrives as
/// `Token::Error`.
#[test]
fn the_return_type_is_read_before_the_linkage_switch() {
    // `=` is not a type, so `parseType` fails first...
    assert_eq!(header_err("declare private = void @f()\n"), "expected type");
    // ...and with a well-formed type the linkage switch is what rejects it.
    assert_eq!(
        header_err("declare private void @f()\n"),
        "invalid linkage for function declaration"
    );
    assert_eq!(
        header_err("define extern_weak void @f() {\nentry:\n  ret void\n}\n"),
        "invalid linkage for function definition"
    );
    assert_eq!(
        header_err("declare common void @f()\n"),
        "invalid function linkage type"
    );
}

/// `FunctionType::isValidReturnType` (`lib/IR/Type.cpp`) rejects a function,
/// label or metadata return, checked at `RetTypeLoc` in
/// `LLParser::parseFunctionHeader`. llvmkit carried the check on the function
/// *type* production only, so the header path had none.
#[test]
fn the_header_checks_its_return_type() {
    for src in [
        "declare label @f()\n",
        "define metadata @f() {\nentry:\n  ret void\n}\n",
    ] {
        assert_eq!(header_err(src), "invalid function return type", "{src}");
    }
}

/// Ports `test/Assembler/invalid-label.ll` and
/// `test/Assembler/2007-01-02-Undefined-Arg-Type.ll`, both of which pin
/// `parseArgumentList`'s `FunctionType::isValidArgumentType` check —
/// `isFirstClassType() && !isLabelTy()`. Upstream shares `parseArgumentList`
/// between a function *type* and a function *header*, so all three paths
/// carry it; llvmkit had it on the type path only.
///
/// The second fixture is the one worth reading twice: its argument type is a
/// `%typedef.bc_struct` whose `type opaque` definition is **commented out**,
/// so the reference mints an opaque identified struct — and
/// `Type::isFirstClassType` answers false for one (`lib/IR/Type.cpp`'s
/// `StructTyID` arm asks `isOpaque`). That is why an undefined argument type
/// is caught here rather than at `validateEndOfModule`.
///
/// `test/Assembler/invalid-label-call-arg.ll` shares the message but reaches
/// it through a call's parameter list — `LLParser::parseParameterList`'s own
/// guard — and is ported by
/// `parser_calls.rs::upstream_label_call_argument_fixture_is_rejected_at_the_argument`.
#[test]
fn the_header_checks_its_argument_types() {
    for fixture in [
        include_bytes!("fixtures/upstream/Assembler/invalid-label/invalid-label.ll").as_slice(),
        include_bytes!("fixtures/upstream/Assembler/2007-01-02-Undefined-Arg-Type/2007-01-02-Undefined-Arg-Type.ll").as_slice(),
    ] {
        let mut m = llvmkit_ir::Module::dynamic("invalid_argument_type").expect("create test module");
        let err = Parser::new(fixture, m.layout_token())
            .expect("lexer primes")
            .parse_module()
            .expect_err("fixture is rejected")
            .to_string();
        assert_eq!(err, "invalid type for function argument");
    }

    // The declaration path and the function-type production reach the same
    // check.
    for src in ["declare void @f(label)\n", "%s = type i32 (%t)\n"] {
        assert_eq!(
            header_err(src),
            "invalid type for function argument",
            "{src}"
        );
    }
}

/// `parseArgumentList`'s `checkValueID`, which llvmkit ran for a `define` and
/// **discarded** for a `declare` — the ids were parsed and thrown away.
/// Reported at the argument's *type*, which is upstream's `TypeLoc`.
///
/// The `define` half is `test/Assembler/skip-value-numbers-invalid.ll`'s
/// `arg_smaller_id` split, ported in
/// `parser_forward_refs.rs::numbered_slots_may_not_go_backwards`; this pins
/// that a *declaration* answers the same, and that a named argument consumes
/// no number — `CurValID` advances only on the unnamed branch.
#[test]
fn a_declaration_checks_its_argument_numbering() {
    assert_eq!(
        header_err("declare void @f(i32 %1, i32 %0)\n"),
        "argument expected to be numbered '%2' or greater"
    );

    // A name in between does not advance the counter, so `%1` is still the
    // next legal number after `%0`.
    let mut m =
        llvmkit_ir::Module::dynamic("named_argument_numbering").expect("create test module");
    parse_into("declare void @f(i32 %0, i32 %named, i32 %1)\n", &mut m);
}

/// A *numbered* argument is legal in a function type. `parseArgumentList`
/// files `%0` under `UnnamedArgNums` rather than under `Name`, and
/// `parseFunctionType`'s rejection loop only asks `!Arg.Name.empty()` — so
/// only a `%name` trips `argument name invalid in function type`.
///
/// llvmkit rejected both spellings, which was stricter than upstream.
#[test]
fn a_function_type_accepts_a_numbered_argument_but_not_a_named_one() {
    let mut m =
        llvmkit_ir::Module::dynamic("function_type_argument_names").expect("create test module");
    parse_into("%s = type i32 (i32 %0)\n", &mut m);

    assert_eq!(
        header_err("%s = type i32 (i32 %x)\n"),
        "argument name invalid in function type"
    );
    assert_eq!(
        header_err("%s = type i32 (i32 zeroext)\n"),
        "argument attributes invalid in function type"
    );
}

/// The two texts `parseArgumentList` reports for a malformed list, which
/// llvmkit had replaced with four per-site spellings — `'(' in function
/// declaration`, `'(' in function header`, `')' to close function
/// declaration`, `')' to close function header`.
#[test]
fn the_argument_list_delimiters_use_upstream_text() {
    assert_eq!(
        header_err("declare void @f[]\n"),
        "expected '(' in function argument list"
    );
    assert_eq!(
        header_err("define void @f[] {\nentry:\n  ret void\n}\n"),
        "expected '(' in function argument list"
    );
    assert_eq!(
        header_err("declare void @f(i32 %a\n"),
        "expected ')' at end of argument list"
    );
}

/// `parseFunctionHeader`'s redefinition arm. Upstream always creates a
/// **fresh** `Function`; only a forward reference is reused, so a repeated
/// `declare`, a repeated `define`, and a `declare` followed by a `define` are
/// all errors. llvmkit reused any function whose signature happened to match,
/// and accepted all three.
///
/// The two texts differ by namespace *and* by one `@`: a pre-existing
/// function is `invalid redefinition of function 'f'` (`M->getFunction`),
/// while any other named value is `redefinition of function '@f'`
/// (`M->getNamedValue`).
///
/// No `test/Assembler` fixture pins either — and none of the 500 both
/// declares and defines one function, which is the same fact from the other
/// side.
#[test]
fn a_function_redefinition_is_rejected() {
    let define = "define void @f() {\nentry:\n  ret void\n}\n";
    for src in [
        "declare void @f()\ndeclare void @f()\n".to_owned(),
        format!("{define}{define}"),
        format!("declare void @f()\n{define}"),
    ] {
        let src = src.as_str();
        assert_eq!(
            header_err(src),
            "invalid redefinition of function 'f'",
            "{src}"
        );
    }

    for src in [
        "@f = global i32 0\ndeclare void @f()\n",
        "@g = global i32 0\n@f = alias i32, ptr @g\ndeclare void @f()\n",
    ] {
        assert_eq!(header_err(src), "redefinition of function '@f'", "{src}");
    }
}

/// The case the redefinition arm must *not* catch: a function referenced
/// before it is defined. Upstream keeps it in `ForwardRefVals` and reuses the
/// placeholder; llvmkit keeps the provisional `Function` it minted at the
/// call site.
#[test]
fn a_forward_referenced_function_is_not_a_redefinition() {
    let mut m =
        llvmkit_ir::Module::dynamic("forward_referenced_function").expect("create test module");
    parse_into(
        "define void @g() {\nentry:\n  call void @f()\n  ret void\n}\n\
         define void @f() {\nentry:\n  ret void\n}\n",
        &mut m,
    );
    let printed = format!("{m}");
    assert!(printed.contains("define void @f()"), "{printed}");
    assert!(printed.contains("call void @f()"), "{printed}");
}

/// `parseFunctionHeader` runs its clause chain as a fixed **sequence** of
/// single `EatIfPresent` guards, so the order is contractual and each clause
/// appears at most once. llvmkit looped over them instead, accepting any
/// order and any number of repeats.
///
/// `align` is the interesting one: it is legal *before* `section` because the
/// attribute loop parses it and `parseFunctionHeader` then moves it to the
/// alignment field ("As a hack, we allow function alignment to be initially
/// parsed as an attribute…", upstream's own comment), and legal again after
/// `comdat` as the clause. llvmkit used to exclude `align` from the attribute
/// loop entirely, which is invisible while the chain is order-free.
#[test]
fn the_header_clause_chain_is_a_fixed_sequence() {
    // In order: accepted.
    let mut m = llvmkit_ir::Module::dynamic("clause_order_ok").expect("create test module");
    parse_into(
        "define void @f() section \"s\" align 8 gc \"g\" {\nentry:\n  ret void\n}\n",
        &mut m,
    );
    // `align` as an attribute, before `section`: also accepted, and it lands
    // in the alignment field rather than the attribute list.
    let mut m = llvmkit_ir::Module::dynamic("clause_order_align_attr").expect("create test module");
    parse_into(
        "define void @f() align 8 section \"s\" {\nentry:\n  ret void\n}\n",
        &mut m,
    );
    let printed = format!("{m}");
    assert!(printed.contains("section \"s\""), "{printed}");
    assert!(printed.contains("align 8"), "{printed}");

    // Out of order: `section` is looked for before `gc`, so the trailing
    // `section` is left over and fails against the body's `{`.
    assert_eq!(
        header_err("define void @f() gc \"g\" section \"s\" {\nentry:\n  ret void\n}\n"),
        "expected '{' in function body"
    );
    // And a clause may not repeat.
    assert_eq!(
        header_err("define void @f() section \"a\" section \"b\" {\nentry:\n  ret void\n}\n"),
        "expected '{' in function body"
    );
}

/// `if (FuncAttrs.contains(Attribute::Builtin))` in
/// `LLParser::parseFunctionHeader`, anchored at `BuiltinLoc` — which is why
/// upstream threads that location out of `parseFnAttributeValuePairs` at all.
///
/// The attribute itself is real: a *call site* may carry `builtin`, so the
/// rejection cannot live in the attribute loop.
#[test]
fn builtin_is_not_a_function_attribute() {
    for src in [
        "declare void @f() builtin\n",
        "define void @f() builtin {\nentry:\n  ret void\n}\n",
    ] {
        assert_eq!(
            header_err(src),
            "'builtin' attribute not valid on function",
            "{src}"
        );
    }

    // The call-site spelling stays legal.
    let mut m = llvmkit_ir::Module::dynamic("builtin_call_site").expect("create test module");
    parse_into(
        "declare void @g()\ndefine void @f() {\nentry:\n  call void @g() builtin\n  ret void\n}\n",
        &mut m,
    );
}

/// `if (PAL.hasParamAttr(0, Attribute::StructRet) && !RetType->isVoidTy())`,
/// reported at `RetTypeLoc`. Parameter **0** only, which is the whole rule.
#[test]
fn an_sret_first_argument_forces_a_void_return() {
    assert_eq!(
        header_err("declare i32 @f(ptr sret(i32) %p)\n"),
        "functions with 'sret' argument must return void"
    );

    // Void return: fine. `sret` on a later parameter: not this rule.
    let mut m = llvmkit_ir::Module::dynamic("sret_ok").expect("create test module");
    parse_into("declare void @f(ptr sret(i32) %p)\n", &mut m);
    let mut m = llvmkit_ir::Module::dynamic("sret_second_param").expect("create test module");
    parse_into("declare i32 @f(ptr %a, ptr sret(i32) %p)\n", &mut m);
}

/// `parseFunctionHeader`'s tail, reached only when `IsDefine` is false: a
/// `blockaddress` naming a function that turns out to be a *declaration* can
/// never be satisfied. Reported at the reference, not at the declaration.
#[test]
fn a_blockaddress_may_not_name_a_declaration() {
    assert_eq!(
        header_err("@a = global ptr blockaddress(@f, %bb)\ndeclare void @f()\n"),
        "cannot take blockaddress inside a declaration"
    );
}

/// The four texts `LLParser::parseFunctionBody` and `parseBasicBlock` own,
/// three of them ported from their upstream fixtures.
///
/// `function body requires at least one basic block` had no llvmkit
/// equivalent at all: its loop simply broke on `}`, so `define void @f() { }`
/// parsed as a body with zero blocks.
#[test]
fn the_function_body_frame_matches_upstream_text() {
    // `test/Assembler/align-param-attr-error1.ll` and
    // `test/Assembler/mustprogress-parse-error-2.ll` both pin the brace.
    for fixture in [
        include_bytes!(
            "fixtures/upstream/Assembler/align-param-attr-error1/align-param-attr-error1.ll"
        )
        .as_slice(),
        include_bytes!(
            "fixtures/upstream/Assembler/mustprogress-parse-error-2/mustprogress-parse-error-2.ll"
        )
        .as_slice(),
    ] {
        let mut m = llvmkit_ir::Module::dynamic("function_body_brace").expect("create test module");
        let err = Parser::new(fixture, m.layout_token())
            .expect("lexer primes")
            .parse_module()
            .expect_err("fixture is rejected")
            .to_string();
        assert_eq!(err, "expected '{' in function body");
    }

    // `test/Assembler/2004-03-30-UnclosedFunctionCrash.ll`
    let unclosed =
        include_bytes!("fixtures/upstream/Assembler/2004-03-30-UnclosedFunctionCrash/2004-03-30-UnclosedFunctionCrash.ll").as_slice();
    let mut m = llvmkit_ir::Module::dynamic("unclosed_function").expect("create test module");
    let err = Parser::new(unclosed, m.layout_token())
        .expect("lexer primes")
        .parse_module()
        .expect_err("fixture is rejected");
    assert_eq!(
        err.to_string(),
        "found end of file when expecting more instructions"
    );
    assert_eq!(reported_line_and_column(unclosed, &err), (6, 1));

    // `test/Assembler/2003-11-24-SymbolTableCrash.ll`. Note upstream spells
    // the name **without** a `%`, unlike its `redefinition of ...` family.
    let symbol_table_crash = include_bytes!(
        "fixtures/upstream/Assembler/2003-11-24-SymbolTableCrash/2003-11-24-SymbolTableCrash.ll"
    )
    .as_slice();
    let mut m = llvmkit_ir::Module::dynamic("symbol_table_crash").expect("create test module");
    let err = Parser::new(symbol_table_crash, m.layout_token())
        .expect("lexer primes")
        .parse_module()
        .expect_err("fixture is rejected");
    assert_eq!(
        err.to_string(),
        "multiple definition of local value named 'tmp.1'"
    );
    // Line 8 column 2 is the redefining `%tmp.1`, one tab in —
    // `parseBasicBlock`'s `NameLoc`, taken before the result name is stripped
    // and handed to `setInstName`, which raises this message. Neither
    // fixture's `CHECK` block carries a `<stdin>:LINE:COL:` pin, so the
    // position is **derived** from those two routines rather than read off
    // upstream's output; it is asserted here because comparing rendered text
    // alone is what let the anchor sit on `add` unnoticed.
    assert_eq!(reported_line_and_column(symbol_table_crash, &err), (8, 2));

    // No upstream fixture pins the empty body; the routine is the anchor.
    assert_eq!(
        header_err("define void @f() {\n}\n"),
        "function body requires at least one basic block"
    );
    assert_eq!(
        header_err("define void @f() {\nuselistorder ptr @f, { 1, 0 }\n}\n"),
        "function body requires at least one basic block"
    );
}

/// `parseFunctionBody`'s two loops are ordered: every basic block, *then*
/// every `uselistorder` directive. llvmkit ran one loop that accepted either
/// at any point, so a block after a directive parsed.
#[test]
fn uselistorder_directives_come_after_every_block() {
    let mut m = llvmkit_ir::Module::dynamic("uselistorder_placement").expect("create test module");
    parse_into(
        "define i32 @f(i32 %a) {\nentry:\n  %b = add i32 %a, %a\n  ret i32 %b\n\
         uselistorder i32 %a, { 1, 0 }\n}\n",
        &mut m,
    );

    // Once the directives start, the only things left are more directives or
    // the `}` — `parseUseListOrder`'s own `parseToken` reports the label, and
    // its payload is `expected uselistorder directive`. W8 recorded llvmkit as
    // already matching upstream here; it did not, and the invented
    // `expected 'uselistorder'` this line used to assert is what hid that.
    assert_eq!(
        header_err(
            "define i32 @f(i32 %a) {\nentry:\n  %b = add i32 %a, %a\n  ret i32 %b\n\
             uselistorder i32 %a, { 1, 0 }\nsecond:\n  ret i32 0\n}\n"
        ),
        "expected uselistorder directive"
    );
}

/// `PerFunctionState::defineBB` reaches a named block through
/// `getBB(Name, Loc)`, which is `getVal(Name, LabelTy, Loc)`, so blocks and
/// local values share one namespace: a label whose name is already taken by a
/// local cannot be created, and `defineBB` overwrites `getVal`'s
/// `'%x' is not a basic block` with `unable to create block named '<n>'` at
/// the same `Loc`.
///
/// llvmkit keeps blocks in a map of their own, so it used to create *both* —
/// a value `%x` and a block `%x` in the same function.
///
/// **Both of `getVal`'s tables reach the message**, and the second half was
/// missing until the `getVal` lookup was made one routine: `Val` comes from
/// `F.getValueSymbolTable()` *or* from `ForwardRefVals`, so a name held only
/// by a **pending forward reference** — never defined at all — collides just
/// as a defined one does. That case used to be accepted, and the function
/// then failed far away with `use of undefined value '%y'`.
///
/// No `test/Assembler` fixture pins either message or its column, so both
/// positions are **derived** from `defineBB`'s `Loc` argument, which
/// `parseBasicBlock` takes at the label token. They are asserted because
/// comparing rendered text alone cannot tell the two apart.
#[test]
fn a_block_may_not_take_a_local_value_name() {
    // `Val` from the function symbol table.
    assert_eq!(
        rejection_at(
            "define void @f() {\nentry:\n  %x = add i32 0, 0\n  ret void\nx:\n  ret void\n}\n"
        ),
        ("unable to create block named 'x'".to_owned(), (5, 1))
    );
    // `Val` from `ForwardRefVals`.
    assert_eq!(
        rejection_at(
            "define void @f() {\nentry:\n  %z = add i32 %y, 1\n  ret void\ny:\n  ret void\n}\n"
        ),
        ("unable to create block named 'y'".to_owned(), (5, 1))
    );
}

/// The numbered twin of [`a_block_may_not_take_a_local_value_name`], reached
/// through `getBB(unsigned ID, LocTy)`.
///
/// `defineBB` runs `checkValueID` before `getBB`, and `checkValueID` only
/// rejects `ID < NextID` — it says nothing about an id at or above `NextID`
/// that already carries a pending forward reference. So `%5` referenced as an
/// `i32` while `NumberedVals.getNext()` is still 1 leaves
/// `ForwardRefValIDs[5]` holding an `Argument(i32)`; the label `5:` clears
/// `checkValueID`, fails `checkValidVariableType` inside `getVal`, and
/// `defineBB` reports `unable to create block numbered '5'`.
///
/// The message was recorded as unreachable-upstream and therefore deliberately
/// absent from llvmkit. It is neither: the premise confused `checkValueID`'s
/// guard with `getVal`'s. No `test/Assembler` fixture reaches it, so the
/// position is derived from `defineBB`'s `Loc` as above.
#[test]
fn a_numbered_block_may_not_take_a_pending_local_value_slot() {
    assert_eq!(
        rejection_at(
            "define void @f() {\nentry:\n  %0 = add i32 %5, 1\n  ret void\n5:\n  ret void\n}\n"
        ),
        ("unable to create block numbered '5'".to_owned(), (5, 1))
    );
}

/// A numbered label may not re-use a slot, and the message is
/// `checkValueID`'s — not a redefinition.
///
/// `defineBB`'s numbered branch opens with
/// `P.checkValueID(Loc, "label", "", NumberedVals.getNext(), NameID)`, and a
/// re-used id is necessarily below `NumberedVals.getNext()`, so that guard is
/// what fires. llvmkit had a `defined_numbered_blocks` membership test in
/// front of it raising `redefinition of label '%1'`, a message
/// `LLParser.cpp` never emits — no `redefinition of` site in it takes a label
/// (`grep -n "redefinition of" lib/AsmParser/LLParser.cpp` at the vendored
/// tag `llvmorg-22.1.4` names only comdat, global, type, function and
/// argument).
///
/// `test/Assembler/skip-value-numbers-invalid.ll`'s `block_smaller_id` split
/// pins the same message for a *forward* backwards-slot and is driven by the
/// corpus manifest; this one covers the re-use shape, which no upstream
/// fixture writes, and pins the column that separates the definition site
/// from the reference site.
#[test]
fn a_re_used_numbered_label_is_a_backwards_slot() {
    assert_eq!(
        rejection_at("define void @f() {\n1:\n  br label %1\n1:\n  ret void\n}\n"),
        (
            "label expected to be numbered '2' or greater".to_owned(),
            (4, 1)
        )
    );
}

/// `label %x` is parsed by `parseTypeAndBasicBlock` -> `parseTypeAndValue` ->
/// `getVal(Name, LabelTy, Loc)`, so a *reference* to a name already bound to
/// a non-block local fails in `checkValidVariableType`'s `Ty->isLabelTy()`
/// arm — the un-overwritten half of the message
/// [`a_block_may_not_take_a_local_value_name`] sees.
///
/// llvmkit's block map was consulted alone here, so `br label %x` with `%x`
/// an `i32` result silently appended a *second* block and renamed it `x1`:
/// an accepts-invalid that printed IR upstream refuses to read. No upstream
/// fixture writes this shape; the routine is the anchor.
#[test]
fn a_label_reference_to_a_local_value_is_not_a_basic_block() {
    assert_eq!(
        rejection_at(
            "define void @f() {\nentry:\n  %x = add i32 0, 0\n  br label %x\nx:\n  ret void\n}\n"
        ),
        ("'%x' is not a basic block".to_owned(), (4, 12))
    );
}

/// `parseFunctionHeader`'s argument-naming loop: upstream sets each name and
/// notices when the symbol table renamed it. llvmkit installed the names
/// without checking, so the second `%x` silently won.
#[test]
fn a_repeated_argument_name_is_rejected() {
    for src in [
        "declare void @f(i32 %x, i32 %x)\n",
        "define void @f(i32 %x, i32 %x) {\nentry:\n  ret void\n}\n",
    ] {
        assert_eq!(header_err(src), "redefinition of argument '%x'", "{src}");
    }
}

/// `parseFunctionHeader`'s `tokError("expected function name")`. llvmkit
/// appended ` after return type`, which upstream never says.
///
/// Note what `declare void ()` is *not*: `parseType`'s suffix loop turns
/// `void (` into a function **type**, so that spelling is
/// `invalid function return type` — a function returning a function — and
/// never reaches the name check at all.
#[test]
fn a_missing_function_name_uses_upstream_text() {
    assert_eq!(header_err("declare void 42\n"), "expected function name");
    assert_eq!(
        header_err("declare void ()\n"),
        "invalid function return type"
    );
}

/// `LLParser::validateEndOfModule` runs its checks in a fixed sequence, and
/// **the sequence is observable**: a module with two unrelated defects reports
/// whichever one that routine reaches first. Its order is
///
/// 1. attribute-group merge (no diagnostic of its own)
/// 2. `ForwardRefBlockAddresses` — `expected function name in blockaddress`
/// 3. `dso_local_equivalent` resolution
/// 4. `NumberedTypes` then 5. `NamedTypes`
/// 6. `ForwardRefComdats`
/// 7. `ForwardRefVals` — intrinsic auto-declaration, then `use of undefined
///    value '@x'`
/// 8. `ForwardRefMDNodes` — `use of undefined metadata`
///
/// llvmkit ran these in an order of its own until wave 13: metadata second,
/// blockaddresses fourth, comdats eighth. Every pair below therefore reported
/// the *other* member before the reorder.
///
/// No single upstream `.ll` fixture pins the order — each fixture carries one
/// defect — so this is a rule anchor against the routine, not a port. The
/// individual messages are ported in `parser_module_level.rs`,
/// `parser_constants.rs` and `parser_types.rs`.
#[test]
fn end_of_module_checks_run_in_upstream_order() {
    // A dangling `blockaddress` (2) beats an undefined named type (5).
    //
    // Both operands are written in *global initializers*, which is the case
    // llvmkit could not reach until wave 13b: it used to defer such an
    // initializer and re-parse it from source at end of module, so the
    // leftover guards never saw what was in it.
    assert_eq!(
        header_err(concat!(
            "@g = global ptr blockaddress(@never_defined, %entry)\n",
            "@x = external global %never.defined.type\n",
        )),
        "expected function name in blockaddress"
    );

    // A dangling `dso_local_equivalent` (3) beats an undefined named type (5).
    assert_eq!(
        header_err(concat!(
            "@p = global ptr dso_local_equivalent @never_defined\n",
            "@x = external global %never.defined.type\n",
        )),
        "unknown function 'never_defined' referenced by dso_local_equivalent"
    );

    // The blockaddress step (2) beats the `dso_local_equivalent` step (3).
    assert_eq!(
        header_err(concat!(
            "@p = global ptr dso_local_equivalent @never_defined\n",
            "@g = global ptr blockaddress(@never_defined, %entry)\n",
        )),
        "expected function name in blockaddress"
    );

    // An undefined comdat (6) beats an undefined metadata node (8).
    assert_eq!(
        header_err(concat!(
            "@g = global i32 0, comdat($never_defined)\n",
            "!named = !{!7}\n",
        )),
        "use of undefined comdat '$never_defined'"
    );

    // An undefined comdat (6) beats the `ForwardRefVals` loop's intrinsic
    // branch (7). llvmkit used to raise `intrinsic can only be used as callee`
    // during `parseTopLevelEntities`, ahead of every step here, so this pair
    // reported the intrinsic.
    assert_eq!(
        header_err(concat!(
            "@c = global i32 0, comdat($never_defined)\n",
            "@g = global ptr @llvm.umax\n",
        )),
        "use of undefined comdat '$never_defined'"
    );

    // The intrinsic branch (7) beats an undefined metadata node (8).
    assert_eq!(
        header_err(concat!("@g = global ptr @llvm.umax\n", "!named = !{!7}\n",)),
        "intrinsic can only be used as callee"
    );

    // Within step 7, upstream's loop walks **every** `ForwardRefVals` entry
    // before the `use of undefined value` report, which reads
    // `ForwardRefVals.begin()` afterwards. So an intrinsic offender later in
    // key order still preempts an ordinary leftover earlier in it —
    // `aaa_undefined` sorts before `llvm.umax`.
    assert_eq!(
        header_err(concat!(
            "@a = global ptr @aaa_undefined\n",
            "@b = global ptr @llvm.umax\n",
        )),
        "intrinsic can only be used as callee"
    );
}

/// `LLParser::parseGlobal` and `LLParser::parseAliasOrIFunc` each claim a
/// forward reference to their own name **at the definition site**, with the
/// same three-branch block: take the `ForwardRefVals` entry and erase it, else
/// report `redefinition of global '@N'` if `M->getNamedValue(Name)` answers,
/// else nothing. The comparison that follows is anchored at the *definition's*
/// type — `TyLoc` for a global, `ExplicitTypeLoc` for an alias — not at the
/// reference.
///
/// **No upstream `.ll` pins the alias twin**: a search of `llvm/test` for
/// `of alias have different types` returns nothing, and `alias-redefinition.ll`
/// (a corpus row) pins only the redefinition half. The global twin *is*
/// pinned, by `test/Assembler/opaque-ptr-invalid-forward-ref-2.ll`, also a
/// corpus row. This is therefore a rule anchor against the two routines for
/// the parts no fixture reaches — the erase, and the alias wording.
#[test]
fn a_definition_claims_its_own_forward_reference() {
    // The erase: without it the `M->getNamedValue` guard keeps seeing the map
    // entry, and every later definition of a once-forward-referenced name
    // slips past the redefinition check into the builder.
    assert_eq!(
        header_err(concat!(
            "@r = global ptr @g\n",
            "@g = global i32 0\n",
            "@g = global i32 1\n",
        )),
        "redefinition of global '@g'"
    );

    // `M->getNamedValue` is the whole symbol table, so a `declare` and a
    // global under one name collide here rather than in the builder.
    assert_eq!(
        header_err(concat!("declare void @f()\n", "@f = global i32 0\n")),
        "redefinition of global '@f'"
    );

    // The alias twin of `forward reference and definition of global have
    // different types`, worded "alias" by upstream for the ifunc spelling too.
    assert_eq!(
        header_err(concat!(
            "@r = global ptr addrspace(1) @a\n",
            "@a = alias i32, ptr @g\n",
            "@g = global i32 0\n",
        )),
        "forward reference and definition of alias have different types"
    );
}

/// Mirrors the module-asm arm of `AssemblyWriter::printModule`, which opens
/// `if (!M->getModuleInlineAsm().empty()) { Out << '\n'; … }` — llvmkit had
/// the guard and the `do`/`while (!Asm.empty())` loop but not the leading
/// blank line.
///
/// **Anchored on the routine, not on a fixture**: FileCheck cannot pin a blank
/// line.
#[test]
fn module_asm_block_is_preceded_by_a_blank_line() {
    let mut m = module_new!("module_asm_blank").expect("fresh module");
    parse_into(
        "module asm \"first line\"\nmodule asm \"second line\"\n",
        &mut m,
    );
    let printed = format!("{m}");
    assert_eq!(
        printed,
        "; ModuleID = 'module_asm_blank'\n\
\n\
module asm \"first line\"\n\
module asm \"second line\"\n",
        "got:\n{printed}"
    );
}

/// Mirrors `AssemblyWriter::printModule`'s comdat loop:
///
/// ```text
/// if (!Comdats.empty()) Out << '\n';
/// for (const Comdat *C : Comdats) {
///   printComdat(C);
///   if (C != Comdats.back()) Out << '\n';
/// }
/// ```
///
/// `Comdat::print` already ends in `'\n'`, so the trailing guard puts a
/// **blank** line between consecutive comdats and none after the last.
/// llvmkit emitted the leading blank line and then ran the comdats together.
///
/// Both comdats here are referenced, by globals, in declaration order, so
/// this input says nothing about *which* comdats reach the loop or in what
/// order — [`the_comdat_block_is_first_use_order_over_functions_then_globals`]
/// is the test written to separate those.
///
/// **Anchored on the routine, not on a fixture**: FileCheck cannot pin a blank
/// line.
#[test]
fn consecutive_comdats_are_separated_by_a_blank_line() {
    let mut m = module_new!("comdat_separator").expect("fresh module");
    parse_into(
        "$a = comdat any\n\
$b = comdat largest\n\
@g = global i32 0, comdat($a)\n\
@h = global i32 0, comdat($b)\n",
        &mut m,
    );
    let printed = format!("{m}");
    assert_eq!(
        printed,
        "; ModuleID = 'comdat_separator'\n\
\n\
$a = comdat any\n\
\n\
$b = comdat largest\n\
\n\
@g = global i32 0, comdat($a)\n\
@h = global i32 0, comdat($b)\n",
        "got:\n{printed}"
    );
}

/// Ports `test/Assembler/addrspacecast-alias.ll` whole, including its single
/// `CHECK` line — its `RUN` is `llvm-as < %s | llvm-dis | FileCheck %s`, so the
/// printed bytes are the assertion.
///
/// Two halves of `parseAliasOrIFunc` meet here. Reading: an aliasee opening
/// with `bitcast` / `getelementptr` / `addrspacecast` / `inttoptr` goes through
/// a bare `parseValID` and types *itself* — "the bitcast dest type is not
/// present, it is implied by the dest type" — so no type precedes it. Printing:
/// `AssemblyWriter::printAlias` does `writeOperand(Aliasee,
/// !isa<ConstantExpr>(Aliasee))`, suppressing the leading type for exactly that
/// spelling, which is what makes the two halves round-trip.
#[test]
fn a_self_typed_addrspacecast_aliasee_round_trips() {
    let mut m = module_new!("addrspacecast_alias").expect("fresh module");
    parse_into(
        "@i = internal addrspace(1) global i8 42\n\
@ia = internal alias ptr addrspace(2), addrspacecast (ptr addrspace(1) @i to ptr addrspace(3))\n",
        &mut m,
    );
    let printed = format!("{m}");
    assert!(
        printed.contains(
            "@ia = internal alias ptr addrspace(2), addrspacecast (ptr addrspace(1) @i to ptr addrspace(3))"
        ),
        "got:\n{printed}"
    );
}

/// Ports the alias half of `test/Assembler/alias-use-list-order.ll`, whose
/// `RUN` line is `verify-uselistorder`.
///
/// Its `@alias.ref3` / `@alias.ref4` are self-typed `getelementptr` aliasees,
/// and its `@alias.ref1` / `@alias.ref2` embed a **forward reference to an
/// alias** inside a constant expression. The second half is the one that took
/// a second fix: resolving that forward reference RAUWs the placeholder inside
/// a uniqued constant, and llvmkit's guard there asked
/// `ValueKindData::Constant(_)` where upstream asks `isa<Constant>` — under
/// which every `GlobalValue`, alias included, qualifies.
#[test]
fn an_alias_forward_referenced_from_a_constant_expression_resolves() {
    let mut m = module_new!("alias_use_list_order").expect("fresh module");
    parse_into(
        "@global = global i32 0\n\
@alias.ref1 = global ptr getelementptr inbounds (i32, ptr @alias, i64 1)\n\
@alias.ref2 = global ptr getelementptr inbounds (i32, ptr @alias, i64 1)\n\
@alias = alias i32, ptr @global\n\
@alias.ref3 = alias i32, getelementptr inbounds (i32, ptr @alias, i64 1)\n\
@alias.ref4 = alias i32, getelementptr inbounds (i32, ptr @alias, i64 1)\n",
        &mut m,
    );
    let printed = format!("{m}");
    assert!(
        printed
            .contains("@alias.ref3 = alias i32, getelementptr inbounds (i32, ptr @alias, i64 1)"),
        "got:\n{printed}"
    );
    assert!(
        printed
            .contains("@alias.ref1 = global ptr getelementptr inbounds (i32, ptr @alias, i64 1)"),
        "got:\n{printed}"
    );
}

/// `LLParser::parseAliasOrIFunc` takes the pointer check and the address space
/// off the aliasee **value's** type, after the aliasee is read — never off a
/// type written ahead of it. An `ifunc` reaches the same branch as an alias.
///
/// No upstream fixture writes a self-typed resolver — `grep -ranE
/// '=[^=]*ifunc .*,\s*(bitcast|getelementptr|addrspacecast|inttoptr)'` over
/// `orig_cpp/llvm-project-llvmorg-22.1.4/llvm/test/Assembler` matches nothing,
/// and the closest, `ifunc-program-addrspace.ll`'s
/// `ifunc void (), ptr addrspacecast (…)`, opens on `ptr` and so takes the
/// TYPE VALUE branch. The oracle is the routine: its branch is on the first
/// token alone and says nothing about `IsAlias`.
#[test]
fn a_self_typed_ifunc_resolver_parses() {
    let mut m = module_new!("ifunc_self_typed_resolver").expect("fresh module");
    parse_into("@h = ifunc i32 (), inttoptr (i64 42 to ptr)\n", &mut m);
    let printed = format!("{m}");
    assert!(
        printed.contains("@h = ifunc i32 (), inttoptr (i64 42 to ptr)"),
        "got:\n{printed}"
    );
}
