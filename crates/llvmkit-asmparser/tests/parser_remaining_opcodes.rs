//! Parser integration tests for remaining S3.2 opcodes.
//!
//! Each `#[test]` mirrors a constructive `.ll` fixture or unit-test case
//! from upstream LLVM. Citations live in `UPSTREAM.md`.

use llvmkit_asmparser::ll_parser::Parser;
use llvmkit_ir::Module;

fn parse_fixture(src: &[u8]) -> String {
    let mut module = Module::dynamic("test").expect("create test module");
    let _ = Parser::new(src, module.layout_token())
        .expect("parse constructor")
        .parse_module()
        .expect("parse succeeded");
    format!("{module}")
}

fn assert_check_lines(text: &str, check_lines: &[&str]) {
    let mut offset = 0;
    for expected in check_lines {
        let tail = &text[offset..];
        let found = tail.find(expected).unwrap_or_else(|| {
            panic!("missing upstream CHECK line `{expected}` after byte {offset}; got:\n{text}")
        });
        offset += found + expected.len();
    }
}

// ── Cast ops ─────────────────────────────────────────────────────────────────

/// `bitcast` parser coverage from `test/Assembler/2006-12-09-Cast-To-Bool.ll`.
#[test]
fn bitcast_round_trips() {
    const FIXTURE: &[u8] = include_bytes!(
        "fixtures/upstream/Assembler/2006-12-09-Cast-To-Bool/bitcast_round_trips.ll"
    );

    let text = parse_fixture(FIXTURE);
    assert_check_lines(&text, &["bitcast"]);
}

/// `fptrunc double %src to float` from `test/Bitcode/conversionInstructions.3.2.ll`.
#[test]
fn fptrunc_round_trips() {
    const FIXTURE: &[u8] = include_bytes!(
        "fixtures/upstream/Assembler/conversionInstructions.3.2/fptrunc_round_trips.ll"
    );

    let text = parse_fixture(FIXTURE);
    assert_check_lines(&text, &["%res1 = fptrunc double %src to float"]);
}

/// `fpext float %src to double` from `test/Bitcode/conversionInstructions.3.2.ll`.
#[test]
fn fpext_round_trips() {
    const FIXTURE: &[u8] = include_bytes!(
        "fixtures/upstream/Assembler/conversionInstructions.3.2/fpext_round_trips.ll"
    );

    let text = parse_fixture(FIXTURE);
    assert_check_lines(&text, &["%res1 = fpext float %src to double"]);
}

// ── Vector ops ────────────────────────────────────────────────────────────────

/// `extractelement` parser coverage from `test/Bitcode/vectorInstructions.3.2.ll`.
#[test]
fn extractelement_round_trips() {
    const FIXTURE: &[u8] = include_bytes!(
        "fixtures/upstream/Assembler/vectorInstructions.3.2/extractelement_round_trips.ll"
    );

    let text = parse_fixture(FIXTURE);
    assert_check_lines(&text, &["%res1 = extractelement <2 x i8> %x1, i32 0"]);
}

/// `insertelement` parser coverage from `test/Bitcode/vectorInstructions.3.2.ll`.
#[test]
fn insertelement_round_trips() {
    const FIXTURE: &[u8] = include_bytes!(
        "fixtures/upstream/Assembler/vectorInstructions.3.2/insertelement_round_trips.ll"
    );

    let text = parse_fixture(FIXTURE);
    assert_check_lines(&text, &["%res1 = insertelement <2 x i8> %x1, i8 0, i32 0"]);
}

/// `shufflevector` parser coverage from `test/Bitcode/vectorInstructions.3.2.ll`.
#[test]
fn shufflevector_round_trips() {
    const FIXTURE: &[u8] = include_bytes!(
        "fixtures/upstream/Assembler/vectorInstructions.3.2/shufflevector_round_trips.ll"
    );

    let text = parse_fixture(FIXTURE);
    assert_check_lines(
        &text,
        &[
            "%res1 = shufflevector <2 x i8> %x1, <2 x i8> %x1, <2 x i32> <i32 0, i32 1>",
            "%res2 = shufflevector <2 x i8> %x1, <2 x i8> undef, <2 x i32> <i32 0, i32 1>",
        ],
    );
}

/// `shufflevector` typed `zeroinitializer` mask operand from
/// `test/Bitcode/compatibility.ll`'s `@instructions.vectorops`
/// (`shufflevector`).
#[test]
fn shufflevector_zeroinitializer_mask_operand_round_trips() {
    let text = parse_fixture(
        b"define <2 x i8> @shuffle_zero_mask(<2 x i8> %x, <2 x i8> %y) {\n\
entry:\n\
  %res = shufflevector <2 x i8> %x, <2 x i8> %y, <2 x i32> zeroinitializer\n\
  ret <2 x i8> %res\n\
}\n",
    );
    assert_check_lines(
        &text,
        &["%res = shufflevector <2 x i8> %x, <2 x i8> %y, <2 x i32> zeroinitializer"],
    );
}

// ── Aggregate ops ─────────────────────────────────────────────────────────────

/// llvmkit-specific opaque-pointer subset of `test/Assembler/insertextractvalue.ll`.
#[test]
fn extractvalue_round_trips() {
    const FIXTURE: &[u8] = include_bytes!(
        "fixtures/upstream/Assembler/insertextractvalue/extractvalue_round_trips.ll"
    );

    let text = parse_fixture(FIXTURE);
    assert_check_lines(
        &text,
        &[
            "@foo",
            "load",
            "extractvalue",
            "insertvalue",
            "store",
            "ret",
        ],
    );
}

/// llvmkit-specific opaque-pointer subset of `test/Assembler/insertextractvalue.ll`.
#[test]
fn insertvalue_round_trips() {
    const FIXTURE: &[u8] =
        include_bytes!("fixtures/upstream/Assembler/insertextractvalue/insertvalue_round_trips.ll");

    let text = parse_fixture(FIXTURE);
    assert_check_lines(
        &text,
        &[
            "@foo",
            "load",
            "extractvalue",
            "insertvalue",
            "store",
            "ret",
        ],
    );
}

// ── SSA/control-flow ──────────────────────────────────────────────────────────

/// Zero-input `phi i32` from `test/Assembler/zero-input-phi.ll`.
#[test]
fn phi_int_round_trips() {
    const FIXTURE: &[u8] =
        include_bytes!("fixtures/upstream/Assembler/zero-input-phi/phi_int_round_trips.ll");

    let text = parse_fixture(FIXTURE);
    assert_check_lines(
        &text,
        &[
            "define void @dead_phi()",
            "entry:",
            "ret void",
            "return:",
            "%r = phi i32",
            "ret void",
        ],
    );
}

/// llvmkit-specific direct-call subset of `test/Bitcode/miscInstructions.3.2.ll`.
#[test]
fn call_function_round_trips() {
    const FIXTURE: &[u8] = include_bytes!(
        "fixtures/upstream/Assembler/miscInstructions.3.2/call_function_round_trips.ll"
    );

    let text = parse_fixture(FIXTURE);
    assert_check_lines(&text, &["%res1 = call i32 @test(i32 %x)"]);
}

/// llvmkit-specific named-result subset of `test/Bitcode/compatibility.ll`.
#[test]
fn freeze_round_trips() {
    const FIXTURE: &[u8] =
        include_bytes!("fixtures/upstream/Bitcode/compatibility/freeze_round_trips.ll");

    let text = parse_fixture(FIXTURE);
    assert_check_lines(&text, &["freeze i32 %op1"]);
}

// ── Terminators ───────────────────────────────────────────────────────────────

/// Minimal empty switch from `test/Assembler/2003-05-15-SwitchBug.ll`.
#[test]
fn switch_round_trips() {
    const FIXTURE: &[u8] =
        include_bytes!("fixtures/upstream/Assembler/2003-05-15-SwitchBug/switch_round_trips.ll");
    // The entry block's `0:` label is not printed —
    // `AssemblyWriter::printBasicBlock` takes the slot-label branch only when
    // `!IsEntryBlock` — but the block keeps slot 0, which is what `dest`'s
    // `Out.PadToColumn(50)`-aligned predecessors comment names.
    const EXPECTED: &str = "\
; ModuleID = 'test'

define void @test(i32 %X) {
  switch i32 %X, label %dest [
  ]

dest:                                             ; preds = %0
  ret void
}
";

    let text = parse_fixture(FIXTURE);
    assert_eq!(text, EXPECTED);
}

/// llvmkit-specific opaque-pointer subset of `test/Bitcode/terminatorInstructions.3.2.ll`.
#[test]
fn indirectbr_round_trips() {
    const FIXTURE: &[u8] = include_bytes!(
        "fixtures/upstream/Assembler/terminatorInstructions.3.2/indirectbr_round_trips.ll"
    );

    let text = parse_fixture(FIXTURE);
    assert_check_lines(&text, &["indirectbr ptr %Addr, [label %bb1, label %bb2]"]);
}

// ── Atomic ops ────────────────────────────────────────────────────────────────

/// `fence` syncscope/order cases from `test/Assembler/atomic.ll`.
#[test]
fn fence_round_trips() {
    const FIXTURE: &[u8] =
        include_bytes!("fixtures/upstream/Assembler/atomic/fence_round_trips.ll");

    let text = parse_fixture(FIXTURE);
    assert_check_lines(
        &text,
        &[
            "fence syncscope(\"singlethread\") release",
            "fence seq_cst",
            "fence syncscope(\"device\") seq_cst",
        ],
    );
}

/// llvmkit-specific: a source-level `syncscope("system")` names an ordinary
/// scope distinct from the default and must survive a parse/print round
/// trip. `LLVMContext::LLVMContext` (`lib/IR/LLVMContext.cpp`) seeds
/// `getOrInsertSyncScopeID` with only `"singlethread"` and the *empty*
/// string (the canonical `SyncScope::System` name), so upstream registers
/// `"system"` as a fresh named scope and prints it back; llvmkit collapsed
/// it to the qualifier-free default until this test. No upstream `.ll`
/// fixture locks the spelling — the seeding is the anchor (D11).
#[test]
fn fence_syncscope_system_round_trips() {
    let text = parse_fixture(
        b"define void @f() {\n  fence syncscope(\"system\") seq_cst\n  ret void\n}\n",
    );
    assert_check_lines(&text, &["fence syncscope(\"system\") seq_cst"]);
}

/// `cmpxchg` opaque-pointer case from `test/Assembler/opaque-ptr.ll`.
#[test]
fn cmpxchg_round_trips() {
    const FIXTURE: &[u8] =
        include_bytes!("fixtures/upstream/Assembler/opaque-ptr/cmpxchg_round_trips.ll");

    let text = parse_fixture(FIXTURE);
    assert_check_lines(
        &text,
        &[
            "define void @cmpxchg(ptr %p, i32 %a, i32 %b)",
            "%val_success = cmpxchg ptr %p, i32 %a, i32 %b acq_rel monotonic",
            "ret void",
        ],
    );
}

/// `Verifier::visitAtomicCmpXchgInst`: `Check(ElTy->isIntOrPtrTy(), "cmpxchg
/// operand must have integer or pointer type", ElTy, &CXI)` on the `cmp`
/// operand, then `checkAtomicMemAccessSize(ElTy, &CXI)`.
///
/// **No upstream fixture pins either message, so the two inputs are
/// llvmkit's** — the rule is a port, the reproducer is not.
/// `rg --no-ignore --hidden -l -a "cmpxchg operand must have"
/// orig_cpp/llvm-project-llvmorg-22.1.4/llvm/` answers `lib/IR/Verifier.cpp`
/// and nothing else, and the same search for `atomic memory access' size must
/// be byte-sized` under `llvm/test/` answers nothing. `test/Verifier/atomics.ll`
/// — which `docs/divergences.md` entry 131 named as the fixture to port —
/// contains only `load atomic` and `store atomic`, no `cmpxchg` at all.
///
/// Both shapes parse: `LLParser::parseCmpXchg` demands only `isFirstClassType`
/// of the `cmp` operand, and llvmkit's port does the same, so the verifier is
/// the only layer that can reject them.
#[test]
fn cmpxchg_operand_must_be_integer_or_pointer_and_power_of_two_sized() {
    let float_error = verify_error(
        b"define void @f(ptr %p) {\n\
          entry:\n  \
          %x = cmpxchg ptr %p, float 0.0, float 1.0 seq_cst seq_cst\n  \
          ret void\n}\n",
    );
    assert!(
        float_error.contains("cmpxchg operand must have integer or pointer type"),
        "{float_error}"
    );

    let narrow_error = verify_error(
        b"define void @f(ptr %p) {\n\
          entry:\n  \
          %x = cmpxchg ptr %p, i9 0, i9 1 seq_cst seq_cst\n  \
          ret void\n}\n",
    );
    assert!(
        narrow_error.contains("atomic memory access' operand must have a power-of-two size"),
        "{narrow_error}"
    );
}

/// Parse `src`, run `Module::verify_borrowed` over it, and answer the failure
/// message. Panics when the module parses *and* verifies.
fn verify_error(src: &[u8]) -> String {
    let mut module = Module::dynamic("verify").expect("create test module");
    Parser::new(src, module.layout_token())
        .expect("lexer primes")
        .parse_module()
        .expect("the fixture parses; the verifier is the layer that rejects it");
    module
        .verify_borrowed()
        .expect_err("upstream's verifier rejects this module")
        .to_string()
}

/// Forward-reference `atomicrmw` case from `test/Assembler/atomicrmw.ll`.
#[test]
fn atomicrmw_round_trips() {
    const FIXTURE: &[u8] =
        include_bytes!("fixtures/upstream/Assembler/atomicrmw/atomicrmw_round_trips.ll");

    let text = parse_fixture(FIXTURE);
    assert_check_lines(&text, &["@f", "atomicrmw"]);
}

/// `atomicrmw fmaximum`/`fminimum` parse+print round trip from
/// `test/Bitcode/compatibility.ll`'s `@fp_atomics` (`%atomicrmw.fmaximum` /
/// `%atomicrmw.fminimum`). These
/// are the LLVM 21 IEEE-754 `maximum`/`minimum`-semantics atomicrmw ops
/// (`AtomicRMWInst::BinOp` in `Instructions.h`); this locks the
/// `Keyword::Fmaximum`/`Keyword::Fminimum` parser arms end to end.
#[test]
fn atomicrmw_fmaximum_fminimum_round_trips() {
    const FIXTURE: &[u8] = include_bytes!(
        "fixtures/upstream/Bitcode/compatibility/atomicrmw_fmaximum_fminimum_round_trips.ll"
    );

    let text = parse_fixture(FIXTURE);
    assert_check_lines(
        &text,
        &[
            "%atomicrmw.fmaximum = atomicrmw fmaximum ptr %word, float 1.000000e+00 monotonic",
            "%atomicrmw.fminimum = atomicrmw fminimum ptr %word, float 1.000000e+00 monotonic",
        ],
    );
}
