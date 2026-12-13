//! Intrinsic parser tests.

use llvmkit_asmparser::{ll_parser::Parser, parse_error::ParseError};
use llvmkit_ir::Module;

fn parse_and_render(src: &str) -> String {
    let mut module = Module::dynamic("parser_intrinsics").expect("create test module");
    Parser::new(src.as_bytes(), module.layout_token())
        .expect("lexer primes")
        .parse_module()
        .expect("parser succeeds");
    format!("{module}")
}

fn parse_err(src: &str) -> ParseError {
    let mut module = Module::dynamic("parser_intrinsics_err").expect("create test module");
    Parser::new(src.as_bytes(), module.layout_token())
        .expect("lexer primes")
        .parse_module()
        .expect_err("parser rejects intrinsic misuse")
}

fn assert_expected_error(src: &str, expected: &str) {
    match parse_err(src) {
        ParseError::Expected {
            expected: actual, ..
        } => assert_eq!(actual, expected),
        other => panic!("unexpected error variant: {other:?}"),
    }
}

/// `LLParser::parseFunctionHeader` reads an unwritten `addrspace` as
/// `parseOptionalProgramAddrSpace`'s default, so in a `P1` module a plain
/// `declare @llvm.trap()` is in address space 1 and is no modifier. llvmkit's
/// intrinsic-declaration guard compared against a literal 0 and refused it, a
/// rejects-valid. llvmkit-specific regression: that guard is llvmkit's own
/// (`docs/divergences.md`, the `intrinsic declaration modifier` entry), and
/// upstream has no test of a non-zero program address space on an intrinsic.
#[test]
fn a_default_intrinsic_declaration_takes_the_program_address_space() {
    let text = parse_and_render(
        "target datalayout = \"P1\"\n\
         declare void @llvm.trap()\n",
    );
    assert!(
        text.contains("declare void @llvm.trap() addrspace(1)"),
        "{text}"
    );
}

/// Mirrors `llvm/include/llvm/IR/Intrinsics.td::int_lifetime_start` and
/// `llvm/lib/AsmParser/LLParser.cpp::LLParser::parseCall`: known direct
/// intrinsic callees may be declared from the callsite.
///
/// The printed spelling is `test/Assembler/auto_upgrade_intrinsics.ll`'s own
/// `CHECK: declare void @llvm.lifetime.start.p0(ptr captures(none))`, taken
/// off a `llvm-as | llvm-dis` RUN line and therefore `AsmWriter`'s bytes:
/// `IntrinsicEmitter.cpp` emits the `.td` `NoCapture` marker as
/// `Attribute::getWithCaptureInfo(C, CaptureInfo::none())`, and LLVM 22 has no
/// `Attribute::NoCapture` to emit instead. This assertion used to read
/// `ptr nocapture %0`, which is not text `llvm-dis` can produce.
///
/// The trailing `%0` on a `declare` is divergence D14, not part of what this
/// test is about.
#[test]
fn known_intrinsic_auto_declares_direct_callee() {
    let text = parse_and_render(
        "define void @f(ptr %p) {\nentry:\n  call void @llvm.lifetime.start.p0(ptr %p)\n  ret void\n}\n",
    );
    assert!(
        text.contains("declare void @llvm.lifetime.start.p0(ptr captures(none) %0)"),
        "AsmWriter output: {text}"
    );
    let reparsed = parse_and_render(&text);
    assert!(reparsed.contains("declare void @llvm.lifetime.start.p0(ptr captures(none) %0)"));
}

/// A declaration of a vector `llvm.scmp` parses. Upstream's `LLParser` takes it
/// like any declaration, and `test/Verifier/intrinsic-cmp.ll` calls vector
/// `llvm.scmp` overloads. llvmkit refused it ("intrinsic signature mismatch"):
/// building the intrinsic's `Range<RetIndex, -1, 2>` attribute asked for a
/// scalar integer result, where `getIntrinsicArgAttributeSet` uses
/// `ArgType->getScalarSizeInBits()`. llvmkit-specific regression; positive
/// control: the scalar overload parses too.
#[test]
fn a_vector_scmp_declaration_parses() {
    let text = parse_and_render(concat!(
        "declare i8 @llvm.scmp.i8.i32(i32, i32)\n",
        "declare <4 x i8> @llvm.scmp.v4i8.v4i32(<4 x i32>, <4 x i32>)\n",
    ));
    assert!(
        text.contains("@llvm.scmp.i8.i32("),
        "AsmWriter output: {text}"
    );
    assert!(
        text.contains("<4 x i8> @llvm.scmp.v4i8.v4i32("),
        "AsmWriter output: {text}"
    );
}

/// Mirrors `llvm/lib/IR/Verifier.cpp` intrinsic validation: unknown `llvm.*`
/// names are rejected rather than modeled as ordinary functions.
#[test]
fn unknown_intrinsic_is_rejected() {
    let err = parse_err(
        "define void @f() {\nentry:\n  call void @llvm.not.a.real.intrinsic()\n  ret void\n}\n",
    );
    match err {
        ParseError::Expected { expected, .. } => assert_eq!(expected, "unknown intrinsic"),
        other => panic!("unexpected error variant: {other:?}"),
    }
}

/// Mirrors `LLParser::parseDeclare` and intrinsic validation: unknown direct
/// `llvm.*` declarations are rejected rather than modeled as ordinary
/// functions.
#[test]
fn unknown_intrinsic_declaration_is_rejected() {
    let err = parse_err("declare void @llvm.not.a.real.intrinsic()\n");
    match err {
        ParseError::Expected { expected, .. } => assert_eq!(expected, "unknown intrinsic"),
        other => panic!("unexpected error variant: {other:?}"),
    }
}

/// Mirrors `LLParser::validateEndOfModule`'s `ForwardRefVals` loop: an
/// `llvm.`-prefixed name the module never declares is auto-declared from its
/// call sites, and a use that is not one is
/// `intrinsic can only be used as callee`.
///
/// `@llvm.lifetime.start.p0` here is *undeclared*, which is what puts it in
/// `ForwardRefVals` and reaches that loop. The declared spelling is the other
/// half of the same rule and belongs to the Verifier —
/// [`upstream_intrinsic_addr_taken_fixture_messages_match`].
#[test]
fn intrinsic_non_callee_use_is_rejected() {
    let err = parse_err("@p = global ptr @llvm.lifetime.start.p0\n");
    assert!(matches!(err, ParseError::Message { .. }));
    assert_eq!(err.to_string(), "intrinsic can only be used as callee");

    // `no_cfi` is the one spelling where llvmkit's placeholder has no uses at
    // all: `parse_no_cfi_constant` registers the referent in
    // `forward_ref_globals` and builds the `NoCFIValue` over a second,
    // separate stand-in. Upstream has one placeholder, and the `NoCFIValue`
    // wrapping it is a non-`CallBase` user — an offender — so the empty edge
    // list answers the same way. It used to fall through to
    // `use of undefined value`.
    assert_eq!(
        parse_err("@p = global ptr no_cfi @llvm.lifetime.start.p0\n").to_string(),
        "intrinsic can only be used as callee"
    );
}

/// `test/Verifier/intrinsic-addr-taken.ll`, vendored verbatim at
/// `tests/fixtures/upstream/Verifier/intrinsic-addr-taken.ll`.
///
/// Upstream's `RUN` line is `not llvm-as`, and both `CHECK` lines are the same
/// `Verifier::visitFunction` diagnostic: an `llvm.`-prefixed function named
/// anywhere but the callee position of a direct call fails
/// `Function::hasAddressTaken` and is
/// `Invalid user of intrinsic instruction!`. The `.ll` **parses** — the
/// declaration retires the forward reference before `validateEndOfModule`
/// runs, so nothing reaches its `intrinsic can only be used as callee`.
///
/// **Partial in one named place; nothing is trimmed and both halves are
/// asserted.** The fixture's second declaration,
/// `declare i32 @llvm.my.custom.intrinsic()`, is an unknown `llvm.`-prefixed
/// name, which llvmkit's parser rejects where `LLParser::parseFunctionHeader`
/// keeps it — gap **G3** in `docs/fixture-coverage.md`. The whole file is
/// therefore asserted as that parse rejection, and the `@g1` half — the one
/// llvmkit's model can express — is driven on its own for the verifier text,
/// which is read out of the fixture's own `CHECK` line rather than repeated
/// here.
#[test]
fn upstream_intrinsic_addr_taken_fixture_messages_match() {
    const FIXTURE: &str = include_str!("fixtures/upstream/Verifier/intrinsic-addr-taken.ll");

    let expected = FIXTURE
        .lines()
        .find_map(|line| line.trim().strip_prefix("; CHECK:"))
        .map(str::trim)
        .expect("the fixture carries a `; CHECK:` directive");

    // G3: the whole file stops on the unknown `llvm.` declaration.
    let err = parse_err(FIXTURE);
    assert_eq!(err.to_string(), "expected unknown intrinsic");

    // The `@g1` half, whose two lines are copied out of the fixture.
    let g1: String = FIXTURE
        .lines()
        .filter(|line| !line.contains("my.custom.intrinsic") && !line.trim().starts_with(';'))
        .collect::<Vec<_>>()
        .join("\n");
    let mut module = Module::dynamic("intrinsic_addr_taken").expect("create test module");
    Parser::new(g1.as_bytes(), module.layout_token())
        .expect("lexer primes")
        .parse_module()
        .unwrap_or_else(|e| panic!("upstream's llvm-as parses this: {e}\n{g1}"));
    let message = match module.verify_borrowed() {
        Err(llvmkit_ir::IrError::VerifierFailure { message, .. }) => message,
        other => panic!("expected a verifier failure, got {other:?}"),
    };
    assert!(
        message.contains(expected),
        "{message:?} does not contain {expected:?}"
    );
}

/// Mirrors `llvm/include/llvm/IR/Intrinsics.td::int_lifetime_start`: direct
/// intrinsic calls must match the canonical signature.
#[test]
fn intrinsic_signature_mismatch_is_rejected() {
    let err = parse_err(
        "define void @f(ptr %p) {\nentry:\n  call void @llvm.lifetime.start.p0(i32 4, ptr %p)\n  ret void\n}\n",
    );
    match err {
        ParseError::Expected { expected, .. } => {
            assert_eq!(expected, "intrinsic signature mismatch")
        }
        other => panic!("unexpected error variant: {other:?}"),
    }
}

/// Mirrors `Intrinsics.td::int_bswap` and verifier intrinsic declaration
/// checks: generated direct declarations must match the canonical signature.
#[test]
fn intrinsic_declaration_signature_mismatch_is_rejected() {
    let err = parse_err("declare i64 @llvm.bswap.i32(i32 %x)\n");
    match err {
        ParseError::Expected { expected, .. } => {
            assert_eq!(expected, "intrinsic signature mismatch")
        }
        other => panic!("unexpected error variant: {other:?}"),
    }
}

/// Mirrors `llvm/include/llvm/IR/Intrinsics.td` definitions for `int_assume`,
/// bit manipulation, saturation arithmetic, min/max, `int_vector_reduce_add`,
/// `int_ptrmask`, and `int_vscale`: represented direct callees auto-declare
/// with the canonical overloaded signature.
#[test]
fn represented_intrinsics_auto_declare_canonical_signatures() {
    let text = parse_and_render(
        "define void @f(i32 %x, i32 %y, i1 %b, <4 x i32> %v, ptr %p) {\nentry:\n  call void @llvm.assume(i1 %b)\n  call i32 @llvm.abs.i32(i32 %x, i1 %b)\n  call i32 @llvm.bswap.i32(i32 %x)\n  call i32 @llvm.bitreverse.i32(i32 %x)\n  call i32 @llvm.ctlz.i32(i32 %x, i1 %b)\n  call i32 @llvm.cttz.i32(i32 %x, i1 %b)\n  call i32 @llvm.ctpop.i32(i32 %x)\n  call i32 @llvm.fshl.i32(i32 %x, i32 %y, i32 %x)\n  call i32 @llvm.fshr.i32(i32 %x, i32 %y, i32 %x)\n  call i32 @llvm.umax.i32(i32 %x, i32 %y)\n  call i32 @llvm.umin.i32(i32 %x, i32 %y)\n  call i32 @llvm.smax.i32(i32 %x, i32 %y)\n  call i32 @llvm.smin.i32(i32 %x, i32 %y)\n  call i32 @llvm.uadd.sat.i32(i32 %x, i32 %y)\n  call i32 @llvm.usub.sat.i32(i32 %x, i32 %y)\n  call i32 @llvm.sadd.sat.i32(i32 %x, i32 %y)\n  call i32 @llvm.ssub.sat.i32(i32 %x, i32 %y)\n  call <4 x i32> @llvm.ctpop.v4i32(<4 x i32> %v)\n  call <4 x i32> @llvm.uadd.sat.v4i32(<4 x i32> %v, <4 x i32> %v)\n  call i32 @llvm.vector.reduce.add.v4i32(<4 x i32> %v)\n  call ptr @llvm.ptrmask.p0.i64(ptr %p, i64 7)\n  call i32 @llvm.vscale.i32()\n  ret void\n}\n",
    );

    for declaration in [
        "declare void @llvm.assume(i1 noundef %0)",
        "declare i32 @llvm.abs.i32(i32 %0, i1 immarg %1)",
        "declare i32 @llvm.bswap.i32(i32 %0)",
        "declare i32 @llvm.bitreverse.i32(i32 %0)",
        "declare i32 @llvm.ctlz.i32(i32 %0, i1 immarg %1)",
        "declare i32 @llvm.cttz.i32(i32 %0, i1 immarg %1)",
        "declare i32 @llvm.ctpop.i32(i32 %0)",
        "declare i32 @llvm.fshl.i32(i32 %0, i32 %1, i32 %2)",
        "declare i32 @llvm.fshr.i32(i32 %0, i32 %1, i32 %2)",
        "declare i32 @llvm.umax.i32(i32 %0, i32 %1)",
        "declare i32 @llvm.umin.i32(i32 %0, i32 %1)",
        "declare i32 @llvm.smax.i32(i32 %0, i32 %1)",
        "declare i32 @llvm.smin.i32(i32 %0, i32 %1)",
        "declare i32 @llvm.uadd.sat.i32(i32 %0, i32 %1)",
        "declare i32 @llvm.usub.sat.i32(i32 %0, i32 %1)",
        "declare i32 @llvm.sadd.sat.i32(i32 %0, i32 %1)",
        "declare i32 @llvm.ssub.sat.i32(i32 %0, i32 %1)",
        "declare <4 x i32> @llvm.ctpop.v4i32(<4 x i32> %0)",
        "declare <4 x i32> @llvm.uadd.sat.v4i32(<4 x i32> %0, <4 x i32> %1)",
        "declare i32 @llvm.vector.reduce.add.v4i32(<4 x i32> %0)",
        "declare ptr @llvm.ptrmask.p0.i64(ptr %0, i64 %1)",
        "declare i32 @llvm.vscale.i32()",
    ] {
        assert!(
            text.contains(declaration),
            "missing `{declaration}` in:\n{text}"
        );
    }
}

/// Mirrors `Intrinsics.td::int_acos` and `LLParser::parseCall`: generated
/// overloaded intrinsic callees auto-declare with the type encoded in the name.
#[test]
fn generated_float_intrinsic_auto_declares_canonical_signature() {
    let text = parse_and_render(
        "define float @f(float %x) {\nentry:\n  %r = call float @llvm.acos.f32(float %x)\n  ret float %r\n}\n",
    );

    assert!(
        text.contains("declare float @llvm.acos.f32(float %0)"),
        "{text}"
    );
}

/// Mirrors `IntrinsicsAMDGPU.td::int_amdgcn_kill`: target-prefixed generated
/// intrinsic names use the target subtable and canonical declaration path.
#[test]
fn target_intrinsic_auto_declares_canonical_signature() {
    let text = parse_and_render(
        "define void @f(i1 %c) {\nentry:\n  call void @llvm.amdgcn.kill(i1 %c)\n  ret void\n}\n",
    );

    assert!(
        text.contains("declare void @llvm.amdgcn.kill(i1 %0)"),
        "{text}"
    );
}

/// Mirrors `llvm/include/llvm/IR/Intrinsics.td` definitions for memory
/// intrinsics and `int_expect`: canonical overloaded names auto-declare and
/// round-trip through the generated intrinsic declaration path.
#[test]
fn canonical_memory_and_expect_intrinsics_auto_declare() {
    let called = parse_and_render(
        "define i32 @f(ptr %dst, ptr %src, i64 %n, i32 %x) {\nentry:\n  call void @llvm.memcpy.p0.p0.i64(ptr %dst, ptr %src, i64 %n, i1 false)\n  call void @llvm.memmove.p0.p0.i64(ptr %dst, ptr %src, i64 %n, i1 false)\n  call void @llvm.memset.p0.i64(ptr %dst, i8 0, i64 %n, i1 false)\n  %expected = call i32 @llvm.expect.i32(i32 %x, i32 7)\n  ret i32 %expected\n}\n",
    );
    let declared = parse_and_render(
        "declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1)\n\
         declare void @llvm.memmove.p0.p0.i64(ptr, ptr, i64, i1)\n\
         declare void @llvm.memset.p0.i64(ptr, i8, i64, i1)\n\
         declare i32 @llvm.expect.i32(i32, i32)\n",
    );

    for rendered in [&called, &declared] {
        for declaration in [
            "declare void @llvm.memcpy.p0.p0.i64(",
            "declare void @llvm.memmove.p0.p0.i64(",
            "declare void @llvm.memset.p0.i64(",
            "declare i32 @llvm.expect.i32(",
        ] {
            assert!(
                rendered.contains(declaration),
                "missing `{declaration}` in:\n{rendered}"
            );
        }
    }
}

/// Mirrors `llvm/lib/IR/Intrinsics.cpp::matchIntrinsicSignature`: old
/// noncanonical overloaded spellings, bare overloaded names, and wrong
/// signatures are rejected instead of becoming ordinary declarations.
#[test]
fn noncanonical_memory_expect_and_target_intrinsics_are_rejected() {
    for src in [
        "declare void @llvm.memcpy.p0.p0(ptr, ptr, i64, i1)\n",
        "declare void @llvm.memmove.p0.p0(ptr, ptr, i64, i1)\n",
        "declare void @llvm.memset.p0(ptr, i8, i64, i1)\n",
        "declare void @llvm.memcpy(ptr, ptr, i64, i1)\n",
        "declare void @llvm.memmove(ptr, ptr, i64, i1)\n",
        "declare void @llvm.memset(ptr, i8, i64, i1)\n",
        "declare i32 @llvm.expect(i32, i32)\n",
        "declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i32, i1)\n",
        "declare void @llvm.memmove.p0.p0.i64(ptr, i32, i64, i1)\n",
        "declare void @llvm.memset.p0.i64(ptr, i32, i64, i1)\n",
        "declare i64 @llvm.expect.i32(i32, i32)\n",
        "declare void @llvm.amdgcn.kill(i32)\n",
    ] {
        assert_expected_error(src, "intrinsic signature mismatch");
    }
}

/// Mirrors `llvm/lib/AsmParser/LLParser.cpp::LLParser::parseDeclare` and
/// `llvm/lib/IR/Verifier.cpp::visitFunction`: canonical function attributes
/// may be supplied through an attribute group while preserving the generated
/// intrinsic declaration.
///
/// The printed order is `AttributeImpl::cmp`'s, which is where `addAttributeImpl`'s
/// `lower_bound` puts every attribute. `test/Assembler/amdgcn-intrinsic-attributes.ll`
/// supplies it as ground truth off an `llvm-as | llvm-dis` RUN line:
/// `CHECK: attributes #1 = { nocallback nofree nosync nounwind speculatable
/// willreturn memory(none) }`. The three tests here spell the same list with
/// LLVM 22's `nocreateundeforpoison` in its enum-order slot, between
/// `nocallback` and `nofree`. They used to assert the intrinsic table's own
/// emission order, which is not an order `llvm-dis` can print.
#[test]
fn intrinsic_declaration_accepts_matching_function_attr_group() {
    let text = parse_and_render(
        "attributes #0 = { nounwind nocallback nosync nofree willreturn speculatable nocreateundeforpoison memory(none) }\ndeclare i32 @llvm.bswap.i32(i32 %x) #0\n",
    );

    assert!(
        text.contains("declare i32 @llvm.bswap.i32(i32 %x) nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)"),
        "{text}"
    );
}

/// Mirrors `llvm/lib/AsmParser/LLParser.cpp::LLParser::parseDeclare` and
/// `llvm/lib/IR/Verifier.cpp::visitFunction`: inline generated attributes may
/// be supplied alone or duplicate a matching resolved group.
#[test]
fn intrinsic_declaration_accepts_inline_generated_attr_with_matching_group() {
    let expected = "declare i32 @llvm.bswap.i32(i32 %x) nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)";
    let inline = parse_and_render("declare i32 @llvm.bswap.i32(i32 %x) nounwind\n");
    let grouped = parse_and_render(
        "attributes #0 = { nounwind nocallback nosync nofree willreturn speculatable nocreateundeforpoison memory(none) }\ndeclare i32 @llvm.bswap.i32(i32 %x) nounwind #0\n",
    );

    assert!(inline.contains(expected), "{inline}");
    assert!(grouped.contains(expected), "{grouped}");
}

/// Mirrors `LLParser::parseDeclare`: a declaration may spell only a subset of
/// generated function attributes; accepted intrinsic declarations still
/// canonicalize to the generated attribute set.
#[test]
fn intrinsic_declaration_accepts_partial_function_attr_group() {
    let text =
        parse_and_render("attributes #0 = { nounwind }\ndeclare i32 @llvm.bswap.i32(i32 %x) #0\n");

    assert!(
        text.contains("declare i32 @llvm.bswap.i32(i32 %x) nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)"),
        "{text}"
    );
}

/// Mirrors `LLParser::parseDeclare`: declaration attributes outside the
/// generated intrinsic attribute set are rejected instead of being dropped
/// while the declaration is canonicalized.
#[test]
fn intrinsic_declaration_rejects_extra_function_attr_group() {
    for src in [
        "attributes #0 = { nounwind noinline }\ndeclare i32 @llvm.bswap.i32(i32 %x) #0\n",
        "declare i32 @llvm.bswap.i32(i32 %x) noinline\n",
    ] {
        assert_expected_error(src, "intrinsic declaration attribute mismatch");
    }
}

/// Mirrors `LLParser::parseDeclare`: declaration modifiers outside the
/// canonical generated intrinsic declaration are rejected immediately instead
/// of being dropped while the declaration is canonicalized.
#[test]
fn intrinsic_declaration_rejects_noncanonical_suffix_modifier() {
    for src in [
        "declare void @llvm.assume(i1 noundef %x) section \"intr\"\n",
        "declare void @llvm.assume(i1 noundef %x) partition \"intr\"\n",
        "$intr = comdat any\ndeclare void @llvm.assume(i1 noundef %x) comdat($intr)\n",
        "declare void @llvm.assume(i1 noundef %x) align 4\n",
        "declare void @llvm.assume(i1 noundef %x) gc \"statepoint-example\"\n",
        "@g = global i32 0\ndeclare void @llvm.assume(i1 noundef %x) prefix ptr @g\n",
        "@g = global i32 0\ndeclare void @llvm.assume(i1 noundef %x) prologue ptr @g\n",
        "@g = global i32 0\ndeclare void @llvm.assume(i1 noundef %x) personality ptr @g\n",
        "declare void @llvm.assume(i1 noundef %x) unnamed_addr\n",
        "declare void @llvm.assume(i1 noundef %x) addrspace(1)\n",
        "declare fastcc void @llvm.assume(i1 noundef %x)\n",
    ] {
        assert_expected_error(src, "intrinsic declaration modifier");
    }
}

/// A *trailing* `!dbg` on a declaration is not an intrinsic-modifier problem
/// at all — it is not a declaration clause in the first place.
///
/// `LLParser::parseDeclare` reads a declaration's attachments **before** the
/// header and `parseOptionalFunctionMetadata` is a `parseDefine`-only step,
/// so `declare void @f() !dbg !0` leaves the `!dbg` at top level, where
/// `parseNamedMetadata` demands the `=` of a `!name = !{...}` definition.
/// llvmkit used to accept the trailing form on both paths, because its
/// clause loop carried a `MetadataVar` arm.
#[test]
fn a_declaration_takes_its_metadata_before_the_header() {
    // Leading is the legal spelling, on an ordinary function and on an
    // intrinsic alike.
    let text = parse_and_render("!0 = !{}\ndeclare !dbg !0 void @f()\n");
    assert!(text.contains("declare !dbg !0 void @f()"), "{text}");

    assert_eq!(
        parse_err("!0 = !{}\ndeclare void @f() !dbg !0\n").to_string(),
        "expected '=' here"
    );
    assert_eq!(
        parse_err("!0 = !{}\ndeclare void @llvm.assume(i1 noundef %x) !dbg !0\n").to_string(),
        "expected '=' here"
    );
}

/// Mirrors `IntrinsicsDirectX.td::int_dx_resource_handlefrombinding`: target
/// extension overload suffixes parse back into canonical generated
/// declarations.
#[test]
fn target_extension_intrinsic_auto_declares_canonical_signature() {
    let text = parse_and_render(
        "define target(\"dx.Resource\") @f(ptr %non_uniform) {\nentry:\n  %r = call target(\"dx.Resource\") @llvm.dx.resource.handlefrombinding.tdx.Resourcet(i32 0, i32 0, i32 0, i32 0, ptr %non_uniform)\n  ret target(\"dx.Resource\") %r\n}\n",
    );

    assert!(
        text.contains("declare target(\"dx.Resource\") @llvm.dx.resource.handlefrombinding.tdx.Resourcet(i32 %0, i32 %1, i32 %2, i32 %3, ptr %4)"),
        "{text}"
    );
}

/// Mirrors `Verifier::visitIntrinsicCall`: generated overloaded intrinsic
/// names reject signatures whose type suffix does not satisfy the IIT kind.
#[test]
fn generated_float_intrinsic_signature_mismatch_is_rejected() {
    let err = parse_err(
        "define i32 @f(i32 %x) {\nentry:\n  %r = call i32 @llvm.acos.i32(i32 %x)\n  ret i32 %r\n}\n",
    );
    match err {
        ParseError::Expected { expected, .. } => {
            assert_eq!(expected, "intrinsic signature mismatch")
        }
        other => panic!("unexpected error variant: {other:?}"),
    }
}

/// Port of `llvm/test/Bitcode/compatibility.ll`: `llvm.readcyclecounter`
/// declares as `i64 ()` and round-trips a direct call.
#[test]
fn readcyclecounter_intrinsic_round_trips() {
    let text = parse_and_render(
        "declare i64 @llvm.readcyclecounter()\n\ndefine i64 @test_readcyclecounter() {\nentry:\n  %0 = call i64 @llvm.readcyclecounter()\n  ret i64 %0\n}\n",
    );

    assert!(
        text.contains("declare i64 @llvm.readcyclecounter()"),
        "{text}"
    );
    assert!(text.contains("call i64 @llvm.readcyclecounter()"), "{text}");
}

/// Mirrors `llvm/lib/IR/Verifier.cpp` intrinsic signature validation: every
/// represented intrinsic family rejects call-site signatures that disagree
/// with the overloaded name's canonical type.
#[test]
fn represented_intrinsic_signature_mismatches_are_rejected() {
    for src in [
        "define void @f(i32 %x) {\nentry:\n  call void @llvm.assume(i32 %x)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i64 @llvm.abs.i32(i32 %x, i1 false)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i64 @llvm.bswap.i32(i32 %x)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i64 @llvm.bitreverse.i32(i32 %x)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i32 @llvm.ctlz.i32(i32 %x, i32 0)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i32 @llvm.cttz.i32(i32 %x, i32 0)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i64 @llvm.ctpop.i32(i32 %x)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i32 @llvm.fshl.i32(i32 %x, i32 %x)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i32 @llvm.fshr.i32(i32 %x, i32 %x)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i64 @llvm.umax.i32(i32 %x, i32 %x)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i64 @llvm.umin.i32(i32 %x, i32 %x)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i64 @llvm.smax.i32(i32 %x, i32 %x)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i64 @llvm.smin.i32(i32 %x, i32 %x)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i64 @llvm.uadd.sat.i32(i32 %x, i32 %x)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i64 @llvm.usub.sat.i32(i32 %x, i32 %x)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i64 @llvm.sadd.sat.i32(i32 %x, i32 %x)\n  ret void\n}\n",
        "define void @f(i32 %x) {\nentry:\n  call i64 @llvm.ssub.sat.i32(i32 %x, i32 %x)\n  ret void\n}\n",
        "define void @f(<4 x i32> %v) {\nentry:\n  call i64 @llvm.vector.reduce.add.v4i32(<4 x i32> %v)\n  ret void\n}\n",
        "define void @f(ptr %p) {\nentry:\n  call ptr @llvm.ptrmask.p0.i64(ptr %p, i32 7)\n  ret void\n}\n",
        "define void @f() {\nentry:\n  call i64 @llvm.vscale.i32()\n  ret void\n}\n",
    ] {
        let err = parse_err(src);
        match err {
            ParseError::Expected { expected, .. } => {
                assert_eq!(expected, "intrinsic signature mismatch")
            }
            other => panic!("unexpected error variant: {other:?}"),
        }
    }
}

/// Mirrors `LLParser::parseType`: target-extension type parameters must
/// precede integer parameters, even when the legacy typed-pointer lookahead is
/// considering a trailing `*`.
#[test]
fn target_extension_type_rejects_type_parameter_after_integer_parameter_before_pointer_suffix() {
    let err = parse_err("declare void @f(target(\"dx.Resource\", 1, i32)* %p)\n");
    assert_eq!(err.to_string(), "expected uint32 param");
}
